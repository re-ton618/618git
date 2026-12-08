//! How figures read: how long ago, how many.

use std::time::{SystemTime, UNIX_EPOCH};

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const WEEK: i64 = 7 * DAY;
const MONTH: i64 = 30 * DAY;
const YEAR: i64 = 365 * DAY;

/// Now, in seconds since the Unix epoch.
pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

/// How long before `now` the moment `then` was, in the largest unit that
/// fits (`5m`, `3d`); nothing within the minute.
fn passed(now: i64, then: i64) -> Option<String> {
    let passed = (now - then).max(0);
    let (count, unit) = match passed {
        ..MINUTE => return None,
        MINUTE..HOUR => (passed / MINUTE, "m"),
        HOUR..DAY => (passed / HOUR, "h"),
        DAY..WEEK => (passed / DAY, "d"),
        WEEK..MONTH => (passed / WEEK, "w"),
        MONTH..YEAR => (passed / MONTH, "mo"),
        _ => (passed / YEAR, "y"),
    };
    Some(format!("{count}{unit}"))
}

/// How long ago `then` was (`5m ago`, `3d ago`): a note at a line's far
/// edge.
pub(crate) fn ago(now: i64, then: i64) -> String {
    passed(now, then).map_or_else(|| "just now".to_owned(), |passed| format!("{passed} ago"))
}

/// How old what was made at `then` is (`5m`, `3d`): a column of ages.
pub(crate) fn age(now: i64, then: i64) -> String {
    passed(now, then).unwrap_or_else(|| "now".to_owned())
}

/// `text` with its first letter in upper case: a sentence's start.
pub(crate) fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// `count` of a thing, its name in the singular or with an `s`
/// (`1 file`, `3 files`).
pub(crate) fn counted(count: usize, thing: &str) -> String {
    if count == 1 {
        format!("1 {thing}")
    } else {
        format!("{count} {thing}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_in_their_largest_unit() {
        let now = 10 * YEAR;
        let said = |passed: i64| ago(now, now - passed);
        assert_eq!(said(0), "just now");
        assert_eq!(said(59), "just now");
        assert_eq!(said(MINUTE), "1m ago");
        assert_eq!(said(HOUR - 1), "59m ago");
        assert_eq!(said(5 * HOUR), "5h ago");
        assert_eq!(said(6 * DAY), "6d ago");
        assert_eq!(said(3 * WEEK), "3w ago");
        assert_eq!(said(4 * MONTH), "4mo ago");
        assert_eq!(said(2 * YEAR + DAY), "2y ago");
        // A clock that is behind the commit's.
        assert_eq!(ago(now, now + HOUR), "just now");
        assert_eq!(age(now, now - 59), "now");
        assert_eq!(age(now, now - 4 * MONTH), "4mo");
    }

    #[test]
    fn counts_take_the_plural() {
        assert_eq!(counted(0, "file"), "0 files");
        assert_eq!(counted(1, "file"), "1 file");
        assert_eq!(counted(12, "commit"), "12 commits");
    }
}
