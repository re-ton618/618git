//! The working tree against the index and the last commit: what
//! `git status` reports, and what stages, unstages, discards and commits it.

use super::{Error, Repo, Result, run};

/// What is checked out.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Head {
    /// Not read yet.
    #[default]
    Unknown,
    /// A branch with commits.
    Branch(String),
    /// A branch whose first commit is still to be made.
    Unborn(String),
    /// A commit, by its abbreviated id, with no branch on it.
    Detached(String),
}

impl Head {
    /// What a cell that names it shows.
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Unknown => String::new(),
            Self::Branch(name) | Self::Unborn(name) => name.clone(),
            Self::Detached(id) => format!("{id} (detached)"),
        }
    }

    /// Whether there is a commit to compare with and to go back to.
    pub(crate) fn has_commits(&self) -> bool {
        matches!(self, Self::Branch(_) | Self::Detached(_))
    }
}

/// How a file differs from the last commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    /// New, and not in the index yet.
    Untracked,
    /// Left by a merge for the user to settle.
    Conflicted,
}

impl ChangeKind {
    /// The one letter a line's tag cell shows.
    pub(crate) const fn letter(self) -> &'static str {
        match self {
            Self::Added | Self::Untracked => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Conflicted => "!",
        }
    }

    /// The word for it, for labels and tooltips.
    pub(crate) const fn word(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Untracked => "new",
            Self::Modified => "modified",
            Self::Deleted => "deleted",
            Self::Renamed => "renamed",
            Self::Conflicted => "in conflict",
        }
    }

    /// From the letter `git diff --name-status` gives a file of a commit.
    pub(super) fn of_letter(letter: char) -> Self {
        match letter {
            'A' | 'C' => Self::Added,
            'D' => Self::Deleted,
            'R' => Self::Renamed,
            'U' => Self::Conflicted,
            _ => Self::Modified,
        }
    }
}

/// How much of a file's change is in the index, to go into the next commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Staged {
    None,
    /// Some of it: the file was changed again after it was staged.
    Partial,
    All,
}

/// A file that differs from the last commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileStatus {
    pub path: String,
    /// Where a renamed file was.
    pub orig_path: Option<String>,
    pub kind: ChangeKind,
    pub staged: Staged,
}

impl FileStatus {
    /// Its name without its folders.
    pub(crate) fn name(&self) -> &str {
        name_of(&self.path)
    }

    /// Its path, and its old one where it was renamed: what a `git` that
    /// acts on the whole change is given.
    fn paths(&self) -> Vec<&str> {
        self.orig_path
            .as_deref()
            .into_iter()
            .chain([self.path.as_str()])
            .collect()
    }
}

/// The last part of a path Git printed.
pub(crate) fn name_of(path: &str) -> &str {
    let path = path.strip_suffix('/').unwrap_or(path);
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// All but the last part of a path Git printed.
pub(crate) fn folder_of(path: &str) -> &str {
    let path = path.strip_suffix('/').unwrap_or(path);
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// What is checked out, how it stands against its upstream, and the files
/// that differ from the last commit, by path.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Status {
    pub head: Head,
    /// The branch it tracks (`origin/main`).
    pub upstream: Option<String>,
    /// Commits it has that its upstream has not, and the other way round.
    pub ahead: u32,
    pub behind: u32,
    pub files: Vec<FileStatus>,
}

impl Status {
    pub(crate) fn file(&self, path: &str) -> Option<&FileStatus> {
        self.files.iter().find(|file| file.path == path)
    }

    /// How many files have something in the index.
    pub(crate) fn staged_count(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.staged != Staged::None)
            .count()
    }

    /// The remote of the upstream (`origin` of `origin/main`).
    pub(crate) fn upstream_remote(&self) -> Option<&str> {
        self.upstream
            .as_deref()
            .and_then(|upstream| upstream.split_once('/'))
            .map(|(remote, _)| remote)
    }

    /// `git status --porcelain=v2 --branch -z` read back: NUL-ended
    /// entries, a renamed one followed by the path it had.
    pub(super) fn parse(output: &[u8]) -> Self {
        let output = String::from_utf8_lossy(output);
        let mut entries = output.split('\0');
        let mut status = Self::default();
        let (mut oid, mut head) = (String::new(), String::new());
        while let Some(entry) = entries.next() {
            let Some((kind, rest)) = entry.split_once(' ') else {
                continue;
            };
            match kind {
                "#" => match rest.split_once(' ') {
                    Some(("branch.oid", value)) => oid = value.to_owned(),
                    Some(("branch.head", value)) => head = value.to_owned(),
                    Some(("branch.upstream", value)) => status.upstream = Some(value.to_owned()),
                    Some(("branch.ab", value)) => {
                        let count = |sign: char| {
                            value
                                .split(' ')
                                .find_map(|part| part.strip_prefix(sign))
                                .and_then(|count| count.parse().ok())
                                .unwrap_or(0)
                        };
                        (status.ahead, status.behind) = (count('+'), count('-'));
                    }
                    _ => {}
                },
                "1" => {
                    let mut fields = rest.splitn(8, ' ');
                    if let (Some(xy), Some(path)) = (fields.next(), fields.nth(6)) {
                        status.files.push(tracked(xy, path, None));
                    }
                }
                "2" => {
                    let mut fields = rest.splitn(9, ' ');
                    let orig = entries.next();
                    if let (Some(xy), Some(path)) = (fields.next(), fields.nth(7)) {
                        status.files.push(tracked(xy, path, orig));
                    }
                }
                "u" => {
                    if let Some(path) = rest.splitn(10, ' ').nth(9) {
                        status.files.push(FileStatus {
                            path: path.to_owned(),
                            orig_path: None,
                            kind: ChangeKind::Conflicted,
                            staged: Staged::None,
                        });
                    }
                }
                "?" => status.files.push(FileStatus {
                    path: rest.to_owned(),
                    orig_path: None,
                    kind: ChangeKind::Untracked,
                    staged: Staged::None,
                }),
                _ => {}
            }
        }
        status.head = if head == "(detached)" {
            Head::Detached(oid.chars().take(7).collect())
        } else if oid == "(initial)" {
            Head::Unborn(head)
        } else if head.is_empty() {
            Head::Unknown
        } else {
            Head::Branch(head)
        };
        status.files.sort_by(|a, b| a.path.cmp(&b.path));
        status
    }
}

/// A tracked file from its two status letters: the index against the last
/// commit, then the working tree against the index (`.`: no change).
fn tracked(xy: &str, path: &str, orig: Option<&str>) -> FileStatus {
    let mut letters = xy.chars();
    let (index, tree) = (letters.next().unwrap_or('.'), letters.next().unwrap_or('.'));
    let kind = if tree == 'D' || (index == 'D' && tree == '.') {
        ChangeKind::Deleted
    } else if index == 'A' || index == 'C' {
        ChangeKind::Added
    } else if index == 'R' || tree == 'R' {
        ChangeKind::Renamed
    } else {
        ChangeKind::Modified
    };
    let staged = match (index, tree) {
        ('.', _) => Staged::None,
        (_, '.') => Staged::All,
        _ => Staged::Partial,
    };
    FileStatus {
        path: path.to_owned(),
        orig_path: orig.filter(|orig| !orig.is_empty()).map(str::to_owned),
        kind,
        staged,
    }
}

impl Repo {
    /// What is checked out and what has changed. Every untracked file is
    /// listed by itself, not by its folder, so each can be staged alone.
    pub(crate) fn status(&self) -> Result<Status> {
        let output = run::git(
            self.root(),
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                "--untracked-files=all",
            ],
        )?;
        Ok(Status::parse(&output))
    }

    fn with_paths(&self, args: &[&str], paths: &[&str]) -> Result<()> {
        let args: Vec<&str> = args
            .iter()
            .chain(["--"].iter())
            .chain(paths)
            .copied()
            .collect();
        run::git(self.root(), &args).map(drop)
    }

    /// Puts all of `file`'s change in the index.
    pub(crate) fn stage(&self, file: &FileStatus) -> Result<()> {
        self.with_paths(&["add", "--all"], &file.paths())
    }

    /// Takes `file`'s change back out of the index; the working tree keeps
    /// it. Before the first commit there is nothing to reset the index to,
    /// so the file is taken out of it.
    pub(crate) fn unstage(&self, file: &FileStatus, has_commits: bool) -> Result<()> {
        if has_commits {
            self.with_paths(&["reset", "--quiet", "HEAD"], &file.paths())
        } else {
            self.with_paths(&["rm", "--cached", "--quiet", "-r"], &file.paths())
        }
    }

    /// Puts every change in the index.
    pub(crate) fn stage_all(&self) -> Result<()> {
        run::git(self.root(), &["add", "--all"]).map(drop)
    }

    /// Empties the index of changes; the working tree keeps them.
    pub(crate) fn unstage_all(&self, has_commits: bool) -> Result<()> {
        if has_commits {
            run::git(self.root(), &["reset", "--quiet"]).map(drop)
        } else {
            run::git(self.root(), &["rm", "--cached", "--quiet", "-r", "."]).map(drop)
        }
    }

    /// Throws `file`'s change away, staged or not: it is as the last commit
    /// has it again, and a file the commit does not have is deleted. It
    /// cannot be undone.
    pub(crate) fn discard(&self, file: &FileStatus, has_commits: bool) -> Result<()> {
        let path = [file.path.as_str()];
        match file.kind {
            ChangeKind::Untracked => self.with_paths(&["clean", "--force", "--quiet"], &path),
            ChangeKind::Added => self.with_paths(&["rm", "--force", "--quiet"], &path),
            ChangeKind::Renamed => {
                let Some(orig) = file.orig_path.as_deref() else {
                    return self.with_paths(&["checkout", "HEAD"], &path);
                };
                self.with_paths(&["reset", "--quiet", "HEAD"], &[orig, &file.path])?;
                self.with_paths(&["checkout", "HEAD"], &[orig])?;
                self.with_paths(&["clean", "--force", "--quiet"], &path)
            }
            ChangeKind::Modified | ChangeKind::Deleted | ChangeKind::Conflicted => {
                if has_commits {
                    self.with_paths(&["checkout", "HEAD"], &path)
                } else {
                    self.with_paths(&["rm", "--force", "--quiet"], &path)
                }
            }
        }
    }

    /// Commits the index with `summary` as the message's first line and
    /// `description`, when it has any, as its body. `amend`: the commit
    /// takes the place of the last one, whose id this is, with what that
    /// one held and what is staged now. Refused when the last commit is
    /// another one by now.
    #[cfg(test)]
    pub(crate) fn commit(
        &self,
        summary: &str,
        description: &str,
        amend: Option<&str>,
    ) -> Result<()> {
        self.commit_with(summary, description, amend, false)
    }

    /// [`Self::commit`], which with `allow_empty` makes a commit that
    /// changes nothing, as `git commit --allow-empty` does.
    pub(crate) fn commit_with(
        &self,
        summary: &str,
        description: &str,
        amend: Option<&str>,
        allow_empty: bool,
    ) -> Result<()> {
        let summary = summary.trim();
        if summary.is_empty() {
            return Err(Error::new("A commit needs a summary."));
        }
        let description = description.trim();
        let message = if description.is_empty() {
            format!("{summary}\n")
        } else {
            format!("{summary}\n\n{description}\n")
        };
        let mut args = vec!["commit", "--quiet", "--file=-"];
        if let Some(last) = amend {
            let head = run::text(self.root(), &["rev-parse", "--verify", "HEAD"])?;
            if head.trim() != last {
                return Err(Error::new(
                    "The branch has moved since: there is another commit to amend now.",
                ));
            }
            args.push("--amend");
        }
        if allow_empty {
            args.push("--allow-empty");
        }
        let output = run::run(self.root(), &args, Some(message.as_bytes()))?;
        if output.code == 0 {
            Ok(())
        } else {
            Err(run::failure(&output))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, kind: ChangeKind, staged: Staged) -> FileStatus {
        FileStatus {
            path: path.to_owned(),
            orig_path: None,
            kind,
            staged,
        }
    }

    #[test]
    fn a_status_reads_its_branch_and_every_kind_of_entry() {
        let output = [
            "# branch.oid 3f0c1e2a9b8d7c6e5f4a3b2c1d0e9f8a7b6c5d4e",
            "# branch.head main",
            "# branch.upstream origin/main",
            "# branch.ab +2 -1",
            "1 .M N... 100644 100644 100644 aaaa bbbb src/lib.rs",
            "1 M. N... 100644 100644 100644 aaaa bbbb src/staged file.rs",
            "1 MM N... 100644 100644 100644 aaaa bbbb both.rs",
            "1 A. N... 000000 100644 100644 0000 bbbb new.rs",
            "1 .D N... 100644 100644 000000 aaaa aaaa gone.rs",
            "2 R. N... 100644 100644 100644 aaaa aaaa R100 to.rs",
            "from.rs",
            "u UU N... 100644 100644 100644 100644 aaaa bbbb cccc clash.rs",
            "? notes/todo.txt",
            "",
        ]
        .join("\0");
        let status = Status::parse(output.as_bytes());
        assert_eq!(status.head, Head::Branch("main".to_owned()));
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
        assert_eq!(status.upstream_remote(), Some("origin"));
        assert_eq!((status.ahead, status.behind), (2, 1));
        let mut renamed = file("to.rs", ChangeKind::Renamed, Staged::All);
        renamed.orig_path = Some("from.rs".to_owned());
        assert_eq!(
            status.files,
            [
                file("both.rs", ChangeKind::Modified, Staged::Partial),
                file("clash.rs", ChangeKind::Conflicted, Staged::None),
                file("gone.rs", ChangeKind::Deleted, Staged::None),
                file("new.rs", ChangeKind::Added, Staged::All),
                file("notes/todo.txt", ChangeKind::Untracked, Staged::None),
                file("src/lib.rs", ChangeKind::Modified, Staged::None),
                file("src/staged file.rs", ChangeKind::Modified, Staged::All),
                renamed,
            ]
        );
        assert_eq!(status.staged_count(), 4);
        let todo = status.file("notes/todo.txt").unwrap();
        assert_eq!((todo.name(), folder_of(&todo.path)), ("todo.txt", "notes"));
        assert_eq!(folder_of(&status.files[0].path), "");
    }

    #[test]
    fn a_status_tells_an_unborn_branch_and_a_detached_commit() {
        let unborn = Status::parse(b"# branch.oid (initial)\0# branch.head main\0");
        assert_eq!(unborn.head, Head::Unborn("main".to_owned()));
        assert!(!unborn.head.has_commits());
        assert_eq!(unborn.head.label(), "main");

        let detached = Status::parse(
            b"# branch.oid 3f0c1e2a9b8d7c6e5f4a3b2c1d0e9f8a7b6c5d4e\0# branch.head (detached)\0",
        );
        assert_eq!(detached.head, Head::Detached("3f0c1e2".to_owned()));
        assert!(detached.head.has_commits());
        assert_eq!(detached.head.label(), "3f0c1e2 (detached)");
    }
}
