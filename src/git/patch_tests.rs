//! Staging and unstaging by hunk and by line, against real Git: every
//! patch the app builds is applied by `git apply`, and the index is read
//! back byte for byte.

use std::{collections::BTreeSet, fs};

use super::{
    tests::{git, init, seeded, write},
    *,
};

/// A file before and after a change: what the last commit has of it, and
/// what the working tree has (`None`: deleted).
struct Case {
    path: &'static str,
    before: &'static [u8],
    after: Option<&'static [u8]>,
}

const fn case(path: &'static str, before: &'static [u8], after: &'static [u8]) -> Case {
    Case {
        path,
        before,
        after: Some(after),
    }
}

/// Changes that a patch built from what is drawn would get wrong.
const CASES: &[Case] = &[
    case(
        "crlf.txt",
        b"one\r\ntwo\r\nthree\r\nfour\r\n",
        b"one\r\nTWO\r\nthree\r\nfour\r\nfive\r\n",
    ),
    case(
        "tabs.rs",
        b"\tif x {\n\t\ty();\n\t}\n",
        b"\tif x {\n\t\tz();\n\t\tw();  \n\t}\n",
    ),
    // No line feed at the end: before and after, only before, only after.
    case("last-changed.txt", b"a\nb\nc", b"a\nb\nC"),
    case("feed-gained.txt", b"a\nb", b"a\nb\nc\n"),
    case("feed-lost.txt", b"a\nb\n", b"a\nb"),
    case("grown.txt", b"a\nb", b"a\nb\nc"),
    case("shrunk.txt", b"a\nb\nc", b"a"),
    case("swapped.txt", b"a", b"b"),
    // The first and the last line, in two hunks.
    case(
        "ends.txt",
        b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n",
        b"one\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\ntwelve\n",
    ),
    // Added lines right beside removed ones.
    case("beside.txt", b"a\nb\nc\nd\n", b"a\nX\nY\nZ\nd\n"),
    case("emptied.txt", b"a\nb\n", b""),
    case("filled.txt", b"", b"a\nb\n"),
    Case {
        path: "gone.txt",
        before: b"a\nb\nc\n",
        after: None,
    },
    // Not UTF-8, and lines that read like a patch's own.
    case("latin1.txt", b"caf\xe9\nx\n", b"caf\xe9!\ny\n"),
    case(
        "like a patch.txt",
        b"x\n-- \ny\n",
        b"-dash\n+plus\n@@ -1 +1 @@\ndiff --git a/b b/b\n\\ back\n--- a/x\n+++ b/x\n",
    ),
];

/// Which changed lines a step of a walk picks.
#[derive(Clone, Copy)]
enum Pick {
    /// The first changed line alone.
    First,
    /// The last one alone.
    Last,
    /// All of the first hunk.
    Hunk,
}

/// `path` as a changed file, for the calls that only need to know which.
fn changed(path: &str) -> FileStatus {
    FileStatus {
        path: path.to_owned(),
        orig_path: None,
        kind: ChangeKind::Modified,
        staged: Staged::Partial,
    }
}

/// What the index has at `path`; `None` when it has no such file.
fn in_index(repo: &Repo, path: &str) -> Option<Vec<u8>> {
    run::git(repo.root(), &["show", &format!(":{path}")]).ok()
}

/// A repository whose one commit has every case's file as it was before,
/// and whose working tree has them as they are after.
fn with_cases() -> (tempfile::TempDir, Repo) {
    let dir = tempfile::tempdir().unwrap();
    let repo = init(dir.path());
    for case in CASES {
        fs::write(repo.absolute(case.path), case.before).unwrap();
    }
    repo.stage_all().unwrap();
    repo.commit("Before", "", None).unwrap();
    for case in CASES {
        match case.after {
            Some(after) => fs::write(repo.absolute(case.path), after).unwrap(),
            None => fs::remove_file(repo.absolute(case.path)).unwrap(),
        }
    }
    (dir, repo)
}

/// Stages `path`'s change (or unstages it, by `side`) a patch at a time,
/// each of the lines `pick` says, until that side has nothing left. Every
/// patch must apply.
fn walk(repo: &Repo, path: &str, side: Side, pick: Pick) {
    for step in 0..200 {
        let diff = repo.diff_change(&changed(path), side, true).unwrap();
        let changes = diff.changes_in(0..diff.lines.len());
        if changes.is_empty() {
            return;
        }
        assert_eq!(diff.side, Some(side), "{path}");
        let picked = match pick {
            Pick::First => BTreeSet::from([*changes.first().unwrap()]),
            Pick::Last => BTreeSet::from([*changes.last().unwrap()]),
            Pick::Hunk => {
                let hunk = &diff.hunks[0];
                diff.changes_in(hunk.header..hunk.end)
            }
        };
        // A line that cannot be told apart from the lines after it says so
        // (the end of a file without a line feed): the last one goes first.
        let patch = diff.patch(&picked).unwrap_or_else(|_| {
            diff.patch(&BTreeSet::from([*changes.last().unwrap()]))
                .unwrap()
        });
        if let Err(error) = repo.apply(&patch, side) {
            panic!(
                "{path}, {side:?}, step {step}: {error}\n{}",
                String::from_utf8_lossy(&patch)
            );
        }
    }
    panic!("{path}: {side:?} never ran out of changes");
}

/// Every case, staged a patch at a time until the index has the working
/// tree's file, then unstaged a patch at a time until it has the last
/// commit's again.
fn round_trip(pick: Pick) {
    let (_dir, repo) = with_cases();
    for case in CASES {
        walk(&repo, case.path, Side::Unstaged, pick);
        assert_eq!(
            in_index(&repo, case.path).as_deref(),
            case.after,
            "{} staged",
            case.path
        );
    }
    assert!(
        repo.status()
            .unwrap()
            .files
            .iter()
            .all(|file| file.staged == Staged::All)
    );
    for case in CASES {
        walk(&repo, case.path, Side::Staged, pick);
        assert_eq!(
            in_index(&repo, case.path).as_deref(),
            Some(case.before),
            "{} unstaged",
            case.path
        );
    }
    assert_eq!(repo.status().unwrap().staged_count(), 0);
}

#[test]
fn every_change_stages_and_unstages_a_line_at_a_time_from_its_start() {
    round_trip(Pick::First);
}

#[test]
fn every_change_stages_and_unstages_a_line_at_a_time_from_its_end() {
    round_trip(Pick::Last);
}

#[test]
fn every_change_stages_and_unstages_a_hunk_at_a_time() {
    round_trip(Pick::Hunk);
}

/// The lines of `diff` of `kind` whose text is `text`.
fn lines_saying(diff: &Diff, kind: LineKind, text: &str) -> BTreeSet<usize> {
    (0..diff.lines.len())
        .filter(|&index| diff.lines[index].kind == kind && *diff.lines[index].text == *text)
        .collect()
}

/// Stages the lines of `path`'s unstaged change that add (or remove)
/// `text`, and gives back what the index then has.
fn stage_lines(repo: &Repo, path: &str, kind: LineKind, text: &str) -> Vec<u8> {
    let diff = repo
        .diff_change(&changed(path), Side::Unstaged, true)
        .unwrap();
    let picked = lines_saying(&diff, kind, text);
    assert!(!picked.is_empty(), "{path} has no line {text:?}");
    repo.apply(&diff.patch(&picked).unwrap(), Side::Unstaged)
        .unwrap();
    in_index(repo, path).unwrap()
}

#[test]
fn picked_lines_are_the_only_ones_that_reach_the_index() {
    let (_dir, repo) = with_cases();
    // One added line of a block: the lines it replaces stay, as the index
    // has them, and it goes after them.
    assert_eq!(
        stage_lines(&repo, "beside.txt", LineKind::Added, "Y"),
        b"a\nb\nc\nY\nd\n"
    );
    // Then one removed line of it.
    assert_eq!(
        stage_lines(&repo, "beside.txt", LineKind::Removed, "b"),
        b"a\nc\nY\nd\n"
    );
    // The second hunk alone: the first line is still the commit's.
    assert_eq!(
        stage_lines(&repo, "ends.txt", LineKind::Added, "twelve"),
        b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\ntwelve\n"
    );
    // A carriage return and a tab are staged as they are in the file, not
    // as they are drawn.
    assert_eq!(
        stage_lines(&repo, "crlf.txt", LineKind::Added, "five"),
        b"one\r\ntwo\r\nthree\r\nfour\r\nfive\r\n"
    );
    assert_eq!(
        stage_lines(&repo, "tabs.rs", LineKind::Added, "        w();  "),
        b"\tif x {\n\t\ty();\n\t\tw();  \n\t}\n"
    );
    // One line of a deleted file: the file stays, without it.
    assert_eq!(
        stage_lines(&repo, "gone.txt", LineKind::Removed, "b"),
        b"a\nc\n"
    );
}

#[test]
fn a_line_after_a_last_line_without_a_line_feed_gives_it_one() {
    let (_dir, repo) = with_cases();
    // `c` is added after `b`, which ended the file without a line feed:
    // staged alone, it cannot follow a line that has none.
    assert_eq!(
        stage_lines(&repo, "feed-gained.txt", LineKind::Added, "c"),
        b"a\nb\nc\n"
    );
    assert_eq!(
        stage_lines(&repo, "grown.txt", LineKind::Added, "c"),
        b"a\nb\nc"
    );
    // The last line's own change: the missing line feed goes with it.
    assert_eq!(
        stage_lines(&repo, "last-changed.txt", LineKind::Added, "C"),
        b"a\nb\nc\nC"
    );
    // A line whose only change is its line feed is one change, whichever
    // of its two lines is picked.
    assert_eq!(
        stage_lines(&repo, "feed-lost.txt", LineKind::Added, "b"),
        b"a\nb"
    );
    // Unstaging the removal of the commit's last line while a line after
    // it stays staged: it comes back with a line feed.
    let diff = repo
        .diff_change(&changed("swapped.txt"), Side::Unstaged, true)
        .unwrap();
    let all = diff.changes_in(0..diff.lines.len());
    repo.apply(&diff.patch(&all).unwrap(), Side::Unstaged)
        .unwrap();
    assert_eq!(in_index(&repo, "swapped.txt").unwrap(), b"b");
    let diff = repo
        .diff_change(&changed("swapped.txt"), Side::Staged, true)
        .unwrap();
    let removed = lines_saying(&diff, LineKind::Removed, "a");
    repo.apply(&diff.patch(&removed).unwrap(), Side::Staged)
        .unwrap();
    assert_eq!(in_index(&repo, "swapped.txt").unwrap(), b"a\nb");
    // The commit's `a` has no line feed, the index's has one because `b`
    // follows it: while `b` stays, there is nothing of that to unstage,
    // and the patch says so instead of doing nothing.
    let diff = repo
        .diff_change(&changed("swapped.txt"), Side::Staged, true)
        .unwrap();
    let removed = lines_saying(&diff, LineKind::Removed, "a");
    let error = diff.patch(&removed).unwrap_err().to_string();
    assert!(error.contains("ends its file"), "{error}");
}

#[test]
fn a_patch_applies_whatever_the_users_config_says() {
    let (_dir, repo) = with_cases();
    for (key, value) in [
        ("diff.noprefix", "true"),
        ("diff.mnemonicPrefix", "true"),
        ("diff.suppressBlankEmpty", "true"),
        ("diff.context", "0"),
        ("diff.renames", "copies"),
        ("apply.whitespace", "error"),
        ("apply.ignoreWhitespace", "change"),
        ("color.ui", "always"),
    ] {
        git(repo.root(), &["config", key, value]);
    }
    // The added line ends in spaces, which `apply.whitespace=error` alone
    // would refuse.
    assert_eq!(
        stage_lines(&repo, "tabs.rs", LineKind::Added, "        w();  "),
        b"\tif x {\n\t\ty();\n\t\tw();  \n\t}\n"
    );
    for case in CASES {
        walk(&repo, case.path, Side::Unstaged, Pick::First);
        assert_eq!(in_index(&repo, case.path).as_deref(), case.after);
        walk(&repo, case.path, Side::Staged, Pick::Last);
        assert_eq!(in_index(&repo, case.path).as_deref(), Some(case.before));
    }
}

#[test]
fn lines_stage_in_a_repository_that_converts_line_endings() {
    let dir = tempfile::tempdir().unwrap();
    let repo = init(dir.path());
    git(repo.root(), &["config", "core.autocrlf", "true"]);
    // The working tree has CRLF, the index LF.
    fs::write(repo.absolute("notes.txt"), b"one\r\ntwo\r\nthree\r\n").unwrap();
    repo.stage_all().unwrap();
    repo.commit("Notes", "", None).unwrap();
    assert_eq!(in_index(&repo, "notes.txt").unwrap(), b"one\ntwo\nthree\n");
    fs::write(
        repo.absolute("notes.txt"),
        b"one\r\nTWO\r\nthree\r\nfour\r\n",
    )
    .unwrap();

    assert_eq!(
        stage_lines(&repo, "notes.txt", LineKind::Added, "four"),
        b"one\ntwo\nthree\nfour\n"
    );
    walk(&repo, "notes.txt", Side::Unstaged, Pick::First);
    assert_eq!(
        in_index(&repo, "notes.txt").unwrap(),
        b"one\nTWO\nthree\nfour\n"
    );
    let status = repo.status().unwrap();
    assert_eq!(status.file("notes.txt").unwrap().staged, Staged::All);
    walk(&repo, "notes.txt", Side::Staged, Pick::First);
    assert_eq!(in_index(&repo, "notes.txt").unwrap(), b"one\ntwo\nthree\n");
}

#[test]
fn a_new_file_and_a_renamed_one_are_unstaged_by_line() {
    let (_dir, repo) = seeded();
    // A new file, staged: its lines leave the index one at a time, and
    // with the last of them the file does.
    write(&repo, "new.txt", "a\nb\nc\n");
    git(repo.root(), &["mv", "README.md", "GUIDE.md"]);
    write(&repo, "GUIDE.md", "# Demo\n\nMore.\n");
    repo.stage_all().unwrap();

    let diff = repo
        .diff_change(&changed("new.txt"), Side::Staged, true)
        .unwrap();
    let b = lines_saying(&diff, LineKind::Added, "b");
    repo.apply(&diff.patch(&b).unwrap(), Side::Staged).unwrap();
    assert_eq!(in_index(&repo, "new.txt").unwrap(), b"a\nc\n");
    walk(&repo, "new.txt", Side::Staged, Pick::Last);
    assert_eq!(in_index(&repo, "new.txt"), None);
    let status = repo.status().unwrap();
    assert_eq!(status.file("new.txt").unwrap().kind, ChangeKind::Untracked);

    // A renamed file's edit is unstaged; its new name stays staged.
    let renamed = status.file("GUIDE.md").unwrap().clone();
    assert_eq!(renamed.kind, ChangeKind::Renamed);
    let diff = repo.diff_change(&renamed, Side::Staged, true).unwrap();
    assert_eq!(diff.side, Some(Side::Staged));
    let all = diff.changes_in(0..diff.lines.len());
    repo.apply(&diff.patch(&all).unwrap(), Side::Staged)
        .unwrap();
    assert_eq!(in_index(&repo, "GUIDE.md").unwrap(), b"# Demo\n");
    assert_eq!(in_index(&repo, "README.md"), None);
    let status = repo.status().unwrap();
    let renamed = status.file("GUIDE.md").unwrap();
    assert_eq!(
        (renamed.kind, renamed.staged, renamed.orig_path.as_deref()),
        (ChangeKind::Renamed, Staged::Partial, Some("README.md"))
    );

    // Before the first commit there is no commit to compare with: the
    // staged side is all of the file.
    let dir = tempfile::tempdir().unwrap();
    let repo = init(dir.path());
    write(&repo, "first.txt", "a\nb\n");
    repo.stage_all().unwrap();
    walk(&repo, "first.txt", Side::Staged, Pick::First);
    assert_eq!(repo.status().unwrap().staged_count(), 0);
}

#[test]
fn a_file_whose_name_git_quotes_is_patched_under_it() {
    // A tab or a quote in a name cannot be on every file system (Git for
    // Windows refuses one unless told not to), so this file is only in the
    // index: the staged side is all that is needed.
    let (_dir, repo) = seeded();
    git(repo.root(), &["config", "core.protectNTFS", "false"]);
    let blob = |contents: &[u8]| {
        let output = run::run(
            repo.root(),
            &["hash-object", "-w", "--stdin"],
            Some(contents),
        )
        .unwrap();
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let path = "odd\tname \"x\".txt";
    let entry = |id: &str| format!("100644,{id},{path}");
    git(
        repo.root(),
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &entry(&blob(b"a\nb\n")),
        ],
    );
    git(repo.root(), &["commit", "--quiet", "-m", "Odd"]);
    git(
        repo.root(),
        &["update-index", "--cacheinfo", &entry(&blob(b"a\nB\nc\n"))],
    );

    let diff = repo
        .diff_change(&changed(path), Side::Staged, true)
        .unwrap();
    assert_eq!(diff.side, Some(Side::Staged));
    let c = lines_saying(&diff, LineKind::Added, "c");
    repo.apply(&diff.patch(&c).unwrap(), Side::Staged).unwrap();
    assert_eq!(in_index(&repo, path).unwrap(), b"a\nB\n");
    walk(&repo, path, Side::Staged, Pick::First);
    assert_eq!(in_index(&repo, path).unwrap(), b"a\nb\n");
}

#[test]
fn what_git_cannot_tell_apart_is_staged_whole() {
    let (_dir, repo) = seeded();
    write(&repo, "notes.txt", "todo\n");
    fs::write(repo.absolute("logo.bin"), [0_u8, 1, 2, 0, 255]).unwrap();
    git(repo.root(), &["add", "--intent-to-add", "logo.bin"]);
    let status = repo.status().unwrap();
    for path in ["notes.txt", "logo.bin"] {
        let file = status.file(path).unwrap();
        let diff = repo.diff_change(file, Side::Unstaged, true).unwrap();
        assert_eq!(diff.side, None, "{path}");
        assert!(diff.patch(&BTreeSet::from([1])).is_err());
    }

    // A file a merge left in conflict shows against the last commit.
    git(repo.root(), &["checkout", "--quiet", "-b", "other"]);
    write(&repo, "README.md", "# Theirs\n");
    repo.stage_all().unwrap();
    repo.commit("Theirs", "", None).unwrap();
    git(repo.root(), &["checkout", "--quiet", "main"]);
    write(&repo, "README.md", "# Ours\n");
    git(repo.root(), &["add", "README.md"]);
    repo.commit("Ours", "", None).unwrap();
    let merged = std::process::Command::new("git")
        .current_dir(repo.root())
        .args(["merge", "--quiet", "other"])
        .output()
        .unwrap();
    assert!(!merged.status.success());
    let status = repo.status().unwrap();
    let clash = status.file("README.md").unwrap();
    assert_eq!(clash.kind, ChangeKind::Conflicted);
    let diff = repo.diff_change(clash, Side::Unstaged, true).unwrap();
    assert_eq!(diff.side, None);
    assert!(
        diff.lines
            .iter()
            .any(|line| line.text.starts_with("<<<<<<<"))
    );
}

#[test]
fn a_large_patch_is_written_while_git_answers() {
    let (_dir, repo) = seeded();
    // A patch far larger than a pipe holds: 6000 long lines, all changed.
    let line = |round: usize, word: &str| format!("{round} {}\n", word.repeat(60));
    let before: String = (0..6000).map(|round| line(round, "before ")).collect();
    let after: String = (0..6000).map(|round| line(round, "after ")).collect();
    write(&repo, "big.txt", &before);
    repo.stage_all().unwrap();
    repo.commit("Big", "", None).unwrap();
    write(&repo, "big.txt", &after);

    let diff = repo
        .diff_change(&changed("big.txt"), Side::Unstaged, true)
        .unwrap();
    let all = diff.changes_in(0..diff.lines.len());
    let patch = diff.patch(&all).unwrap();
    assert!(patch.len() > 4 * 1024 * 1024, "{}", patch.len());
    repo.apply(&patch, Side::Unstaged).unwrap();
    assert_eq!(in_index(&repo, "big.txt").unwrap(), after.as_bytes());

    // A Git that answers while it is still being written to: each name it
    // reads, it writes a line about. Writing all of the input before
    // reading any of the answer would never end.
    let id = repo.last_commit().unwrap().unwrap().id;
    let names = format!("{id}\n").repeat(30_000);
    let output = run::run(
        repo.root(),
        &["cat-file", "--batch-check"],
        Some(names.as_bytes()),
    )
    .unwrap();
    assert_eq!(output.code, 0);
    assert_eq!(
        output.stdout.iter().filter(|&&byte| byte == b'\n').count(),
        30_000
    );

    // The same patch, the other way: the index is the commit's again.
    repo.apply(&patch, Side::Staged).unwrap();
    assert_eq!(in_index(&repo, "big.txt").unwrap(), before.as_bytes());
    // A Git that fails without reading its input says why itself.
    let refused = run::run(repo.root(), &["apply", "--no-such-option"], Some(&patch)).unwrap();
    assert_ne!(refused.code, 0);
    assert!(
        refused.stderr.contains("no-such-option"),
        "{}",
        refused.stderr
    );
}

#[test]
fn the_last_commit_is_amended_and_undone_while_it_is_only_here() {
    let (_dir, repo) = seeded();
    let first = repo.last_commit().unwrap().unwrap();
    assert_eq!(
        (first.summary.as_str(), first.description.as_str()),
        ("Initial commit", "")
    );
    assert_eq!(
        (first.parents, first.pushed, first.fixed()),
        (0, false, None)
    );

    write(&repo, "notes.txt", "todo\n");
    repo.stage_all().unwrap();
    repo.commit("Add notes", "First line.\n\nSecond paragraph.", None)
        .unwrap();
    let last = repo.last_commit().unwrap().unwrap();
    assert_eq!(last.summary, "Add notes");
    assert_eq!(last.description, "First line.\n\nSecond paragraph.");
    assert_eq!(last.parents, 1);

    // Amending: the same place in the history, the new message, and what
    // is staged now with what the commit held.
    write(&repo, "more.txt", "more\n");
    repo.stage_all().unwrap();
    let last = repo.last_commit().unwrap().unwrap();
    repo.commit("Add notes and more", "", Some(&last.id))
        .unwrap();
    let log = repo.log(&LogFilter::default(), 0, PAGE).unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].summary, "Add notes and more");
    let detail = repo.commit_detail(&log[0]).unwrap();
    let paths: Vec<&str> = detail.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["more.txt", "notes.txt"]);
    // The message alone. A commit that is no longer the last one is not
    // the one amended, nor the one undone.
    assert!(repo.commit("Notes", "", Some(&last.id)).is_err());
    let amended = repo.last_commit().unwrap().unwrap();
    repo.commit("Notes", "", Some(&amended.id)).unwrap();
    assert_eq!(
        repo.log(&LogFilter::default(), 0, PAGE).unwrap()[0].summary,
        "Notes"
    );
    assert!(repo.undo_commit(&amended).is_err());
    // Undoing: the branch is back, the commit's changes are staged.
    let last = repo.last_commit().unwrap().unwrap();
    repo.undo_commit(&last).unwrap();
    assert_eq!(repo.log(&LogFilter::default(), 0, PAGE).unwrap().len(), 1);
    let status = repo.status().unwrap();
    let staged: Vec<(&str, Staged)> = status
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.staged))
        .collect();
    assert_eq!(
        staged,
        [("more.txt", Staged::All), ("notes.txt", Staged::All)]
    );

    // The first commit has none before it: its branch is unborn again,
    // with everything staged.
    repo.unstage_all(true).unwrap();
    let first = repo.last_commit().unwrap().unwrap();
    repo.undo_commit(&first).unwrap();
    assert_eq!(repo.last_commit().unwrap(), None);
    let status = repo.status().unwrap();
    assert_eq!(status.head, Head::Unborn("main".to_owned()));
    assert!(
        status
            .file("README.md")
            .is_some_and(|file| file.staged == Staged::All)
    );
    assert!(
        status
            .file("notes.txt")
            .is_some_and(|file| file.kind == ChangeKind::Untracked)
    );
}

#[test]
fn a_pushed_commit_and_a_merge_are_not_rewritten() {
    let (_dir, repo) = seeded();
    let remote = tempfile::tempdir().unwrap();
    git(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    let url = remote.path().to_string_lossy().into_owned();
    git(repo.root(), &["remote", "add", "origin", &url]);
    repo.publish("origin", "main").unwrap();
    let pushed = repo.last_commit().unwrap().unwrap();
    assert!(pushed.pushed);
    assert_eq!(pushed.fixed(), Some("already pushed"));
    assert!(repo.undo_commit(&pushed).is_err());
    assert_eq!(repo.log(&LogFilter::default(), 0, PAGE).unwrap().len(), 1);

    // A branch made from it and not published yet: its tip is still a
    // commit the remote has.
    git(repo.root(), &["checkout", "--quiet", "-b", "feature"]);
    assert!(repo.last_commit().unwrap().unwrap().pushed);
    // A commit made on it is only here.
    write(&repo, "feature.txt", "f\n");
    repo.stage_all().unwrap();
    repo.commit("Feature", "", None).unwrap();
    assert_eq!(repo.last_commit().unwrap().unwrap().fixed(), None);

    // A merge is a commit of two parents.
    git(repo.root(), &["checkout", "--quiet", "main"]);
    write(&repo, "main.txt", "m\n");
    repo.stage_all().unwrap();
    repo.commit("Main", "", None).unwrap();
    git(
        repo.root(),
        &["merge", "--quiet", "--no-edit", "--no-ff", "feature"],
    );
    let merge = repo.last_commit().unwrap().unwrap();
    assert_eq!(merge.parents, 2);
    assert_eq!(merge.fixed(), Some("merge commit"));
    assert!(repo.undo_commit(&merge).is_err());
}
