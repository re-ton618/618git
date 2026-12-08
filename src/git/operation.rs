//! What stops half way for the user: a merge, a rebase, a series of
//! patches, a cherry-pick or a revert that left files in conflict. Reading
//! which is in progress, and moving it on or giving it up.

use std::{fs, path::Path};

use super::{Commit, Error, Repo, Result, run};

/// Which kind of operation is in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OperationKind {
    Merge,
    Rebase,
    /// `git am`: patches applied one by one.
    Am,
    CherryPick,
    Revert,
}

impl OperationKind {
    /// The `git` subcommand that moves it on and gives it up.
    const fn subcommand(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Rebase => "rebase",
            Self::Am => "am",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
        }
    }

    /// What it is called in a sentence: "the rebase".
    pub(crate) const fn noun(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Rebase => "rebase",
            Self::Am => "patch series",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
        }
    }

    /// Why the last commit is not to be rewritten while it runs.
    pub(crate) const fn in_progress(self) -> &'static str {
        match self {
            Self::Merge => "merge in progress",
            Self::Rebase => "rebase in progress",
            Self::Am => "patch series in progress",
            Self::CherryPick => "cherry-pick in progress",
            Self::Revert => "revert in progress",
        }
    }
}

/// An operation that stopped half way: files are left in conflict, and it
/// waits for the user to settle them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Operation {
    Merge {
        /// What is merged in, as Git's message names it (`feature`), or
        /// its commit's short id.
        theirs: String,
        /// The message Git wrote for the commit that concludes it: its
        /// first line, and the rest.
        summary: String,
        description: String,
    },
    Rebase {
        /// The branch being rebased.
        branch: String,
        /// The commit being applied, of how many.
        step: Option<(u32, u32)>,
    },
    Am {
        /// The patch being applied, of how many.
        step: Option<(u32, u32)>,
    },
    /// "<short id> <summary>" of the commit being applied.
    CherryPick { commit: String },
    /// "<short id> <summary>" of the commit being undone.
    Revert { commit: String },
}

impl Operation {
    pub(crate) const fn kind(&self) -> OperationKind {
        match self {
            Self::Merge { .. } => OperationKind::Merge,
            Self::Rebase { .. } => OperationKind::Rebase,
            Self::Am { .. } => OperationKind::Am,
            Self::CherryPick { .. } => OperationKind::CherryPick,
            Self::Revert { .. } => OperationKind::Revert,
        }
    }
}

/// How a step of a sequence went (cherry-pick, revert, continue, skip).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    Done,
    /// It stopped for the user to settle what both sides changed. What Git
    /// said.
    Stopped(String),
}

/// Git's message for a merge's commit, without the lines it comments out
/// (the list of conflicts).
fn merge_message(written: &str) -> (String, String) {
    let kept: Vec<&str> = written
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect();
    let message = kept.join("\n");
    let message = message.trim();
    let (summary, description) = message.split_once('\n').unwrap_or((message, ""));
    (summary.trim().to_owned(), description.trim().to_owned())
}

/// What a merge's message says is merged in: the name between its first
/// quotes (`Merge branch 'feature' into main`).
fn merged_name(summary: &str) -> Option<&str> {
    summary.split('\'').nth(1).filter(|name| !name.is_empty())
}

/// The branch the rebase kept in `dir` is of.
fn rebased(dir: &Path) -> String {
    fs::read_to_string(dir.join("head-name")).map_or_else(
        |_| "a detached commit".to_owned(),
        |name| {
            let name = name.trim();
            name.strip_prefix("refs/heads/").unwrap_or(name).to_owned()
        },
    )
}

/// Which step the sequence kept in `dir` is at, of how many: the numbers
/// in its files `at` and `of`.
fn step(dir: &Path, at: &str, of: &str) -> Option<(u32, u32)> {
    let number = |name: &str| -> Option<u32> {
        fs::read_to_string(dir.join(name)).ok()?.trim().parse().ok()
    };
    number(at).zip(number(of))
}

impl Repo {
    /// The operation in progress, if there is one: it was begun here or on
    /// the command line, and stopped for conflicts to be settled.
    pub(crate) fn operation(&self) -> Result<Option<Operation>> {
        let paths = run::text(
            self.root(),
            &[
                "rev-parse",
                "--git-path",
                "rebase-merge",
                "--git-path",
                "rebase-apply",
                "--git-path",
                "MERGE_HEAD",
                "--git-path",
                "CHERRY_PICK_HEAD",
                "--git-path",
                "REVERT_HEAD",
                "--git-path",
                "MERGE_MSG",
            ],
        )?;
        // Relative to the root, where they are not absolute.
        let paths: Vec<_> = paths
            .lines()
            .map(|path| self.root().join(path.trim()))
            .collect();
        let [
            rebase_merge,
            rebase_apply,
            merge_head,
            cherry_pick_head,
            revert_head,
            merge_msg,
        ] = paths.as_slice()
        else {
            return Err(Error::new("Git did not say where its state is kept."));
        };
        // A rebase that stopped inside a merge has `MERGE_HEAD` too; it is
        // the rebase that moves on.
        if rebase_merge.is_dir() {
            return Ok(Some(Operation::Rebase {
                branch: rebased(rebase_merge),
                step: step(rebase_merge, "msgnum", "end"),
            }));
        }
        if rebase_apply.is_dir() {
            let step = step(rebase_apply, "next", "last");
            // `git am` keeps its patches in the same folder, and says so.
            return Ok(Some(if rebase_apply.join("applying").exists() {
                Operation::Am { step }
            } else {
                Operation::Rebase {
                    branch: rebased(rebase_apply),
                    step,
                }
            }));
        }
        if merge_head.exists() {
            let theirs = run::text(
                self.root(),
                &["rev-parse", "--verify", "--short", "MERGE_HEAD"],
            )?;
            let written = fs::read_to_string(merge_msg).unwrap_or_default();
            let (summary, description) = merge_message(&written);
            return Ok(Some(Operation::Merge {
                theirs: merged_name(&summary)
                    .map_or_else(|| theirs.trim().to_owned(), str::to_owned),
                summary,
                description,
            }));
        }
        if cherry_pick_head.exists() {
            let commit = self.stopped_at("CHERRY_PICK_HEAD")?;
            return Ok(Some(Operation::CherryPick { commit }));
        }
        if revert_head.exists() {
            let commit = self.stopped_at("REVERT_HEAD")?;
            return Ok(Some(Operation::Revert { commit }));
        }
        Ok(None)
    }

    /// "<short id> <summary>" of the commit `head` names: the one a
    /// cherry-pick or a revert stopped at.
    fn stopped_at(&self, head: &str) -> Result<String> {
        let commit = run::text(self.root(), &["log", "-1", "--format=%h %s", head, "--"])?;
        Ok(commit.trim().to_owned())
    }

    /// What a `git` that ended in an error (`output`) said, where it
    /// stopped for conflicts to be settled and left `kind` in progress.
    /// Anything else it ended on is the error.
    pub(super) fn stopped(&self, kind: OperationKind, output: &run::Output) -> Result<String> {
        let failure = run::failure(output);
        if self.operation()?.is_some_and(|op| op.kind() == kind) {
            Ok(failure.to_string())
        } else {
            Err(failure)
        }
    }

    /// Moves the operation in progress on, once its conflicts are settled
    /// and staged. A merge is concluded by its commit instead.
    pub(crate) fn continue_operation(&self, kind: OperationKind) -> Result<Outcome> {
        if kind == OperationKind::Merge {
            return Err(Error::new("A merge is concluded by its commit."));
        }
        self.advance(kind, &[kind.subcommand(), "--continue"])
    }

    /// Leaves out the commit the operation stopped at, and goes on.
    pub(crate) fn skip_operation(&self, kind: OperationKind) -> Result<Outcome> {
        if kind == OperationKind::Merge {
            return Err(Error::new("A merge has no commit to skip."));
        }
        self.advance(kind, &[kind.subcommand(), "--skip"])
    }

    /// Gives the operation in progress up: the index and the working tree
    /// are as they were before it began. What was settled is lost.
    pub(crate) fn abort_operation(&self, kind: OperationKind) -> Result<()> {
        run::git(self.root(), &[kind.subcommand(), "--abort"]).map(drop)
    }

    /// Runs a `git` that moves a sequence of `kind` on: done, or stopped
    /// in conflict with it still in progress.
    fn advance(&self, kind: OperationKind, args: &[&str]) -> Result<Outcome> {
        let output = run::run(self.root(), args, None)?;
        if output.code == 0 {
            Ok(Outcome::Done)
        } else {
            self.stopped(kind, &output).map(Outcome::Stopped)
        }
    }

    /// Applies `commit` onto what is checked out as a new commit. A merge
    /// is picked against its first parent, as the history shows it.
    pub(crate) fn cherry_pick(&self, commit: &Commit) -> Result<Outcome> {
        let had = run::run(
            self.root(),
            &["merge-base", "--is-ancestor", &commit.id, "HEAD"],
            None,
        )?;
        if had.code == 0 {
            return Err(Error::new("The branch has this commit already."));
        }
        let mut args = vec!["cherry-pick"];
        if commit.parents.len() > 1 {
            args.extend(["-m", "1"]);
        }
        args.push(&commit.id);
        self.advance(OperationKind::CherryPick, &args)
    }

    /// Makes the commit that undoes `commit`; a merge's against its first
    /// parent.
    pub(crate) fn revert(&self, commit: &Commit) -> Result<Outcome> {
        let mut args = vec!["revert", "--no-edit"];
        if commit.parents.len() > 1 {
            args.extend(["-m", "1"]);
        }
        args.push(&commit.id);
        self.advance(OperationKind::Revert, &args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_merge_message_reads_without_its_comments() {
        let written = "Merge branch 'feature/login' into main\n\n# Conflicts:\n#\tREADME.md\n";
        let (summary, description) = merge_message(written);
        assert_eq!(summary, "Merge branch 'feature/login' into main");
        assert_eq!(description, "");
        assert_eq!(merged_name(&summary), Some("feature/login"));
        assert_eq!(merged_name("Merge commit"), None);
        let (summary, description) = merge_message("Merge it\n\nBecause.\n# no\n");
        assert_eq!(
            (summary.as_str(), description.as_str()),
            ("Merge it", "Because.")
        );
    }
}
