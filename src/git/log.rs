//! The history: the commits behind what is checked out, and what one of
//! them changed.

use super::{ChangeKind, Repo, Result, run};

/// How many commits the history asks for at a time.
pub(crate) const PAGE: usize = 300;

/// Between the fields of a commit, and between commits (`-z`): bytes no
/// name, address or summary holds.
const FIELD: char = '\u{1f}';
const FORMAT: &str = "--pretty=format:%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%ad%x1f%s%x1f%D";
/// `%ad` in the user's own time zone, to the minute.
const DATE: &str = "--date=format-local:%Y-%m-%d %H:%M";

/// A commit, as a line of the history shows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    /// When it was authored: seconds since the Unix epoch, and written out
    /// in the user's time zone.
    pub time: i64,
    pub date: String,
    pub summary: String,
    /// The branches and tags on it.
    pub refs: Vec<String>,
}

impl Commit {
    /// Its id as it is usually written: the first seven characters.
    pub(crate) fn short_id(&self) -> &str {
        self.id.get(..7).unwrap_or(&self.id)
    }

    fn parse(record: &str) -> Option<Self> {
        let mut fields = record.trim_start_matches('\n').split(FIELD);
        let id = fields.next().filter(|id| !id.is_empty())?.to_owned();
        let parents = fields.next()?.split(' ').filter(|p| !p.is_empty());
        let parents = parents.map(str::to_owned).collect();
        let (author, email) = (fields.next()?.to_owned(), fields.next()?.to_owned());
        let time = fields.next()?.parse().unwrap_or(0);
        let (date, summary) = (fields.next()?.to_owned(), fields.next()?.to_owned());
        let refs = fields
            .next()
            .unwrap_or("")
            .split(", ")
            .filter_map(|name| {
                let name = name.strip_prefix("HEAD -> ").unwrap_or(name);
                let name = name.strip_prefix("tag: ").unwrap_or(name);
                (!name.is_empty() && name != "HEAD").then(|| name.to_owned())
            })
            .collect();
        Some(Self {
            id,
            parents,
            author,
            email,
            time,
            date,
            summary,
            refs,
        })
    }
}

/// A file a commit changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommitFile {
    pub path: String,
    /// Where a renamed file was.
    pub orig_path: Option<String>,
    pub kind: ChangeKind,
}

/// A commit opened: the rest of its message and the files it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommitDetail {
    pub commit: Commit,
    /// Its message after the summary.
    pub body: String,
    pub files: Vec<CommitFile>,
}

/// `git diff-tree --name-status -z` read back: a status, then its path, a
/// rename's or a copy's followed by the path it has now.
fn parse_files(output: &str) -> Vec<CommitFile> {
    let mut entries = output.split('\0').filter(|entry| !entry.is_empty());
    let mut files = Vec::new();
    while let (Some(status), Some(path)) = (entries.next(), entries.next()) {
        let letter = status.chars().next().unwrap_or('M');
        let kind = ChangeKind::of_letter(letter);
        let file = if matches!(letter, 'R' | 'C') {
            let Some(now) = entries.next() else { break };
            CommitFile {
                path: now.to_owned(),
                orig_path: (letter == 'R').then(|| path.to_owned()),
                kind,
            }
        } else {
            CommitFile {
                path: path.to_owned(),
                orig_path: None,
                kind,
            }
        };
        files.push(file);
    }
    files
}

impl Repo {
    /// Up to `limit` commits reachable from what is checked out, the
    /// newest first, after the first `skip`. A branch with no commit yet
    /// has none.
    pub(crate) fn log(&self, skip: usize, limit: usize) -> Result<Vec<Commit>> {
        let (skip, limit) = (format!("--skip={skip}"), format!("--max-count={limit}"));
        let output = run::run(
            self.root(),
            &["log", "-z", FORMAT, DATE, &skip, &limit],
            None,
        )?;
        if output.code != 0 {
            let unborn = output.stderr.contains("does not have any commits yet");
            return if unborn {
                Ok(Vec::new())
            } else {
                Err(run::failure(&output))
            };
        }
        let text = String::from_utf8_lossy(&output.stdout);
        Ok(text.split('\0').filter_map(Commit::parse).collect())
    }

    /// The rest of `commit`'s message and the files it changed, against its
    /// first parent (a merge shows what it brought into the branch).
    pub(crate) fn commit_detail(&self, commit: &Commit) -> Result<CommitDetail> {
        let body = run::text(
            self.root(),
            &["show", "--no-patch", "--format=%b", &commit.id],
        )?;
        let files = run::text(
            self.root(),
            &[
                "diff-tree",
                "--no-commit-id",
                "--name-status",
                "-r",
                "-z",
                "--find-renames",
                "--root",
                "--diff-merges=first-parent",
                &commit.id,
            ],
        )?;
        Ok(CommitDetail {
            commit: commit.clone(),
            body: body.trim().to_owned(),
            files: parse_files(&files),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_record_reads_as_a_commit() {
        let record = [
            "3f0c1e2a9b8d7c6e5f4a3b2c1d0e9f8a7b6c5d4e",
            "aaaa bbbb",
            "Ada Lovelace",
            "ada@example.com",
            "1765000000",
            "2026-12-05 21:06",
            "feat: add the engine",
            "HEAD -> main, origin/main, tag: v0.1.0",
        ]
        .join("\u{1f}");
        let commit = Commit::parse(&record).unwrap();
        assert_eq!(commit.short_id(), "3f0c1e2");
        assert_eq!(commit.parents, ["aaaa", "bbbb"]);
        assert_eq!(commit.author, "Ada Lovelace");
        assert_eq!(commit.time, 1_765_000_000);
        assert_eq!(commit.summary, "feat: add the engine");
        assert_eq!(commit.refs, ["main", "origin/main", "v0.1.0"]);
        assert_eq!(Commit::parse(""), None);
    }

    #[test]
    fn the_files_of_a_commit_read_with_their_renames() {
        let files =
            parse_files("M\0src/lib.rs\0R087\0old.rs\0new.rs\0A\0docs/a b.md\0D\0gone.rs\0");
        let named: Vec<(&str, Option<&str>, ChangeKind)> = files
            .iter()
            .map(|file| (file.path.as_str(), file.orig_path.as_deref(), file.kind))
            .collect();
        assert_eq!(
            named,
            [
                ("src/lib.rs", None, ChangeKind::Modified),
                ("new.rs", Some("old.rs"), ChangeKind::Renamed),
                ("docs/a b.md", None, ChangeKind::Added),
                ("gone.rs", None, ChangeKind::Deleted),
            ]
        );
    }
}
