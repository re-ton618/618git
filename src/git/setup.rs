//! Getting a repository to work in: cloning one, making one in a folder,
//! and telling one where its remote is.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use super::{Error, Repo, Result, run};

/// How far a transfer is, as Git reports it while it runs.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Progress {
    /// What Git says of it (`Receiving objects: 45% (123/456), 1.2 MiB`).
    pub text: String,
    /// How much of the whole is done, from 0 to 1, where Git says.
    pub fraction: Option<f32>,
}

impl Progress {
    /// A line of `git clone --progress`. A clone goes through phases, each
    /// counting to 100%: they are laid end to end, most of the whole being
    /// the objects received. What the remote counts and compresses before
    /// it sends anything is not part of it.
    fn parse(line: &str) -> Self {
        let text = line.trim().to_owned();
        let phases = [
            ("Receiving objects:", 0.0, 0.8),
            ("Resolving deltas:", 0.8, 0.15),
            ("Updating files:", 0.95, 0.05),
            ("Checking out files:", 0.95, 0.05),
        ];
        let fraction = phases.iter().find_map(|(phase, from, share)| {
            let rest = text.strip_prefix(phase)?;
            let percent: f32 = rest.trim_start().split('%').next()?.parse().ok()?;
            Some(from + share * (percent / 100.0).clamp(0.0, 1.0))
        });
        Self { text, fraction }
    }

    /// What Git says, laid out to be shown: what it is doing, how far it
    /// is, and what it has moved and how fast. A line that is none of
    /// these is all phase.
    pub(crate) fn report(&self) -> Report {
        let text = self
            .text
            .strip_prefix("remote:")
            .map_or(self.text.as_str(), str::trim_start);
        let Some((phase, rest)) = text.split_once(": ").filter(|(phase, _)| {
            !phase.is_empty() && phase.chars().all(|c| c.is_alphabetic() || c == ' ')
        }) else {
            return Report {
                phase: text.to_owned(),
                ..Report::default()
            };
        };
        let rest = rest.trim();
        let rest = rest
            .strip_suffix("done.")
            .unwrap_or(rest)
            .trim_end()
            .trim_end_matches(',');
        let (figures, transfer) = rest.split_once(", ").unwrap_or((rest, ""));
        let (percent, count) = match figures.split_once('%') {
            Some((percent, count)) => (format!("{}%", percent.trim()), count),
            None => (String::new(), figures),
        };
        let count = count
            .trim()
            .trim_start_matches('(')
            .trim_end_matches(')')
            .split('/')
            .map(|number| {
                number
                    .trim()
                    .parse::<u64>()
                    .map_or_else(|_| number.to_owned(), crate::format::grouped)
            })
            .collect::<Vec<_>>()
            .join("/");
        let (moved, rate) = transfer.split_once('|').unwrap_or((transfer, ""));
        Report {
            phase: phase.trim().to_owned(),
            count,
            percent,
            moved: moved.trim().to_owned(),
            rate: rate.trim().to_owned(),
        }
    }
}

/// A [`Progress`] as it is shown; a part Git does not say is empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Report {
    /// What it is doing (`Receiving objects`).
    pub phase: String,
    /// How many of how many (`228/456`).
    pub count: String,
    /// How much of the phase is done (`50%`).
    pub percent: String,
    /// How much it has moved (`1.20 MiB`).
    pub moved: String,
    /// How fast (`2.00 MiB/s`).
    pub rate: String,
}

/// The folder a clone of `url` goes into, as Git names it: the last part
/// of the URL, without `.git`. `None` where the URL has no such part.
pub(crate) fn clone_name(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches(['/', '\\']);
    let url = url.strip_suffix(".git").unwrap_or(url);
    let url = url.trim_end_matches(['/', '\\']);
    let name = url.rsplit(['/', '\\', ':']).next()?.trim();
    (!name.is_empty() && name != "." && name != "..").then(|| name.to_owned())
}

/// Where a clone of `url` made in `parent` goes.
pub(crate) fn clone_target(url: &str, parent: &Path) -> Result<PathBuf> {
    if url.trim().is_empty() {
        return Err(Error::new("A clone needs the URL of a repository."));
    }
    let name = clone_name(url)
        .ok_or_else(|| Error::new(format!("{} names no repository.", url.trim())))?;
    if !parent.is_dir() {
        return Err(Error::new(format!("{} is not a folder.", parent.display())));
    }
    Ok(parent.join(name))
}

impl Repo {
    /// Clones the repository at `url` into a folder of its name in `parent`
    /// and opens it. `progress` hears how far it is while it runs, and
    /// setting `stop` ends it. A clone that does not finish leaves nothing
    /// behind: the folder is one it made itself, as it is refused a folder
    /// that is already there with something in it.
    pub(crate) fn clone_from(
        url: &str,
        parent: &Path,
        stop: &AtomicBool,
        mut progress: impl FnMut(Progress),
    ) -> Result<Self> {
        let target = clone_target(url, parent)?;
        let was_there = target.exists();
        let empty = fs::read_dir(&target).is_ok_and(|mut entries| entries.next().is_none());
        if was_there && !empty {
            return Err(Error::new(format!(
                "{} is already there, and is not empty.",
                target.display()
            )));
        }
        let folder = target.to_string_lossy();
        let output = run::stream(
            parent,
            &["clone", "--progress", "--", url.trim(), &folder],
            stop,
            |line| progress(Progress::parse(line)),
        )?;
        if output.code == 0 {
            return Self::open(&target);
        }
        // Git takes its folder away when it fails; a Git that was killed
        // could not.
        if !was_there && target.exists() {
            drop(fs::remove_dir_all(&target));
        }
        if stop.load(Ordering::Relaxed) {
            Err(Error::new("The clone was stopped."))
        } else {
            Err(run::failure(&output))
        }
    }

    /// Makes the folder at `path` a repository, and opens it. A folder
    /// that is one already is opened as it is.
    pub(crate) fn init(path: &Path) -> Result<Self> {
        if !path.is_dir() {
            return Err(Error::new(format!("{} is not a folder.", path.display())));
        }
        run::git(path, &["init", "--quiet"])?;
        Self::open(path)
    }

    /// Tells the repository of the remote at `url`, by `name`.
    pub(crate) fn add_remote(&self, name: &str, url: &str) -> Result<()> {
        let (name, url) = (name.trim(), url.trim());
        if name.is_empty() || url.is_empty() {
            return Err(Error::new("A remote needs a name and a URL."));
        }
        if name.starts_with('-') || url.starts_with('-') {
            return Err(Error::new(
                "A remote's name and URL do not begin with a dash.",
            ));
        }
        run::git(self.root(), &["remote", "add", name, url]).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clone_is_named_after_the_last_part_of_its_url() {
        for (url, name) in [
            ("https://github.com/owner/project.git", "project"),
            ("https://github.com/owner/project", "project"),
            ("https://github.com/owner/project/", "project"),
            ("git@github.com:owner/project.git", "project"),
            ("git@host:project.git", "project"),
            ("ssh://git@host:22/deep/er/project.git/", "project"),
            ("C:\\repos\\project.git", "project"),
            ("../sibling", "sibling"),
            ("  https://host/a.b.git  ", "a.b"),
        ] {
            assert_eq!(clone_name(url).as_deref(), Some(name), "{url}");
        }
        for url in ["", "  ", "/", "https://host/..", ".git"] {
            assert_eq!(clone_name(url), None, "{url:?}");
        }
    }

    #[test]
    fn progress_reads_as_a_share_of_the_whole_clone() {
        // In hundredths, as a share is only as exact as that.
        let read = |line: &str| {
            let fraction = Progress::parse(line).fraction;
            fraction.map(|fraction| (fraction * 100.0).round() as u32)
        };
        assert_eq!(read("remote: Counting objects: 100% (10/10), done."), None);
        assert_eq!(read("Cloning into 'project'..."), None);
        assert_eq!(read("Receiving objects:   0% (0/456)"), Some(0));
        assert_eq!(
            read("Receiving objects:  50% (228/456), 1.20 MiB | 2.00 MiB/s"),
            Some(40)
        );
        assert_eq!(read("Resolving deltas: 100% (3/3), done."), Some(95));
        assert_eq!(read("Updating files: 100% (2/2), done."), Some(100));
        let said = Progress::parse("Receiving objects:  45% (1/2)  ");
        assert_eq!(said.text, "Receiving objects:  45% (1/2)");
    }

    #[test]
    fn progress_is_laid_out_as_its_phase_its_figures_and_its_transfer() {
        let report = |line: &str| Progress::parse(line).report();
        let received = report("Receiving objects:  50% (228/456), 1.20 MiB | 2.00 MiB/s");
        assert_eq!(
            received,
            Report {
                phase: "Receiving objects".to_owned(),
                count: "228/456".to_owned(),
                percent: "50%".to_owned(),
                moved: "1.20 MiB".to_owned(),
                rate: "2.00 MiB/s".to_owned(),
            }
        );
        let large = report("Receiving objects:  12% (1234/104567), 10.20 MiB | 4.00 MiB/s");
        assert_eq!(large.count, "1,234/104,567");
        let done = report("Receiving objects: 100% (456/456), 3.10 MiB | 2.50 MiB/s, done.");
        assert_eq!(
            (done.moved.as_str(), done.rate.as_str()),
            ("3.10 MiB", "2.50 MiB/s")
        );
        let remote = report("remote: Enumerating objects: 5, done.");
        assert_eq!(
            remote,
            Report {
                phase: "Enumerating objects".to_owned(),
                count: "5".to_owned(),
                ..Report::default()
            }
        );
        let resolving = report("Resolving deltas: 100% (3/3), done.");
        assert_eq!(
            (
                resolving.percent.as_str(),
                resolving.count.as_str(),
                resolving.moved.as_str()
            ),
            ("100%", "3/3", "")
        );
        for line in [
            "Cloning https://host/project.git…",
            "Cloning into 'C:\\project'...",
        ] {
            assert_eq!(report(line).phase, line);
            assert_eq!(report(line).count, "");
        }
    }
}
