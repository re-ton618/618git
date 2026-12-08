//! What changed inside a line edited in place: the words a removed line
//! and the added line that took its place do not share, marked on both.

use std::ops::Range;

use super::diff::{DiffLine, LineKind};

/// The most runs of changed words a line marks; more are joined.
pub(crate) const MOST_MARKS: usize = 3;
/// A line longer than this many bytes is not compared word by word.
const MOST_BYTES: usize = 512;
/// The most token pairs compared (old × new) before the middle is marked
/// whole.
const MOST_PAIRS: usize = 40_000;
/// Past this share (in tenths) of a line's bytes that are not whitespace
/// marked, the two lines are different lines, not one line edited.
const MOST_MARKED_TENTHS: usize = 6;

/// Marks what changed inside the lines of `lines` that were edited in
/// place: a run of removed lines followed by as many added lines, paired
/// by position.
pub(super) fn mark(lines: &mut [DiffLine]) {
    let mut at = 0;
    while at < lines.len() {
        if lines[at].kind != LineKind::Removed {
            at += 1;
            continue;
        }
        let mut removed = Vec::new();
        while at < lines.len() && matches!(lines[at].kind, LineKind::Removed | LineKind::Note) {
            if lines[at].kind == LineKind::Removed {
                removed.push(at);
            }
            at += 1;
        }
        let mut added = Vec::new();
        while at < lines.len() && matches!(lines[at].kind, LineKind::Added | LineKind::Note) {
            if lines[at].kind == LineKind::Added {
                added.push(at);
            }
            at += 1;
        }
        if removed.len() == added.len() {
            for (old, new) in removed.into_iter().zip(added) {
                let (before, after) = lines.split_at_mut(new);
                pair(&mut before[old], &mut after[0]);
            }
        }
    }
}

/// Marks the words `old` and `new` do not share, when they read as one
/// line edited.
fn pair(old: &mut DiffLine, new: &mut DiffLine) {
    if old.text.len() > MOST_BYTES || new.text.len() > MOST_BYTES {
        return;
    }
    let (old_marks, new_marks) = changed(&old.text, &new.text);
    if old_marks.is_empty()
        || new_marks.is_empty()
        || too_much(&old.text, &old_marks)
        || too_much(&new.text, &new_marks)
    {
        return;
    }
    old.marks = Some(old_marks.into());
    new.marks = Some(new_marks.into());
}

/// What a letter is to the words of a line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    /// A letter, a digit or `_`: a run of them is a word.
    Word,
    /// Whitespace: a run of it is one too.
    Space,
    /// Anything else is a word alone.
    Other,
}

impl Class {
    fn of(letter: char) -> Self {
        if letter.is_alphanumeric() || letter == '_' {
            Self::Word
        } else if letter.is_whitespace() {
            Self::Space
        } else {
            Self::Other
        }
    }
}

/// The words of `text`, as byte ranges: a run of letters, digits and `_`,
/// a run of whitespace, or any other character alone.
fn tokens(text: &str) -> Vec<Range<usize>> {
    let mut tokens: Vec<Range<usize>> = Vec::new();
    let mut last = None;
    for (at, letter) in text.char_indices() {
        let class = Class::of(letter);
        let end = at + letter.len_utf8();
        match tokens.last_mut() {
            Some(token) if class != Class::Other && last == Some(class) => token.end = end,
            _ => tokens.push(at..end),
        }
        last = Some(class);
    }
    tokens
}

/// Which of the tokens of `a` and `b` are not in their longest common run.
fn uncommon(a: &[&str], b: &[&str]) -> (Vec<bool>, Vec<bool>) {
    let (n, m) = (a.len(), b.len());
    // `table[i][j]`: the longest common run of `a[i..]` and `b[j..]`.
    let mut table = vec![0_u16; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[at(i, j)] = if a[i] == b[j] {
                table[at(i + 1, j + 1)] + 1
            } else {
                table[at(i + 1, j)].max(table[at(i, j + 1)])
            };
        }
    }
    let (mut a_changed, mut b_changed) = (vec![true; n], vec![true; m]);
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            a_changed[i] = false;
            b_changed[j] = false;
            (i, j) = (i + 1, j + 1);
        } else if table[at(i + 1, j)] >= table[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    (a_changed, b_changed)
}

/// The marks of `old` and of `new`: the runs of words each has that the
/// other has not.
fn changed(old: &str, new: &str) -> (Vec<Range<u32>>, Vec<Range<u32>>) {
    let (a, b) = (tokens(old), tokens(new));
    let a_words: Vec<&str> = a.iter().map(|token| &old[token.clone()]).collect();
    let b_words: Vec<&str> = b.iter().map(|token| &new[token.clone()]).collect();
    let mut prefix = 0;
    while prefix < a.len() && prefix < b.len() && a_words[prefix] == b_words[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < a.len() - prefix
        && suffix < b.len() - prefix
        && a_words[a.len() - 1 - suffix] == b_words[b.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let (a_middle, b_middle) = (prefix..a.len() - suffix, prefix..b.len() - suffix);
    let (a_changed, b_changed) = if a_middle.len() * b_middle.len() <= MOST_PAIRS {
        uncommon(&a_words[a_middle.clone()], &b_words[b_middle.clone()])
    } else {
        (vec![true; a_middle.len()], vec![true; b_middle.len()])
    };
    (
        runs(&a[a_middle.clone()], &a_words[a_middle], &a_changed),
        runs(&b[b_middle.clone()], &b_words[b_middle], &b_changed),
    )
}

/// The changed tokens as at most [`MOST_MARKS`] byte ranges: those that
/// touch or have only whitespace between them joined, then the closest
/// ones while there are too many.
fn runs(tokens: &[Range<usize>], words: &[&str], changed: &[bool]) -> Vec<Range<u32>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    let mut last: Option<usize> = None;
    for (at, token) in tokens.iter().enumerate().filter(|(at, _)| changed[*at]) {
        let joins = last.is_some_and(|last| {
            words[last + 1..at]
                .iter()
                .all(|word| word.chars().all(char::is_whitespace))
        });
        match runs.last_mut() {
            Some(run) if joins => run.end = token.end,
            _ => runs.push(token.clone()),
        }
        last = Some(at);
    }
    while runs.len() > MOST_MARKS {
        let closest = (0..runs.len() - 1)
            .min_by_key(|&at| runs[at + 1].start - runs[at].end)
            .unwrap_or(0);
        let next = runs.remove(closest + 1);
        runs[closest].end = next.end;
    }
    // Within a line of at most `MOST_BYTES`, which a `u32` holds.
    runs.into_iter()
        .map(|run| run.start as u32..run.end as u32)
        .collect()
}

/// Whether `marks` cover so much of `text` that it reads as another line.
fn too_much(text: &str, marks: &[Range<u32>]) -> bool {
    let solid = |part: &str| {
        part.bytes()
            .filter(|byte| !byte.is_ascii_whitespace())
            .count()
    };
    let marked: usize = marks
        .iter()
        .map(|mark| solid(&text[mark.start as usize..mark.end as usize]))
        .sum();
    marked * 10 > solid(text) * MOST_MARKED_TENTHS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::Diff;

    /// The lines of a diff of one hunk that has `old` removed and `new`
    /// added.
    fn edited(old: &[&str], new: &[&str]) -> Vec<DiffLine> {
        let mut patch = format!(
            "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1,{} +1,{} @@\n",
            old.len(),
            new.len()
        );
        for line in old {
            patch.push_str(&format!("-{line}\n"));
        }
        for line in new {
            patch.push_str(&format!("+{line}\n"));
        }
        Diff::parse(patch.as_bytes()).lines
    }

    fn marked(line: &DiffLine) -> Vec<&str> {
        line.marks
            .as_deref()
            .into_iter()
            .flatten()
            .map(|mark| &line.text[mark.start as usize..mark.end as usize])
            .collect()
    }

    #[test]
    fn the_words_an_edit_changed_are_marked_on_both_lines() {
        let lines = edited(&["let x = old_name(1);"], &["let x = new_name(1);"]);
        assert_eq!(marked(&lines[1]), ["old_name"]);
        assert_eq!(marked(&lines[2]), ["new_name"]);

        let lines = edited(&["a = 1; b = 2;"], &["a = 3; b = 4;"]);
        assert_eq!(marked(&lines[1]), ["1", "2"]);
        assert_eq!(marked(&lines[2]), ["3", "4"]);

        // Multi-byte letters: the marks are on their boundaries.
        let lines = edited(&["a = \"é\";"], &["a = \"ö\";"]);
        for line in &lines[1..] {
            for mark in line.marks.as_deref().into_iter().flatten() {
                assert!(line.text.is_char_boundary(mark.start as usize));
                assert!(line.text.is_char_boundary(mark.end as usize));
            }
        }
        assert_eq!(marked(&lines[2]), ["ö"]);
    }

    #[test]
    fn lines_that_are_not_one_line_edited_are_not_marked() {
        // One removed for two added: no pairs.
        let lines = edited(&["a = 1;"], &["a = 2;", "b = 3;"]);
        assert!(lines.iter().all(|line| line.marks.is_none()));
        // Two lines that have little in common.
        let lines = edited(&["call(this, that)"], &["let total = 5;"]);
        assert!(lines.iter().all(|line| line.marks.is_none()));
    }

    #[test]
    fn the_pieces_of_a_line_make_it_up() {
        let lines = edited(&["a = 1; b = 2;"], &["a = 3; b = 4;"]);
        for line in &lines {
            assert_eq!(line.pieces().concat(), &*line.text);
        }
        assert_eq!(lines[2].pieces(), ["a = ", "3", "; b = ", "4", ";", "", ""]);
        assert_eq!(lines[0].pieces()[1..], ["", "", "", "", "", ""]);
    }

    #[test]
    fn more_changed_words_than_a_line_marks_are_joined_by_the_closest() {
        let lines = edited(
            &["a keep b keep c keep d keep"],
            &["e keep f keep g keep h keep"],
        );
        assert_eq!(marked(&lines[1]), ["a keep b", "c", "d"]);
        assert_eq!(marked(&lines[2]), ["e keep f", "g", "h"]);
    }

    #[test]
    fn lines_of_too_many_words_to_compare_are_marked_whole() {
        // 300 words each, and none at either end in common: 90 000 pairs.
        let (old, new) = ("(".repeat(300), ")".repeat(300));
        let whole = || vec![Range { start: 0, end: 300 }];
        assert_eq!(changed(&old, &new), (whole(), whole()));
        // Which is all of both lines: they are not one line edited.
        let lines = edited(&[old.as_str()], &[new.as_str()]);
        assert!(lines.iter().all(|line| line.marks.is_none()));
    }
}
