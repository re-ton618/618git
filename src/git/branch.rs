//! Branches: listing them, switching to one, making, renaming and deleting
//! one, and merging one into what is checked out. And tags: making one on
//! a commit, and pushing it.

use super::{Error, OperationKind, Repo, Result, run};

const FORMAT: &str = "--format=%(refname)%1f%(upstream:short)%1f%(HEAD)%1f%(committerdate:unix)";

/// A branch, the user's own or a remote's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Branch {
    /// `main`, or `origin/main` for a remote's.
    pub name: String,
    /// It is a remote's: switching to it makes a local branch that tracks it.
    pub remote: bool,
    /// It is the one checked out.
    pub current: bool,
    /// The branch it tracks.
    pub upstream: Option<String>,
    /// When its last commit was made, in seconds since the Unix epoch.
    pub time: i64,
}

impl Branch {
    /// A remote branch's name without its remote (`main` of `origin/main`).
    pub(crate) fn local_name(&self) -> &str {
        if self.remote {
            self.name
                .split_once('/')
                .map_or(&self.name, |(_, name)| name)
        } else {
            &self.name
        }
    }

    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split('\u{1f}');
        let refname = fields.next()?;
        let (name, remote) = if let Some(name) = refname.strip_prefix("refs/heads/") {
            (name, false)
        } else {
            (refname.strip_prefix("refs/remotes/")?, true)
        };
        // A remote's `HEAD` only says which of its branches is its default.
        if remote && name.ends_with("/HEAD") {
            return None;
        }
        let upstream = fields.next().filter(|name| !name.is_empty());
        let current = fields.next() == Some("*");
        let time = fields
            .next()
            .and_then(|time| time.parse().ok())
            .unwrap_or(0);
        Some(Self {
            name: name.to_owned(),
            remote,
            current,
            upstream: upstream.map(str::to_owned),
            time,
        })
    }
}

/// How deleting a branch went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Deletion {
    Done,
    /// Git kept it: it has commits no other branch has, which deleting it
    /// would leave with nothing to reach them by. What Git said.
    Unmerged(String),
}

/// How merging a branch went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Merged {
    Done,
    /// There was nothing of it that was not merged already.
    UpToDate,
    /// It stopped for the user to settle what both sides changed: the
    /// merge is in progress ([`Repo::operation`]). What Git said.
    Conflicted(String),
}

/// `name` as a branch's name, or why it cannot be one.
fn branch_name<'a>(repo: &Repo, name: &'a str) -> Result<&'a str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::new("A branch needs a name."));
    }
    run::git(repo.root(), &["check-ref-format", "--branch", name])
        .map_err(|_| Error::new(format!("{name:?} is not a valid branch name.")))?;
    Ok(name)
}

/// `name` as a tag's name, or why it cannot be one.
fn tag_name<'a>(repo: &Repo, name: &'a str) -> Result<&'a str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::new("A tag needs a name."));
    }
    // `check-ref-format` takes `refs/tags/-x`, which `git tag` would read
    // as an option.
    let valid = !name.starts_with('-')
        && run::git(
            repo.root(),
            &["check-ref-format", &format!("refs/tags/{name}")],
        )
        .is_ok();
    if !valid {
        return Err(Error::new(format!("{name:?} is not a valid tag name.")));
    }
    Ok(name)
}

/// The lines of `git for-each-ref` as branches: the one checked out, then
/// the user's by their last commit, then the remotes' that no local branch
/// tracks yet, by theirs.
fn parse(output: &str) -> Vec<Branch> {
    let mut branches: Vec<Branch> = output.lines().filter_map(Branch::parse).collect();
    let tracked: Vec<String> = branches
        .iter()
        .filter(|branch| !branch.remote)
        .filter_map(|branch| branch.upstream.clone())
        .collect();
    branches.retain(|branch| !branch.remote || !tracked.contains(&branch.name));
    branches.sort_by(|a, b| {
        (a.remote, !a.current, -a.time, &a.name).cmp(&(b.remote, !b.current, -b.time, &b.name))
    });
    branches
}

impl Repo {
    /// The branches to switch between.
    pub(crate) fn branches(&self) -> Result<Vec<Branch>> {
        let output = run::text(
            self.root(),
            &["for-each-ref", FORMAT, "refs/heads", "refs/remotes"],
        )?;
        Ok(parse(&output))
    }

    /// Checks `branch` out. A remote's becomes a local branch of the same
    /// name that tracks it, or is that branch when the user already has it.
    /// Git refuses when changes in the working tree would be lost.
    pub(crate) fn checkout(&self, branch: &Branch) -> Result<()> {
        if !branch.remote {
            return run::git(self.root(), &["checkout", "--quiet", &branch.name, "--"]).map(drop);
        }
        let local = branch.local_name();
        let known = format!("refs/heads/{local}");
        let exists = run::git(self.root(), &["show-ref", "--verify", "--quiet", &known]).is_ok();
        if exists {
            run::git(self.root(), &["checkout", "--quiet", local, "--"]).map(drop)
        } else {
            run::git(
                self.root(),
                &["checkout", "--quiet", "-b", local, "--track", &branch.name],
            )
            .map(drop)
        }
    }

    /// Makes branch `name` at what is checked out, and checks it out: the
    /// changes in the working tree come along.
    pub(crate) fn create_branch(&self, name: &str) -> Result<()> {
        let name = branch_name(self, name)?;
        run::git(self.root(), &["checkout", "--quiet", "-b", name]).map(drop)
    }

    /// Gives the local branch `branch` the name `to`. Its upstream, if it
    /// has one, stays the remote's branch of the old name.
    pub(crate) fn rename_branch(&self, branch: &str, to: &str) -> Result<()> {
        let to = branch_name(self, to)?;
        run::git(self.root(), &["branch", "--move", "--", branch, to]).map(drop)
    }

    /// Deletes the local branch `branch`: never a remote's, and never the
    /// one checked out. Unless `force`, Git keeps a branch whose commits
    /// are nowhere else ([`Deletion::Unmerged`]); with it, those commits
    /// are left with nothing to reach them by.
    pub(crate) fn delete_branch(&self, branch: &str, force: bool) -> Result<Deletion> {
        let current = run::text(self.root(), &["symbolic-ref", "--quiet", "--short", "HEAD"]);
        if current.is_ok_and(|current| current.trim() == branch) {
            return Err(Error::new(
                "The branch that is checked out is not deleted: switch to another first.",
            ));
        }
        let flag = if force { "-D" } else { "-d" };
        let output = run::run(self.root(), &["branch", flag, "--", branch], None)?;
        if output.code == 0 {
            Ok(Deletion::Done)
        } else if !force && output.stderr.contains("not fully merged") {
            Ok(Deletion::Unmerged(run::failure(&output).to_string()))
        } else {
            Err(run::failure(&output))
        }
    }

    /// Merges `branch` (a local one, or a remote's as `origin/main`) into
    /// what is checked out. Where both changed the same lines it stops with
    /// the merge in progress ([`Merged::Conflicted`]); it is refused, with
    /// nothing changed, where it would overwrite changes not committed.
    pub(crate) fn merge(&self, branch: &str) -> Result<Merged> {
        if branch.is_empty() || branch.starts_with('-') {
            return Err(Error::new("A merge needs a branch to merge in."));
        }
        let output = run::run(self.root(), &["merge", "--no-edit", branch], None)?;
        if output.code == 0 {
            let said = String::from_utf8_lossy(&output.stdout);
            return Ok(if said.contains("Already up to date") {
                Merged::UpToDate
            } else {
                Merged::Done
            });
        }
        self.stopped(OperationKind::Merge, &output)
            .map(Merged::Conflicted)
    }

    /// Makes the lightweight tag `name` on commit `id`. Git refuses one
    /// that is there already.
    pub(crate) fn create_tag(&self, name: &str, id: &str) -> Result<()> {
        let name = tag_name(self, name)?;
        run::git(self.root(), &["tag", name, id]).map(drop)
    }

    /// Pushes the tag `name` to `remote`.
    pub(crate) fn push_tag(&self, remote: &str, name: &str) -> Result<()> {
        run::git(self.root(), &["push", remote, &format!("refs/tags/{name}")]).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branches_list_the_current_one_first_and_leave_out_tracked_remotes() {
        let output = [
            "refs/heads/feature\u{1f}\u{1f} \u{1f}300",
            "refs/heads/main\u{1f}origin/main\u{1f}*\u{1f}100",
            "refs/heads/old\u{1f}\u{1f} \u{1f}50",
            "refs/remotes/origin/HEAD\u{1f}\u{1f} \u{1f}100",
            "refs/remotes/origin/main\u{1f}\u{1f} \u{1f}100",
            "refs/remotes/origin/fix/crash\u{1f}\u{1f} \u{1f}200",
        ]
        .join("\n");
        let branches = parse(&output);
        let names: Vec<&str> = branches.iter().map(|branch| branch.name.as_str()).collect();
        assert_eq!(names, ["main", "feature", "old", "origin/fix/crash"]);
        assert!(branches[0].current && !branches[1].current);
        assert_eq!(branches[0].upstream.as_deref(), Some("origin/main"));
        assert!(branches[3].remote);
        assert_eq!(branches[3].local_name(), "fix/crash");
        assert_eq!(branches[1].local_name(), "feature");
    }
}
