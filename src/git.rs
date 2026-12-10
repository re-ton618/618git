//! The Git backend: every operation is the user's own `git`, run as a child
//! process and read back.
//!
//! Running the installed Git, rather than linking a library, means the app
//! does exactly what the command line does: the user's config, hooks,
//! credential helper, signing and LFS all apply, and a repository is never
//! in a state the command line would not have left it in. Each function
//! here blocks until its `git` exits, so the UI calls them off its thread
//! (`crate::store`).
//!
//! Paths are the ones Git prints: relative to the repository's root, with
//! forward slashes, on every platform.

mod blame;
mod branch;
mod diff;
mod graph;
mod log;
mod operation;
#[cfg(test)]
mod patch_tests;
#[cfg(test)]
mod repo_tests;
mod run;
mod setup;
mod stash;
mod status;
#[cfg(test)]
pub(crate) mod tests;
mod words;

use std::{
    fmt,
    path::{Path, PathBuf},
};

pub(crate) use blame::{Blame, BlameCommit, BlameLine, BlameOf};
pub(crate) use branch::{Branch, Deletion, Merged};
pub(crate) use diff::{Diff, DiffLine, LineKind, Side};
pub(crate) use graph::{Graph, GraphRow, MOST_LANES};
pub(crate) use log::{Commit, CommitDetail, CommitFile, Identity, LastCommit, LogFilter, PAGE};
pub(crate) use operation::{Operation, OperationKind, Outcome};
pub(crate) use setup::{Progress, Report, clone_target};
pub(crate) use stash::Stash;
pub(crate) use status::{ChangeKind, FileStatus, Head, Staged, Status, folder_of, name_of};
pub(crate) use words::MOST_MARKS;

/// A commit's id as it is usually written: its first seven characters.
pub(crate) fn short_id(id: &str) -> &str {
    id.get(..7).unwrap_or(id)
}

/// What went wrong, in one sentence fit for a strip: Git's own words where
/// it had any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Error(String);

impl Error {
    pub(crate) fn new(said: impl Into<String>) -> Self {
        Self(said.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub(crate) type Result<T> = std::result::Result<T, Error>;

/// A repository on disk, by the root of its working tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Repo {
    root: PathBuf,
}

impl Repo {
    /// The repository `path` is in: its own, or the one of a folder above
    /// it. A bare repository has no working tree to show, so it is refused.
    pub(crate) fn open(path: &Path) -> Result<Self> {
        if !path.is_dir() {
            return Err(Error::new(format!("{} is not a folder.", path.display())));
        }
        let root = run::text(path, &["rev-parse", "--show-toplevel"]).map_err(|error| {
            if error.0.to_lowercase().contains("not a git repository") {
                Error::new(format!("{} is not a Git repository.", path.display()))
            } else {
                error
            }
        })?;
        let root = root.trim();
        if root.is_empty() {
            return Err(Error::new(format!(
                "{} has no working tree.",
                path.display()
            )));
        }
        // Git prints forward slashes on every platform; the components put
        // the platform's own back, for the file manager and for display.
        Ok(Self {
            root: Path::new(root).components().collect(),
        })
    }

    /// The root of its working tree.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// What the app calls it: its folder's name.
    pub(crate) fn name(&self) -> String {
        self.root.file_name().map_or_else(
            || self.root.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    /// Where `path` (one of Git's, relative to the root) is on disk.
    pub(crate) fn absolute(&self, path: &str) -> PathBuf {
        path.split('/')
            .fold(self.root.clone(), |at, part| at.join(part))
    }

    /// The remotes' names, `origin` first when there is one.
    pub(crate) fn remotes(&self) -> Result<Vec<String>> {
        let mut remotes: Vec<String> = run::text(&self.root, &["remote"])?
            .lines()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect();
        remotes.sort_by_key(|name| name != "origin");
        Ok(remotes)
    }

    /// Fetches every remote, dropping the branches they no longer have.
    pub(crate) fn fetch(&self) -> Result<()> {
        run::git(&self.root, &["fetch", "--all", "--prune"]).map(drop)
    }

    /// Pulls the current branch from its upstream. A user who chose how
    /// (`pull.rebase`, `pull.ff`) gets that; otherwise diverged branches
    /// merge, as Git did before it began to ask.
    pub(crate) fn pull(&self) -> Result<()> {
        let chosen = ["pull.rebase", "pull.ff"].iter().any(|key| {
            run::text(&self.root, &["config", "--get", key])
                .is_ok_and(|value| !value.trim().is_empty())
        });
        let mut args = vec!["pull", "--no-edit"];
        if !chosen {
            args.push("--no-rebase");
        }
        run::git(&self.root, &args).map(drop)
    }

    /// Pushes the current branch to its upstream.
    pub(crate) fn push(&self) -> Result<()> {
        run::git(&self.root, &["push"]).map(drop)
    }

    /// Pushes `branch` to `remote` for the first time, and has it track
    /// the branch made there.
    pub(crate) fn publish(&self, remote: &str, branch: &str) -> Result<()> {
        run::git(&self.root, &["push", "--set-upstream", remote, branch]).map(drop)
    }
}
