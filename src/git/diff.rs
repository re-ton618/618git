//! A file's change as lines: what `git diff` writes, read back, and the
//! patches that stage or unstage a part of it.
//!
//! A file has two changes: what its working tree has that the index has
//! not ([`Side::Unstaged`]), and what the index has that the last commit
//! has not ([`Side::Staged`]). Each is a diff of its own, because a hunk
//! can only be applied to the index it was cut from: one taken from the
//! whole change against the last commit does not fit the index of a file
//! that is partly staged.
//!
//! A line is kept as it is drawn (tabs as spaces, no carriage return, bytes
//! that are not UTF-8 replaced), and, where that is not what Git wrote byte
//! for byte, as Git wrote it too: that is what a patch is built from.

use std::{collections::BTreeSet, fs::File, io::Read, ops::Range, path::Path, sync::Arc};

use super::{ChangeKind, CommitFile, Error, FileStatus, Repo, Result, run, words};

/// The most lines of a diff that are kept; a longer one is cut there and
/// says so ([`Diff::truncated`]).
pub(crate) const MOST_LINES: usize = 20_000;
/// The most of an untracked file that is read to show it.
pub(super) const MOST_BYTES: usize = 2 * 1024 * 1024;
/// How far into a file a NUL is looked for, as Git does to tell a binary.
const BINARY_PROBE: usize = 8000;
/// A tab reaches the next multiple of this many columns.
const TAB_WIDTH: usize = 4;
/// How every diff is asked for: by Git's own differ, with three lines of
/// context around a change, and the two files named `a/…` and `b/…`
/// whatever the user's `diff.noprefix` or `diff.mnemonicPrefix` says, which
/// is how `git apply` reads them back.
const AS_PATCH: [&str; 4] = [
    "--no-ext-diff",
    "--unified=3",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];
/// What Git writes under a line that ends its file without a line feed.
const NO_NEWLINE: &[u8] = b"\\ No newline at end of file\n";
/// Why a file's change is not split into hunks and lines.
const STAGED_WHOLE: &str = "This file's change is staged whole, by its mark.";

/// Which of a file's two changes a diff is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Side {
    /// What the working tree has that the index has not: what can be
    /// staged.
    #[default]
    Unstaged,
    /// What the index has that the last commit has not: what can be
    /// unstaged.
    Staged,
}

/// What a line of a diff is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineKind {
    /// The header of a hunk: where it is in the old and the new file.
    Hunk,
    /// A line both files have.
    Context,
    Added,
    Removed,
    /// Something Git says about the line before it (no newline at the
    /// file's end).
    Note,
}

/// A line of a diff, with its number in the old and in the new file where
/// it is in them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiffLine {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    /// The line as it is drawn. Shared: a row that shows it holds it, and
    /// does not copy it.
    pub text: Arc<str>,
    /// The line as Git wrote it, without its mark and its line feed, where
    /// that is not `text`'s own bytes (a tab, a carriage return, bytes that
    /// are not UTF-8): most lines are kept once.
    written: Option<Box<[u8]>>,
    /// The words that changed in it, where it was edited in place: byte
    /// ranges of `text`, in order, at most [`words::MOST_MARKS`]. Shared,
    /// as `text` is: a row that shows the line does not copy them.
    pub marks: Option<Arc<[Range<u32>]>>,
}

impl DiffLine {
    /// The line as Git wrote it, without its mark and its line feed: a
    /// line of the file (not a hunk's header, nor a note).
    fn raw(&self) -> &[u8] {
        self.written.as_deref().unwrap_or(self.text.as_bytes())
    }

    /// Its text cut around its marks: what is not marked, what is, and so
    /// on, the rest empty. Without marks, its whole text then nothing.
    pub(crate) fn pieces(&self) -> [&str; 2 * words::MOST_MARKS + 1] {
        let mut pieces = [""; 2 * words::MOST_MARKS + 1];
        let mut from = 0;
        let mut at = 0;
        for mark in self
            .marks
            .as_deref()
            .into_iter()
            .flatten()
            .take(words::MOST_MARKS)
        {
            let (start, end) = (mark.start as usize, mark.end as usize);
            pieces[at] = &self.text[from..start];
            pieces[at + 1] = &self.text[start..end];
            (from, at) = (end, at + 2);
        }
        pieces[at] = &self.text[from..];
        pieces
    }
}

/// A hunk of a diff: a run of its lines, under their header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hunk {
    /// Where its header is among the diff's lines, and where the hunk ends
    /// (the line after its last).
    pub header: usize,
    pub end: usize,
    /// Where it is in the old and in the new file, as its header says.
    old_start: u32,
    old_count: u32,
    new_start: u32,
    new_count: u32,
    /// Every line its header counts was read: a diff that was cut short
    /// ends in a hunk that is not.
    whole: bool,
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
    /// Which of the file's two changes it is, where its hunks and lines can
    /// be staged or unstaged apart ([`Diff::patch`]). `None`: it is only
    /// to be read (a commit's, an untracked or a conflicted file's).
    pub side: Option<Side>,
    pub hunks: Vec<Hunk>,
    /// What Git wrote before the first hunk, byte for byte: the file's
    /// names and modes.
    header: Vec<u8>,
    /// It is of more than one file (a rename Git did not pair).
    several: bool,
}

/// A line of a patch being built.
#[derive(Clone, Copy)]
struct Entry<'a> {
    /// ` `, `+` or `-`.
    mark: u8,
    raw: &'a [u8],
    /// It ends its file without a line feed.
    no_newline: bool,
}

impl Diff {
    /// A patch (`git diff`'s output for one file) as lines. What comes
    /// before the first hunk is the file's header: it is kept, not shown.
    pub(super) fn parse(patch: &[u8]) -> Self {
        let mut diff = Self::default();
        let (mut old, mut new) = (0_u32, 0_u32);
        let (mut in_hunk, mut files) = (false, 0);
        for written in patch.split_inclusive(|&byte| byte == b'\n') {
            let line = written.strip_suffix(b"\n").unwrap_or(written);
            // The note under the last line kept belongs to it.
            if diff.lines.len() >= MOST_LINES && !line.starts_with(b"\\") {
                diff.truncated = true;
                break;
            }
            if line.starts_with(b"@@") {
                let (old_start, old_count, new_start, new_count) =
                    hunk_ranges(line).unwrap_or((old, 0, new, 0));
                (old, new) = (old_start, new_start);
                in_hunk = true;
                diff.hunks.push(Hunk {
                    header: diff.lines.len(),
                    end: 0,
                    old_start,
                    old_count,
                    new_start,
                    new_count,
                    whole: false,
                });
                diff.push(LineKind::Hunk, None, None, line);
                continue;
            }
            if line.starts_with(b"diff --git ") {
                in_hunk = false;
                files += 1;
                diff.several = files > 1;
            }
            if !in_hunk {
                if line.starts_with(b"Binary files ") || line.starts_with(b"GIT binary patch") {
                    diff.binary = true;
                }
                if !diff.several {
                    diff.header.extend_from_slice(line);
                    diff.header.push(b'\n');
                }
                continue;
            }
            let Some((&mark, rest)) = line.split_first() else {
                // A context line that is empty, its leading space cut
                // (`diff.suppressBlankEmpty`).
                diff.push(LineKind::Context, Some(old), Some(new), b"");
                (old, new) = (old + 1, new + 1);
                continue;
            };
            match mark {
                b'+' => {
                    diff.push(LineKind::Added, None, Some(new), rest);
                    diff.added += 1;
                    new += 1;
                }
                b'-' => {
                    diff.push(LineKind::Removed, Some(old), None, rest);
                    diff.removed += 1;
                    old += 1;
                }
                b'\\' => diff.push(LineKind::Note, None, None, rest),
                _ => {
                    diff.push(LineKind::Context, Some(old), Some(new), rest);
                    (old, new) = (old + 1, new + 1);
                }
            }
        }
        diff.close_hunks();
        words::mark(&mut diff.lines);
        diff.fit();
        diff
    }

    /// Gives back the room its lists grew by and did not fill: a diff is
    /// kept for as long as it shows.
    fn fit(&mut self) {
        self.lines.shrink_to_fit();
        self.hunks.shrink_to_fit();
        self.header.shrink_to_fit();
    }

    /// Says where each hunk ends, and whether all of it was read.
    fn close_hunks(&mut self) {
        let total = self.lines.len();
        for index in 0..self.hunks.len() {
            let end = self.hunks.get(index + 1).map_or(total, |next| next.header);
            let lines = &self.lines[self.hunks[index].header + 1..end];
            let count = |kind: LineKind| lines.iter().filter(|line| line.kind == kind).count();
            let context = count(LineKind::Context);
            let (old, new) = (
                context + count(LineKind::Removed),
                context + count(LineKind::Added),
            );
            let hunk = &mut self.hunks[index];
            hunk.end = end;
            hunk.whole = old == hunk.old_count as usize && new == hunk.new_count as usize;
        }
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
            format!("@@ -0,0 +1,{count} @@").as_bytes(),
        );
        for (index, line) in text.lines().enumerate() {
            if diff.lines.len() >= MOST_LINES {
                diff.truncated = true;
                break;
            }
            diff.push(
                LineKind::Added,
                None,
                Some(index as u32 + 1),
                line.as_bytes(),
            );
            diff.added += 1;
        }
        diff.fit();
        diff
    }

    fn push(&mut self, kind: LineKind, old: Option<u32>, new: Option<u32>, raw: &[u8]) {
        let written = String::from_utf8_lossy(raw);
        let text: Arc<str> = match kind {
            LineKind::Note => written.trim().into(),
            LineKind::Hunk => written.trim_end_matches('\r').into(),
            LineKind::Context | LineKind::Added | LineKind::Removed => shown(&written).into(),
        };
        // Only a line of the file goes into a patch, and only one that is
        // drawn otherwise than written needs its bytes kept beside it.
        let of_file = matches!(
            kind,
            LineKind::Context | LineKind::Added | LineKind::Removed
        );
        let written = (of_file && text.as_bytes() != raw).then(|| raw.into());
        self.lines.push(DiffLine {
            kind,
            old,
            new,
            text,
            written,
            marks: None,
        });
    }

    /// Whether there is no line to show.
    pub(crate) fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Whether the line at `index` is one a change adds or takes out: what
    /// can be picked to stage or unstage.
    pub(crate) fn is_change(&self, index: usize) -> bool {
        self.lines
            .get(index)
            .is_some_and(|line| matches!(line.kind, LineKind::Added | LineKind::Removed))
    }

    /// The hunk the line at `index` is in (its header is in it too).
    pub(crate) fn hunk_at(&self, index: usize) -> Option<&Hunk> {
        self.hunks
            .iter()
            .find(|hunk| (hunk.header..hunk.end).contains(&index))
    }

    /// The changed lines among `lines`: what staging all of them picks.
    pub(crate) fn changes_in(&self, lines: Range<usize>) -> BTreeSet<usize> {
        lines.filter(|&index| self.is_change(index)).collect()
    }

    /// Whether its hunks and lines can be told apart for the index: text,
    /// of one file, with Git's header to say which. A submodule's change
    /// is its commit, which is staged whole.
    fn splits(&self) -> bool {
        let submodule = self
            .header_lines()
            .any(|line| line.ends_with(b" 160000") || line.ends_with(b"..160000"));
        !self.binary && !self.several && !self.hunks.is_empty() && !submodule && {
            self.header_lines().any(|line| line.starts_with(b"+++ "))
        }
    }

    fn header_lines(&self) -> impl Iterator<Item = &[u8]> {
        self.header.split(|&byte| byte == b'\n')
    }

    /// The patch that stages the changed lines at `picked` (of the unstaged
    /// side) or unstages them (of the staged side), to be given to
    /// [`Repo::apply`].
    ///
    /// What is not picked stays as the index has it. Staging: a removed
    /// line that is not picked is still in the index, so it becomes
    /// context, and an added one that is not picked is left out. Unstaging
    /// applies the patch in reverse, so it is the other way round: an added
    /// line that is not picked stays in the index, as context, and a
    /// removed one that is not picked is left out. Each hunk's header is
    /// then counted again.
    pub(crate) fn patch(&self, picked: &BTreeSet<usize>) -> Result<Vec<u8>> {
        let side = self.side.ok_or_else(|| Error::new(STAGED_WHOLE))?;
        // A line whose only change is its line feed is one change, though
        // Git writes it as a line removed and a line added.
        let mut picked = picked.clone();
        let twins: Vec<usize> = picked.iter().filter_map(|&at| self.twin(at)).collect();
        picked.extend(twins);
        let picked = &picked;
        let mut body = Vec::new();
        // How many more lines the patch's hunks so far leave in the new
        // file than in the old one.
        let mut grown = 0_i64;
        for hunk in &self.hunks {
            let lines = hunk.header + 1..hunk.end;
            if !lines.clone().any(|index| picked.contains(&index)) {
                continue;
            }
            if !hunk.whole {
                return Err(Error::new(
                    "This diff is too long to stage its last hunk apart: stage the file by its mark.",
                ));
            }
            let mut entries = self.entries(lines, picked, side);
            settle_last_lines(&mut entries, side)?;
            if changes_nothing(&entries) {
                return Err(Error::new(
                    "That line ends its file, and lines that stay follow it: pick those first.",
                ));
            }
            let count = |marks: [u8; 2]| {
                entries
                    .iter()
                    .filter(|entry| marks.contains(&entry.mark))
                    .count() as i64
            };
            let (old_count, new_count) = (count(*b" -"), count(*b" +"));
            // The side the index has is where the hunk is found; the other
            // side moves by what the hunks before it added or took out.
            let (old_first, new_first) = match side {
                Side::Unstaged => {
                    let first = first_line(hunk.old_start, hunk.old_count);
                    (first, first + grown)
                }
                Side::Staged => {
                    let first = first_line(hunk.new_start, hunk.new_count);
                    (first - grown, first)
                }
            };
            grown += new_count - old_count;
            body.extend_from_slice(
                format!(
                    "@@ -{},{old_count} +{},{new_count} @@\n",
                    start(old_first, old_count),
                    start(new_first, new_count)
                )
                .as_bytes(),
            );
            for entry in entries {
                body.push(entry.mark);
                body.extend_from_slice(entry.raw);
                body.push(b'\n');
                if entry.no_newline {
                    body.extend_from_slice(NO_NEWLINE);
                }
            }
        }
        if body.is_empty() {
            return Err(Error::new("No changed line is picked."));
        }
        let mut patch = self.patch_header(side, picked);
        patch.extend(body);
        Ok(patch)
    }

    /// The other line of a change that is only a line feed: where the line
    /// at `index` is removed with no line feed at its end and added again
    /// with one, or the other way round.
    fn twin(&self, index: usize) -> Option<usize> {
        let line = self.lines.get(index)?;
        let other = match line.kind {
            LineKind::Added => LineKind::Removed,
            LineKind::Removed => LineKind::Added,
            LineKind::Hunk | LineKind::Context | LineKind::Note => return None,
        };
        let unfed = |at: usize| {
            self.lines
                .get(at + 1)
                .is_some_and(|next| next.kind == LineKind::Note)
        };
        let in_change =
            |at: &usize| !matches!(self.lines[*at].kind, LineKind::Hunk | LineKind::Context);
        // The run of changed lines the line is in.
        let before = (0..index).rev().take_while(in_change);
        let after = (index + 1..self.lines.len()).take_while(in_change);
        before.chain(after).find(|&at| {
            let found = &self.lines[at];
            found.kind == other && found.raw() == line.raw() && unfed(at) != unfed(index)
        })
    }

    /// The lines of a hunk as a patch of the `picked` ones has them.
    fn entries(&self, lines: Range<usize>, picked: &BTreeSet<usize>, side: Side) -> Vec<Entry<'_>> {
        let mut entries = Vec::new();
        for index in lines {
            let line = &self.lines[index];
            let mark = match (line.kind, side, picked.contains(&index)) {
                (LineKind::Context, ..) => b' ',
                (LineKind::Added, _, true) => b'+',
                (LineKind::Removed, _, true) => b'-',
                // Not picked: in the index it stays (context), out of it it
                // stays out.
                (LineKind::Removed, Side::Unstaged, false)
                | (LineKind::Added, Side::Staged, false) => b' ',
                (LineKind::Added, Side::Unstaged, false)
                | (LineKind::Removed, Side::Staged, false)
                | (LineKind::Hunk | LineKind::Note, ..) => continue,
            };
            let no_newline = self
                .lines
                .get(index + 1)
                .is_some_and(|next| next.kind == LineKind::Note);
            entries.push(Entry {
                mark,
                raw: line.raw(),
                no_newline,
            });
        }
        entries
    }

    /// What names the file in a patch of the `picked` lines. Git's own
    /// header says more than a part of the change may: that the file is
    /// new, deleted or renamed. It is kept where the patch still does that
    /// (all of a deletion staged, all of a new file unstaged, a deleted
    /// file's lines coming back); any other patch edits the file in place,
    /// under the name it has now, so a staged rename stays staged.
    fn patch_header(&self, side: Side, picked: &BTreeSet<usize>) -> Vec<u8> {
        let has = |start: &[u8]| self.header_lines().any(|line| line.starts_with(start));
        let (created, deleted) = (has(b"new file mode"), has(b"deleted file mode"));
        let all = !self.truncated
            && (0..self.lines.len()).all(|index| !self.is_change(index) || picked.contains(&index));
        let as_written = match side {
            Side::Unstaged => created || (deleted && all),
            Side::Staged => deleted || (created && all),
        };
        if !as_written && let Some(header) = plain_header(&self.header) {
            return header;
        }
        // Without the blobs' ids: they are those of the whole change.
        let mut header = Vec::with_capacity(self.header.len());
        for line in self.header_lines() {
            if !line.is_empty() && !line.starts_with(b"index ") {
                header.extend_from_slice(line);
                header.push(b'\n');
            }
        }
        header
    }
}

/// The first line a side of a hunk covers, from its header's range: a range
/// of no lines names the line before it.
fn first_line(start: u32, count: u32) -> i64 {
    i64::from(start) + i64::from(count == 0)
}

/// What a hunk's header says of a side that covers `count` lines from
/// `first`.
fn start(first: i64, count: i64) -> i64 {
    if count == 0 { first - 1 } else { first }.max(0)
}

/// Keeps a line that ends its file without a line feed the last of its
/// file. Leaving lines out of a patch can put one before others:
///
/// - Staging lines added after what was the index's last line: the patch
///   first gives that line its line feed (takes it out and adds it again).
/// - Unstaging the removal of what was the commit's last line while lines
///   after it stay in the index: the line comes back with a line feed.
fn settle_last_lines(entries: &mut Vec<Entry<'_>>, side: Side) -> Result<()> {
    // The file the patch builds: the new one when staging, the old one when
    // unstaging (the other is the index's, which no patch may change).
    let built = match side {
        Side::Unstaged => b'+',
        Side::Staged => b'-',
    };
    let is_built = |entry: &Entry<'_>| entry.mark == b' ' || entry.mark == built;
    let Some(mut last) = entries.iter().rposition(is_built) else {
        return Ok(());
    };
    let mut index = 0;
    while index < last {
        let entry = entries[index];
        if is_built(&entry) && entry.no_newline {
            match (side, entry.mark) {
                (Side::Unstaged, b' ') => {
                    entries[index].mark = b'-';
                    let with_feed = Entry {
                        mark: b'+',
                        no_newline: false,
                        ..entry
                    };
                    entries.insert(index + 1, with_feed);
                    (index, last) = (index + 1, last + 1);
                }
                (Side::Staged, b'-') => entries[index].no_newline = false,
                _ => {
                    return Err(Error::new(
                        "These lines cannot be told apart from the end of their file: stage the file by its mark.",
                    ));
                }
            }
        }
        index += 1;
    }
    Ok(())
}

/// Whether a hunk's lines leave the file as it is: the same lines, with the
/// same ends, before and after.
fn changes_nothing(entries: &[Entry<'_>]) -> bool {
    let side = |mark: u8| {
        entries
            .iter()
            .filter(move |entry| entry.mark == b' ' || entry.mark == mark)
            .map(|entry| (entry.raw, entry.no_newline))
    };
    side(b'-').eq(side(b'+'))
}

/// The header of a patch that edits a file in place, under the name
/// `header` (Git's own) gives it now: the new one's, or the old one's where
/// the file is deleted. Git's quoting of a name is kept as it is.
fn plain_header(header: &[u8]) -> Option<Vec<u8>> {
    let after = |start: &[u8]| {
        header
            .split(|&byte| byte == b'\n')
            .find_map(|line| line.strip_prefix(start))
    };
    // `b/name`, `b/a name<tab>` or `"b/na\tme"`: the name with what follows
    // it on its line, and whether it is quoted.
    let named = |written: &[u8], prefix: u8| {
        let quoted = written.strip_prefix(&[b'"', prefix, b'/']);
        let plain = written.strip_prefix(&[prefix, b'/']);
        quoted
            .map(|rest| (true, rest.to_vec()))
            .or_else(|| plain.map(|rest| (false, rest.to_vec())))
    };
    let (quoted, rest) = after(b"+++ ")
        .and_then(|written| named(written, b'b'))
        .or_else(|| after(b"--- ").and_then(|written| named(written, b'a')))?;
    // A name with spaces is followed by a tab on its own line, but not on
    // the `diff --git` one.
    let name = if quoted {
        &rest[..]
    } else {
        rest.strip_suffix(b"\t").unwrap_or(&rest)
    };
    let quote: &[u8] = if quoted { b"\"" } else { b"" };
    let mut plain = Vec::new();
    for part in [
        b"diff --git ".as_slice(),
        quote,
        b"a/",
        name,
        b" ",
        quote,
        b"b/",
        name,
        b"\n--- ",
        quote,
        b"a/",
        &rest,
        b"\n+++ ",
        quote,
        b"b/",
        &rest,
        b"\n",
    ] {
        plain.extend_from_slice(part);
    }
    Some(plain)
}

/// Where a hunk is in the old and in the new file, from its header
/// (`@@ -12,7 +12,9 @@ fn main()`): the first line and the count of each. A
/// count that is not written is one.
fn hunk_ranges(header: &[u8]) -> Option<(u32, u32, u32, u32)> {
    // The ranges are before the header's second `@@`; what follows it is
    // a line of the file, in whatever bytes it has.
    let end = header.windows(3).skip(2).position(|at| at == b" @@")? + 2;
    let mut ranges = std::str::from_utf8(&header[..end]).ok()?.split(' ').skip(1);
    let range = |written: Option<&str>, sign: char| -> Option<(u32, u32)> {
        let written = written?.strip_prefix(sign)?;
        let mut parts = written.split(',');
        let start = parts.next()?.parse().ok()?;
        let count = match parts.next() {
            Some(count) => count.parse().ok()?,
            None => 1,
        };
        Some((start, count))
    };
    let (old, new) = (range(ranges.next(), '-')?, range(ranges.next(), '+')?);
    Some((old.0, old.1, new.0, new.1))
}

/// A line as it is drawn: without the carriage return of a CRLF file, its
/// tabs as spaces up to the next tab stop.
pub(super) fn shown(line: &str) -> std::borrow::Cow<'_, str> {
    let line = line.strip_suffix('\r').unwrap_or(line);
    if !line.contains('\t') {
        return line.into();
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
    shown.into()
}

/// The first `most` bytes of the file at `path`, or all it has: a file
/// may be larger than the memory there is.
fn first_bytes(path: &Path, most: usize) -> std::io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let size = file.metadata()?.len().min(most as u64);
    let mut contents = Vec::with_capacity(size as usize);
    file.take(most as u64).read_to_end(&mut contents)?;
    Ok(contents)
}

impl Repo {
    /// One side of how `file` differs: what its working tree has that the
    /// index has not, or what the index has that the last commit has not.
    /// Its hunks and lines can be staged or unstaged apart
    /// ([`Diff::patch`]) where Git can tell them apart: not in a file it
    /// does not track yet, which is all new, nor in one a merge left in
    /// conflict, which shows against the last commit, whatever `side`.
    pub(crate) fn diff_change(
        &self,
        file: &FileStatus,
        side: Side,
        has_commits: bool,
    ) -> Result<Diff> {
        let conflicted = file.kind == ChangeKind::Conflicted;
        if file.kind == ChangeKind::Untracked || (conflicted && !has_commits) {
            return Ok(self.new_file(&file.path));
        }
        // A patch is of the files' own bytes: no `textconv` rewrites them.
        let mut args = vec!["diff", "--no-textconv"];
        args.extend(AS_PATCH);
        if conflicted {
            args.extend(["HEAD", "--", &file.path]);
            return Ok(Diff::parse(&run::git(self.root(), &args)?));
        }
        if side == Side::Staged {
            args.extend(["--cached", "--find-renames", "--"]);
            args.extend(file.orig_path.as_deref());
        } else {
            args.push("--");
        }
        args.push(&file.path);
        let mut diff = Diff::parse(&run::git(self.root(), &args)?);
        if diff.splits() {
            diff.side = Some(side);
        }
        Ok(diff)
    }

    /// Applies `patch` ([`Diff::patch`]) to the index: staging what it
    /// holds of the unstaged `side`, or taking what it holds of the staged
    /// one back out. The working tree is not touched.
    pub(crate) fn apply(&self, patch: &[u8], side: Side) -> Result<()> {
        // The patch is applied as it is written, whatever the user's
        // `apply.whitespace` would fix or `apply.ignoreWhitespace` let by.
        let mut args = vec![
            "-c",
            "apply.whitespace=nowarn",
            "-c",
            "apply.ignoreWhitespace=no",
            "apply",
            "--cached",
        ];
        if side == Side::Staged {
            args.push("--reverse");
        }
        args.push("-");
        let output = run::run(self.root(), &args, Some(patch))?;
        if output.code == 0 {
            Ok(())
        } else {
            Err(run::failure(&output))
        }
    }

    /// How commit `id` changed `file`, against its first parent; or how
    /// the commit that holds the file did, where that is another one.
    pub(crate) fn diff_commit_file(&self, id: &str, file: &CommitFile) -> Result<Diff> {
        let mut args = vec![
            "diff-tree",
            "--patch",
            "--no-commit-id",
            "--find-renames",
            "--root",
            "--diff-merges=first-parent",
        ];
        args.extend(AS_PATCH);
        args.extend([file.held_by.as_deref().unwrap_or(id), "--"]);
        args.extend(file.orig_path.as_deref());
        args.push(&file.path);
        Ok(Diff::parse(&run::git(self.root(), &args)?))
    }

    /// The file at `path` in the working tree, as a change that adds all of
    /// it. What cannot be read (a folder that is a repository of its own, a
    /// file gone since the status) shows no lines.
    fn new_file(&self, path: &str) -> Diff {
        match first_bytes(&self.absolute(path), MOST_BYTES + 1) {
            Ok(contents) => {
                let shown = &contents[..contents.len().min(MOST_BYTES)];
                Diff::of_new_file(shown, contents.len() > MOST_BYTES)
            }
            Err(_) => Diff::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "diff --git a/src/main.rs b/src/main.rs
index 1111111..2222222 100644
--- a/src/main.rs
+++ b/src/main.rs
@@ -1,3 +1,4 @@ fn main() {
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
        let diff = Diff::parse(PATCH.as_bytes());
        assert_eq!((diff.added, diff.removed), (3, 2));
        assert!(!diff.binary && !diff.truncated);
        let lines: Vec<(LineKind, Option<u32>, Option<u32>, &str)> = diff
            .lines
            .iter()
            .map(|line| (line.kind, line.old, line.new, &*line.text))
            .collect();
        use LineKind::*;
        assert_eq!(
            lines,
            [
                (Hunk, None, None, "@@ -1,3 +1,4 @@ fn main() {"),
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
        // What is drawn is not what a patch is built from: the tab and the
        // carriage return are still in the bytes.
        assert_eq!(diff.lines[4].raw(), b"\tindented();");
        assert_eq!(diff.lines[8].raw(), b"context\r");
        let hunks: Vec<(usize, usize, bool)> = diff
            .hunks
            .iter()
            .map(|hunk| (hunk.header, hunk.end, hunk.whole))
            .collect();
        assert_eq!(hunks, [(0, 7, true), (7, 11, true)]);
        assert_eq!(diff.hunk_at(5).map(|hunk| hunk.header), Some(0));
        assert_eq!(diff.hunk_at(7).map(|hunk| hunk.header), Some(7));
        assert_eq!(
            diff.changes_in(0..11).into_iter().collect::<Vec<_>>(),
            [2, 3, 4, 9, 10]
        );
        assert!(diff.splits());
    }

    #[test]
    fn a_patch_of_picked_lines_keeps_the_index_side_and_counts_again() {
        let mut diff = Diff::parse(PATCH.as_bytes());
        // Staging the second added line alone: the removed line stays (it
        // is still in the index), the other added one is left out.
        diff.side = Some(Side::Unstaged);
        let patch = diff.patch(&BTreeSet::from([4])).unwrap();
        assert_eq!(
            String::from_utf8(patch).unwrap(),
            "diff --git a/src/main.rs b/src/main.rs
--- a/src/main.rs
+++ b/src/main.rs
@@ -1,3 +1,4 @@
 fn main() {
     old();
+\tindented();
 }
\\ No newline at end of file
"
        );
        // Unstaging the same line: the other added line stays in the index
        // (context), the removed one is not in it.
        diff.side = Some(Side::Staged);
        let patch = diff.patch(&BTreeSet::from([4, 10])).unwrap();
        assert_eq!(
            String::from_utf8(patch).unwrap(),
            "diff --git a/src/main.rs b/src/main.rs
--- a/src/main.rs
+++ b/src/main.rs
@@ -1,3 +1,4 @@
 fn main() {
     new();
+\tindented();
 }
\\ No newline at end of file
@@ -20,1 +21,2 @@
 context\r
+here
"
        );
        assert!(diff.patch(&BTreeSet::new()).is_err());
        diff.side = None;
        assert!(diff.patch(&BTreeSet::from([4])).is_err());
    }

    #[test]
    fn a_plain_header_names_the_file_as_it_is_now() {
        let header = |written: &str| {
            plain_header(written.as_bytes()).map(|header| String::from_utf8(header).unwrap())
        };
        assert_eq!(
            header("diff --git a/old.rs b/new.rs\nrename from old.rs\nrename to new.rs\n--- a/old.rs\n+++ b/new.rs\n").unwrap(),
            "diff --git a/new.rs b/new.rs\n--- a/new.rs\n+++ b/new.rs\n"
        );
        assert_eq!(
            header("diff --git a/a b.txt b/a b.txt\ndeleted file mode 100644\n--- a/a b.txt\t\n+++ /dev/null\n").unwrap(),
            "diff --git a/a b.txt b/a b.txt\n--- a/a b.txt\t\n+++ b/a b.txt\t\n"
        );
        assert_eq!(
            header("diff --git \"a/t\\tab\" \"b/t\\tab\"\n--- \"a/t\\tab\"\n+++ \"b/t\\tab\"\n")
                .unwrap(),
            "diff --git \"a/t\\tab\" \"b/t\\tab\"\n--- \"a/t\\tab\"\n+++ \"b/t\\tab\"\n"
        );
        assert_eq!(header("diff --git a/x b/x\n"), None);
    }

    #[test]
    fn a_binary_patch_has_no_lines() {
        let diff = Diff::parse(
            b"diff --git a/logo.png b/logo.png\nindex 1..2 100644\nBinary files a/logo.png and b/logo.png differ\n",
        );
        assert!(diff.binary && diff.is_empty());
        assert!(!diff.splits());
    }

    #[test]
    fn a_new_file_is_all_added_and_a_binary_one_is_not_read() {
        let diff = Diff::of_new_file(b"one\r\ntwo\n", false);
        assert_eq!(diff.added, 2);
        assert_eq!(&*diff.lines[0].text, "@@ -0,0 +1,2 @@");
        assert_eq!((diff.lines[2].new, &*diff.lines[2].text), (Some(2), "two"));
        assert_eq!(&*diff.lines[1].text, "one");
        assert!(!diff.splits());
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
    fn a_long_patch_is_cut_and_its_last_hunk_is_not_whole() {
        let mut patch = String::from("--- a/x\n+++ b/x\n@@ -1,0 +1,30000 @@\n");
        for _ in 0..MOST_LINES + 10 {
            patch.push_str("+line\n");
        }
        let mut diff = Diff::parse(patch.as_bytes());
        assert!(diff.truncated);
        assert_eq!(diff.lines.len(), MOST_LINES);
        assert!(!diff.hunks[0].whole);
        diff.side = Some(Side::Unstaged);
        assert!(diff.patch(&BTreeSet::from([1])).is_err());
    }
}
