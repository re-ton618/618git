//! What the views that draw a file's lines share (the diff, the blame): the
//! size of a row and of its text, the width of a column of line numbers,
//! and a line cut where it is very long.

use std::sync::Arc;

use nsh_core::prelude::*;

/// A row: a line of code, or a hunk's header. All are one height.
pub(super) const ROW: Points = px(20.0);
/// A line of code's text.
pub(super) const CODE_TEXT_SIZE: f32 = 11.0;
/// A line number, and the inset of its column.
pub(super) const NUMBER_TEXT_SIZE: f32 = 10.0;
pub(super) const NUMBER_PADDING: f32 = 6.0;
/// The fewest digits a number column has room for.
const NUMBER_MIN_DIGITS: usize = 3;
/// The code's inset at its far edge.
pub(super) const CODE_PADDING: f32 = 10.0;
/// A character is 0.6 of its text size wide.
pub(super) const CHARACTER_ASPECT: f32 = 0.6;
/// The most characters of a line that are drawn; a longer one (a minified
/// file's) ends in `…`.
const MOST_COLUMNS: usize = 2000;

/// How many columns `text` takes in a monospace face: one a character, two
/// for the wide ones (CJK, emoji), erring on the wide side.
pub(super) fn columns(text: &str) -> usize {
    text.chars()
        .take(MOST_COLUMNS)
        .map(|letter| if (letter as u32) < 0x1100 { 1 } else { 2 })
        .sum()
}

/// How wide a column of line numbers is, for `most`, the largest of them,
/// to fit written out.
pub(super) fn number_width(most: u32) -> f32 {
    let digits = most.to_string().len().max(NUMBER_MIN_DIGITS);
    digits as f32 * NUMBER_TEXT_SIZE * CHARACTER_ASPECT + 2.0 * NUMBER_PADDING
}

/// A line's text as a row draws it: the line's own text, not a copy of it
/// (a row is given another line at every step of a scroll), cut where it
/// is very long.
pub(super) fn clipped(text: &Arc<str>) -> SharedString {
    let fits = text.len() <= MOST_COLUMNS || text.chars().nth(MOST_COLUMNS).is_none();
    if fits {
        SharedString::from(Arc::clone(text))
    } else {
        let mut cut: String = text.chars().take(MOST_COLUMNS).collect();
        cut.push('…');
        SharedString::from(cut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_characters_take_two_columns() {
        assert_eq!(columns("let x = 1;"), 10);
        assert_eq!(columns("日本語"), 6);
        assert_eq!(columns(""), 0);
    }

    #[test]
    fn a_very_long_line_is_cut() {
        let short: Arc<str> = "let x = 1;".into();
        assert_eq!(&*clipped(&short), "let x = 1;");
        let long: Arc<str> = "x".repeat(MOST_COLUMNS + 5).into();
        let cut = clipped(&long);
        assert_eq!(cut.chars().count(), MOST_COLUMNS + 1);
        assert!(cut.ends_with('…'));
    }
}
