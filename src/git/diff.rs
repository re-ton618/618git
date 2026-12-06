//! A file's change as lines: what `git diff` writes, read back.

use std::fs;

use super::{ChangeKind, CommitFile, FileStatus, Repo, Result, run};

/// The most lines of a diff that are kept; a longer one is cut there and
/// says so ([`Diff::truncated`]).
pub(crate) const MOST_LINES: usize = 20_000;
/// The most of an untracked file that is read to show it.
const MOST_BYTES: usize = 2 * 1024 * 1024;
/// How far into a file a NUL is looked for, as Git does to tell a binary.
const BINARY_PROBE: usize = 8000;
/// A tab reaches the next multiple of this many columns.
const TAB_WIDTH: usize = 4;
/// The lines of context around a change.
const CONTEXT: &str = "--unified=3";

/// What a line of a diff is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineKind {
    /// The header of a hunk: where it is in the old and the new file.
    Hunk,
    /// A line both files have.
    Context,
    Added,
    Removed,
    /// Something Git says about the lines (no newline at the file's end).
    Note,
}

/// A line of a diff, with its number in the old and in the new file where
/// it is in them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiffLine {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

/// A file's change.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Diff {
    pub lines: Vec<DiffLine>,
    pub added: u32,
    pub removed: u32,
    /// Git shows no lines of it: it is not text.
    pub binary: bool,
    /// It was longer than [`MOST_LINES`]; these are its first lines.
    pub truncated: bool,
}

impl Diff {
    /// A patch (`git diff`'s output for one file) as lines. What comes
    /// before the first hunk is the file's header and is left out.
    pub(super) fn parse(patch: &str) -> Self {
        let mut diff = Self::default();
        let (mut old, mut new) = (0_u32, 0_u32);
        let mut in_hunk = false;
        for line in patch.lines() {
            if diff.lines.len() >= MOST_LINES {
                diff.truncated = true;
                break;
            }
            if line.starts_with("@@") {
                if let Some((from, to)) = hunk_starts(line) {
                    (old, new) = (from, to);
                }
                in_hunk = true;
                diff.push(LineKind::Hunk, None, None, line);
                continue;
            }
            if line.starts_with("diff --git ") {
                in_hunk = false;
                continue;
            }
            if !in_hunk {
                if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
                    diff.binary = true;
                }
                continue;
            }
            let Some(mark) = line.chars().next() else {
                // A context line that is empty, its leading space cut by
                // whatever carried the patch.
                diff.push(LineKind::Context, Some(old), Some(new), "");
                (old, new) = (old + 1, new + 1);
                continue;
            };
            let rest = &line[mark.len_utf8()..];
            match mark {
                '+' => {
                    diff.push(LineKind::Added, None, Some(new), rest);
                    diff.added += 1;
                    new += 1;
                }
                '-' => {
                    diff.push(LineKind::Removed, Some(old), None, rest);
                    diff.removed += 1;
                    old += 1;
                }
                '\\' => diff.push(LineKind::Note, None, None, rest.trim()),
                _ => {
                    diff.push(LineKind::Context, Some(old), Some(new), rest);
                    (old, new) = (old + 1, new + 1);
                }
            }
        }
        diff
    }

    /// A file that is all new: every line of it added.
    fn of_new_file(contents: &[u8], cut: bool) -> Self {
        let probe = &contents[..contents.len().min(BINARY_PROBE)];
        if probe.contains(&0) {
            return Self {
                binary: true,
                ..Self::default()
            };
        }
        let mut diff = Self {
            truncated: cut,
            ..Self::default()
        };
        let text = String::from_utf8_lossy(contents);
        let count = text.lines().count();
        if count == 0 {
            return diff;
        }
        diff.push(
            LineKind::Hunk,
            None,
            None,
            &format!("@@ -0,0 +1,{count} @@"),
        );
        for (index, line) in text.lines().enumerate() {
            if diff.lines.len() >= MOST_LINES {
                diff.truncated = true;
                break;
            }
            diff.push(LineKind::Added, None, Some(index as u32 + 1), line);
            diff.added += 1;
        }
        diff
    }

    fn push(&mut self, kind: LineKind, old: Option<u32>, new: Option<u32>, text: &str) {
        self.lines.push(DiffLine {
            kind,
            old,
            new,
            text: shown(text),
        });
    }

    /// Whether there is no line to show.
    pub(crate) fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

/// The first line a hunk covers in the old and in the new file, from its
/// header (`@@ -12,7 +12,9 @@ fn main()`).
fn hunk_starts(header: &str) -> Option<(u32, u32)> {
    let mut ranges = header.split(' ').skip(1);
    let start = |range: Option<&str>, sign: char| -> Option<u32> {
        let range = range?.strip_prefix(sign)?;
        range.split(',').next()?.parse().ok()
    };
    Some((start(ranges.next(), '-')?, start(ranges.next(), '+')?))
}

/// A line as it is drawn: without the carriage return of a CRLF file, its
/// tabs as spaces up to the next tab stop.
fn shown(line: &str) -> String {
    let line = line.strip_suffix('\r').unwrap_or(line);
    if !line.contains('\t') {
        return line.to_owned();
    }
    let mut shown = String::with_capacity(line.len() + TAB_WIDTH);
    let mut column = 0;
    for letter in line.chars() {
        if letter == '\t' {
            let room = TAB_WIDTH - column % TAB_WIDTH;
            shown.extend(std::iter::repeat_n(' ', room));
            column += room;
        } else {
            shown.push(letter);
            column += 1;
        }
    }
    shown
}

impl Repo {
    /// How `file` differs from the last commit, staged or not: the whole of
    /// its change. A file Git does not track yet, or one in a repository
    /// with no commit yet, is all new.
    pub(crate) fn diff_change(&self, file: &FileStatus, has_commits: bool) -> Result<Diff> {
        if file.kind == ChangeKind::Untracked || (!has_commits && file.kind != ChangeKind::Deleted)
        {
            return Ok(self.new_file(&file.path));
        }
        if !has_commits {
            return Ok(Diff::default());
        }
        let mut args = vec![
            "diff",
            "--no-ext-diff",
            "--find-renames",
            CONTEXT,
            "HEAD",
            "--",
        ];
        args.extend(file.orig_path.as_deref());
        args.push(&file.path);
        let patch = run::text(self.root(), &args)?;
        Ok(Diff::parse(&patch))
    }

    /// How commit `id` changed `file`, against its first parent.
    pub(crate) fn diff_commit_file(&self, id: &str, file: &CommitFile) -> Result<Diff> {
        let mut args = vec![
            "diff-tree",
            "--patch",
            "--no-commit-id",
            "--no-ext-diff",
            "--find-renames",
            "--root",
            "--diff-merges=first-parent",
            CONTEXT,
            id,
            "--",
        ];
        args.extend(file.orig_path.as_deref());
        args.push(&file.path);
        let patch = run::text(self.root(), &args)?;
        Ok(Diff::parse(&patch))
    }

    /// The file at `path` in the working tree, as a change that adds all of
    /// it. What cannot be read (a folder that is a repository of its own, a
    /// file gone since the status) shows no lines.
    fn new_file(&self, path: &str) -> Diff {
        let on_disk = self.absolute(path);
        let Ok(mut contents) = fs::read(&on_disk) else {
            return Diff::default();
        };
        let cut = contents.len() > MOST_BYTES;
        contents.truncate(MOST_BYTES);
        Diff::of_new_file(&contents, cut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "diff --git a/src/main.rs b/src/main.rs
index 1111111..2222222 100644
--- a/src/main.rs
+++ b/src/main.rs
@@ -1,4 +1,5 @@ fn main() {
 fn main() {
-    old();
+    new();
+\tindented();
 }
\\ No newline at end of file
@@ -20,2 +21,2 @@
 context\r
-gone
+here
";

    #[test]
    fn a_patch_reads_as_numbered_lines() {
        let diff = Diff::parse(PATCH);
        assert_eq!((diff.added, diff.removed), (3, 2));
        assert!(!diff.binary && !diff.truncated);
        let lines: Vec<(LineKind, Option<u32>, Option<u32>, &str)> = diff
            .lines
            .iter()
            .map(|line| (line.kind, line.old, line.new, line.text.as_str()))
            .collect();
        use LineKind::*;
        assert_eq!(
            lines,
            [
                (Hunk, None, None, "@@ -1,4 +1,5 @@ fn main() {"),
                (Context, Some(1), Some(1), "fn main() {"),
                (Removed, Some(2), None, "    old();"),
                (Added, None, Some(2), "    new();"),
                (Added, None, Some(3), "    indented();"),
                (Context, Some(3), Some(4), "}"),
                (Note, None, None, "No newline at end of file"),
                (Hunk, None, None, "@@ -20,2 +21,2 @@"),
                (Context, Some(20), Some(21), "context"),
                (Removed, Some(21), None, "gone"),
                (Added, None, Some(22), "here"),
            ]
        );
    }

    #[test]
    fn a_binary_patch_has_no_lines() {
        let diff = Diff::parse(
            "diff --git a/logo.png b/logo.png\nindex 1..2 100644\nBinary files a/logo.png and b/logo.png differ\n",
        );
        assert!(diff.binary && diff.is_empty());
    }

    #[test]
    fn a_new_file_is_all_added_and_a_binary_one_is_not_read() {
        let diff = Diff::of_new_file(b"one\r\ntwo\n", false);
        assert_eq!(diff.added, 2);
        assert_eq!(diff.lines[0].text, "@@ -0,0 +1,2 @@");
        assert_eq!(
            (diff.lines[2].new, diff.lines[2].text.as_str()),
            (Some(2), "two")
        );
        assert_eq!(diff.lines[1].text, "one");
        assert!(Diff::of_new_file(b"\x89PNG\0\0", false).binary);
        assert!(Diff::of_new_file(b"", false).is_empty());
    }

    #[test]
    fn tabs_reach_the_next_stop() {
        assert_eq!(shown("a\tb"), "a   b");
        assert_eq!(shown("\t\tx"), "        x");
        assert_eq!(shown("abcd\tx"), "abcd    x");
    }

    #[test]
    fn a_long_patch_is_cut() {
        let mut patch = String::from("@@ -1,0 +1,30000 @@\n");
        for _ in 0..MOST_LINES + 10 {
            patch.push_str("+line\n");
        }
        let diff = Diff::parse(&patch);
        assert!(diff.truncated);
        assert_eq!(diff.lines.len(), MOST_LINES);
    }
}
