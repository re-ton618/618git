//! Stashes: changes put aside, each a commit of what the working tree and
//! the index held, with the files Git did not track in a commit beside it.

use super::{ChangeKind, CommitDetail, CommitFile, Error, Repo, Result, run};

const FIELD: char = '\u{1f}';
const FORMAT: &str = "--format=%gd%x1f%H%x1f%at%x1f%gs";

/// A stash, as a line of their list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stash {
    /// How Git names it now (`stash@{0}`): the newest is 0, and the name
    /// moves as stashes come and go.
    pub name: String,
    /// Its commit, which stays the same.
    pub id: String,
    /// What it was called when it was made (`WIP on main: 1a2b3c4 Summary`,
    /// or the message it was given).
    pub message: String,
    /// When it was made, in seconds since the Unix epoch.
    pub time: i64,
}

impl Stash {
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split(FIELD);
        let name = fields.next().filter(|name| !name.is_empty())?;
        let id = fields.next()?;
        let time = fields.next()?.parse().unwrap_or(0);
        Some(Self {
            name: name.to_owned(),
            id: id.to_owned(),
            message: fields.next().unwrap_or("").trim().to_owned(),
            time,
        })
    }

    /// Its message without what Git puts before one that was given
    /// (`On main: `).
    pub(crate) fn title(&self) -> &str {
        self.message
            .strip_prefix("On ")
            .and_then(|rest| rest.split_once(": "))
            .map_or(&self.message, |(_, given)| given)
    }
}

impl Repo {
    /// Puts every change aside: what is staged, what is not, and the files
    /// Git does not track yet. The working tree is as the last commit has
    /// it again. `message` names the stash, where it has any.
    pub(crate) fn stash_all(&self, message: &str) -> Result<()> {
        let message = message.trim();
        let mut args = vec!["stash", "push", "--include-untracked"];
        if !message.is_empty() {
            args.extend(["--message", message]);
        }
        let output = run::run(self.root(), &args, None)?;
        if output.code != 0 {
            return Err(run::failure(&output));
        }
        // Git calls having nothing to stash a success.
        let said = String::from_utf8_lossy(&output.stdout);
        if said.contains("No local changes to save") {
            return Err(Error::new("There are no changes to stash."));
        }
        Ok(())
    }

    /// The stashes, the newest first.
    pub(crate) fn stashes(&self) -> Result<Vec<Stash>> {
        let output = run::text(self.root(), &["stash", "list", FORMAT])?;
        Ok(output.lines().filter_map(Stash::parse).collect())
    }

    /// How Git names `stash` now. The name it was listed under may be
    /// another stash's by now, which must not be the one dropped.
    fn stash_name(&self, stash: &Stash) -> Result<String> {
        let now = self.stashes()?;
        let found = now.into_iter().find(|known| known.id == stash.id);
        found
            .map(|known| known.name)
            .ok_or_else(|| Error::new("That stash is gone."))
    }

    /// Brings `stash`'s changes back into the working tree, what was
    /// staged staged again; the stash stays. Git refuses where a file it
    /// would change has changes of its own.
    pub(crate) fn stash_apply(&self, stash: &Stash) -> Result<()> {
        let name = self.stash_name(stash)?;
        self.restore(&["stash", "apply", "--index", "--quiet", &name])
    }

    /// [`Self::stash_apply`], then drops the stash, unless bringing it back
    /// left a conflict: then it stays.
    pub(crate) fn stash_pop(&self, stash: &Stash) -> Result<()> {
        let name = self.stash_name(stash)?;
        self.restore(&["stash", "pop", "--index", "--quiet", &name])
    }

    /// Runs a `git stash` that brings changes back. `--index` fails where
    /// what was staged no longer applies to the index; the changes then
    /// come back unstaged, as they do without it.
    fn restore(&self, args: &[&str]) -> Result<()> {
        let output = run::run(self.root(), args, None)?;
        if output.code == 0 {
            return Ok(());
        }
        let said = format!(
            "{}{}",
            output.stderr,
            String::from_utf8_lossy(&output.stdout)
        );
        if said.contains("Index was not unstashed") || said.contains("Try without --index") {
            let plain: Vec<&str> = args
                .iter()
                .copied()
                .filter(|arg| *arg != "--index")
                .collect();
            return run::git(self.root(), &plain).map(drop);
        }
        Err(run::failure(&output))
    }

    /// Throws `stash` away. It cannot be undone.
    pub(crate) fn stash_drop(&self, stash: &Stash) -> Result<()> {
        let name = self.stash_name(stash)?;
        run::git(self.root(), &["stash", "drop", "--quiet", &name]).map(drop)
    }

    /// What `stash` holds, as a commit opened: the files it changed against
    /// the commit it was made on, and the untracked ones it took, which
    /// are in a commit of their own (its third parent).
    pub(crate) fn stash_detail(&self, stash: &Stash) -> Result<CommitDetail> {
        let commit = self.commit_named(&stash.id)?;
        let mut detail = self.commit_detail(&commit)?;
        detail.commit.summary = stash.title().to_owned();
        detail.body = String::new();
        if let Some(untracked) = commit.parents.get(2) {
            let listed = run::text(
                self.root(),
                &[
                    "diff-tree",
                    "--no-commit-id",
                    "--name-only",
                    "-r",
                    "-z",
                    "--root",
                    untracked,
                ],
            )?;
            let paths = listed.split('\0').filter(|path| !path.is_empty());
            detail.files.extend(paths.map(|path| CommitFile {
                path: path.to_owned(),
                orig_path: None,
                kind: ChangeKind::Untracked,
                held_by: Some(untracked.clone()),
            }));
            detail.files.sort_by(|a, b| a.path.cmp(&b.path));
        }
        Ok(detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stash_reads_from_its_line_of_the_list() {
        let line = "stash@{1}\u{1f}3f0c1e2a9b8d7c6e5f4a3b2c1d0e9f8a7b6c5d4e\u{1f}1765000000\u{1f}On main: Half an idea";
        let stash = Stash::parse(line).unwrap();
        assert_eq!(stash.name, "stash@{1}");
        assert_eq!(stash.time, 1_765_000_000);
        assert_eq!(stash.title(), "Half an idea");
        let automatic =
            Stash::parse("stash@{0}\u{1f}aa\u{1f}1\u{1f}WIP on main: 3f0c1e2 Initial commit")
                .unwrap();
        assert_eq!(automatic.title(), "WIP on main: 3f0c1e2 Initial commit");
        assert_eq!(Stash::parse(""), None);
    }
}
