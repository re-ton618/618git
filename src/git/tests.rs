//! The backend against real repositories, made in temporary folders with
//! the machine's own `git`.

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use tempfile::TempDir;

use super::*;

/// Runs `git args` in `dir` as a test's setup; it must work.
pub(crate) fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A new repository on branch `main`, with an identity of its own and no
/// signing, so that commits work on any machine.
pub(crate) fn init(dir: &Path) -> Repo {
    git(dir, &["init", "--quiet", "--initial-branch=main"]);
    git(dir, &["config", "user.name", "Test"]);
    git(dir, &["config", "user.email", "test@example.com"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
    git(dir, &["config", "core.autocrlf", "false"]);
    Repo::open(dir).expect("the folder is a repository")
}

/// A repository with one commit, of `README.md` and `src/main.rs`.
pub(crate) fn seeded() -> (TempDir, Repo) {
    let dir = tempfile::tempdir().unwrap();
    let repo = init(dir.path());
    write(&repo, "README.md", "# Demo\n");
    write(
        &repo,
        "src/main.rs",
        "fn main() {\n    println!(\"one\");\n}\n",
    );
    repo.stage_all().unwrap();
    repo.commit("Initial commit", "", None).unwrap();
    (dir, repo)
}

pub(crate) fn write(repo: &Repo, path: &str, contents: &str) {
    let on_disk = repo.absolute(path);
    fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
    fs::write(on_disk, contents).unwrap();
}

/// `count` more commits on `main` (`Commit 1` to `Commit <count>`), each
/// rewriting `log.txt`, made in one go by `git fast-import`: a history long
/// enough to page, in the time a few commits take.
pub(crate) fn many_commits(repo: &Repo, count: usize) {
    let mut stream = String::new();
    for round in 1..=count {
        let (message, contents) = (format!("Commit {round}"), format!("round {round}\n"));
        stream.push_str("commit refs/heads/main\n");
        stream.push_str(&format!(
            "committer Test <test@example.com> {} +0000\n",
            1_700_000_000 + round
        ));
        stream.push_str(&format!("data {}\n{message}\n", message.len()));
        if round == 1 {
            stream.push_str("from refs/heads/main^0\n");
        }
        stream.push_str(&format!(
            "M 100644 inline log.txt\ndata {}\n{contents}\n",
            contents.len()
        ));
    }
    let mut import = Command::new("git")
        .current_dir(repo.root())
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .expect("git runs");
    import
        .stdin
        .take()
        .unwrap()
        .write_all(stream.as_bytes())
        .unwrap();
    assert!(import.wait().unwrap().success());
    // The branch moved under the working tree: bring the files along.
    git(repo.root(), &["reset", "--quiet", "--hard"]);
}

fn kinds(status: &Status) -> Vec<(&str, ChangeKind, Staged)> {
    status
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.kind, file.staged))
        .collect()
}

#[test]
fn a_folder_that_is_no_repository_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let error = Repo::open(dir.path()).unwrap_err().to_string();
    assert!(error.ends_with("is not a Git repository."), "{error}");
    let missing = dir.path().join("nowhere");
    let error = Repo::open(&missing).unwrap_err().to_string();
    assert!(error.ends_with("is not a folder."), "{error}");
}

#[test]
fn a_repository_opens_from_a_folder_inside_it() {
    let (dir, repo) = seeded();
    let inside = Repo::open(&dir.path().join("src")).unwrap();
    assert_eq!(inside, repo);
    assert_eq!(
        repo.name(),
        dir.path().file_name().unwrap().to_string_lossy()
    );
}

#[test]
fn a_new_repository_stages_and_commits_its_first_files() {
    let dir = tempfile::tempdir().unwrap();
    let repo = init(dir.path());
    let status = repo.status().unwrap();
    assert_eq!(status.head, Head::Unborn("main".to_owned()));
    assert!(status.files.is_empty());
    assert!(repo.log(&LogFilter::default(), 0, PAGE).unwrap().is_empty());

    write(&repo, "a.txt", "a\n");
    write(&repo, "dir/b.txt", "b\n");
    let status = repo.status().unwrap();
    assert_eq!(
        kinds(&status),
        [
            ("a.txt", ChangeKind::Untracked, Staged::None),
            ("dir/b.txt", ChangeKind::Untracked, Staged::None),
        ]
    );
    let diff = repo
        .diff_change(&status.files[0], Side::Unstaged, false)
        .unwrap();
    assert_eq!((diff.added, diff.removed), (1, 0));
    // A file Git does not track yet is staged whole.
    assert_eq!(diff.side, None);

    repo.stage(&status.files[0]).unwrap();
    let status = repo.status().unwrap();
    assert_eq!(status.files[0].staged, Staged::All);
    assert_eq!(status.files[0].kind, ChangeKind::Added);
    // Nothing to reset to yet: unstaging takes the file out of the index.
    repo.unstage(&status.files[0], false).unwrap();
    assert_eq!(repo.status().unwrap().staged_count(), 0);

    repo.stage_all().unwrap();
    assert_eq!(repo.status().unwrap().staged_count(), 2);
    repo.commit("First", "With a body.\n\nIn two paragraphs.", None)
        .unwrap();

    let status = repo.status().unwrap();
    assert_eq!(status.head, Head::Branch("main".to_owned()));
    assert!(status.files.is_empty());
    let log = repo.log(&LogFilter::default(), 0, PAGE).unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].summary, "First");
    assert_eq!(log[0].author, "Test");
    assert!(log[0].refs.contains(&"main".to_owned()));
    let detail = repo.commit_detail(&log[0]).unwrap();
    assert_eq!(detail.body, "With a body.\n\nIn two paragraphs.");
    let paths: Vec<&str> = detail.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["a.txt", "dir/b.txt"]);
    assert!(
        detail
            .files
            .iter()
            .all(|file| file.kind == ChangeKind::Added)
    );
    // The first commit's diff is against nothing.
    let diff = repo.diff_commit_file(&log[0].id, &detail.files[0]).unwrap();
    assert_eq!((diff.added, diff.removed), (1, 0));
}

#[test]
fn changes_stage_partially_and_discard() {
    let (_dir, repo) = seeded();
    write(
        &repo,
        "src/main.rs",
        "fn main() {\n    println!(\"two\");\n}\n",
    );
    write(&repo, "notes [draft].txt", "todo\n");
    fs::remove_file(repo.absolute("README.md")).unwrap();

    let status = repo.status().unwrap();
    assert_eq!(
        kinds(&status),
        [
            ("README.md", ChangeKind::Deleted, Staged::None),
            ("notes [draft].txt", ChangeKind::Untracked, Staged::None),
            ("src/main.rs", ChangeKind::Modified, Staged::None),
        ]
    );
    let main = status.file("src/main.rs").unwrap().clone();
    let diff = repo.diff_change(&main, Side::Unstaged, true).unwrap();
    assert_eq!((diff.added, diff.removed), (1, 1));
    assert_eq!(diff.lines[0].kind, LineKind::Hunk);
    assert_eq!(diff.side, Some(Side::Unstaged));

    // Staged, then changed again: part of the change is in the index. Each
    // side shows its own part.
    repo.stage(&main).unwrap();
    write(
        &repo,
        "src/main.rs",
        "fn main() {\n    println!(\"three\");\n}\n",
    );
    let status = repo.status().unwrap();
    let main = status.file("src/main.rs").unwrap().clone();
    assert_eq!(main.staged, Staged::Partial);
    let said = |side: Side, word: &str| {
        let diff = repo.diff_change(&main, side, true).unwrap();
        assert_eq!(diff.side, Some(side));
        let has = |kind: LineKind| {
            let mut lines = diff.lines.iter();
            lines.any(|line| line.kind == kind && line.text.contains(word))
        };
        (has(LineKind::Removed), has(LineKind::Added))
    };
    assert_eq!(said(Side::Staged, "one"), (true, false));
    assert_eq!(said(Side::Staged, "two"), (false, true));
    assert_eq!(said(Side::Unstaged, "two"), (true, false));
    assert_eq!(said(Side::Unstaged, "three"), (false, true));
    repo.unstage(&main, true).unwrap();
    assert_eq!(repo.status().unwrap().staged_count(), 0);

    // A name with pattern characters is taken as it is.
    let notes = status.file("notes [draft].txt").unwrap().clone();
    repo.stage(&notes).unwrap();
    let staged = repo.status().unwrap();
    assert_eq!(
        staged.file("notes [draft].txt").unwrap().staged,
        Staged::All
    );
    assert_eq!(staged.staged_count(), 1);

    // Discarding: the new file goes, staged or not; the others come back.
    for path in ["notes [draft].txt", "src/main.rs", "README.md"] {
        let status = repo.status().unwrap();
        repo.discard(status.file(path).unwrap(), true).unwrap();
    }
    assert!(repo.status().unwrap().files.is_empty());
    assert!(!repo.absolute("notes [draft].txt").exists());
    assert!(repo.absolute("README.md").exists());
    let main = fs::read_to_string(repo.absolute("src/main.rs")).unwrap();
    assert!(main.contains("one"));
}

#[test]
fn a_staged_rename_shows_both_paths_and_discards_whole() {
    let (_dir, repo) = seeded();
    git(repo.root(), &["mv", "README.md", "GUIDE.md"]);
    let status = repo.status().unwrap();
    assert_eq!(
        kinds(&status),
        [("GUIDE.md", ChangeKind::Renamed, Staged::All)]
    );
    assert_eq!(status.files[0].orig_path.as_deref(), Some("README.md"));

    repo.commit("Rename the guide", "", None).unwrap();
    let log = repo.log(&LogFilter::default(), 0, PAGE).unwrap();
    let detail = repo.commit_detail(&log[0]).unwrap();
    assert_eq!(detail.files.len(), 1);
    assert_eq!(detail.files[0].kind, ChangeKind::Renamed);
    assert_eq!(detail.files[0].orig_path.as_deref(), Some("README.md"));

    git(repo.root(), &["mv", "GUIDE.md", "MANUAL.md"]);
    let status = repo.status().unwrap();
    repo.discard(&status.files[0], true).unwrap();
    assert!(repo.status().unwrap().files.is_empty());
    assert!(repo.absolute("GUIDE.md").exists());
    assert!(!repo.absolute("MANUAL.md").exists());
}

#[test]
fn a_commit_needs_a_summary_and_something_staged() {
    let (_dir, repo) = seeded();
    assert_eq!(
        repo.commit("  ", "", None).unwrap_err().to_string(),
        "A commit needs a summary."
    );
    assert!(repo.commit("Nothing", "", None).is_err());
    assert_eq!(repo.log(&LogFilter::default(), 0, PAGE).unwrap().len(), 1);
}

#[test]
fn the_history_pages_and_a_commit_shows_what_it_changed() {
    let (_dir, repo) = seeded();
    for round in 0..5 {
        write(&repo, "src/main.rs", &format!("fn main() {{ {round} }}\n"));
        repo.stage_all().unwrap();
        repo.commit(&format!("Round {round}"), "", None).unwrap();
    }
    let all = repo.log(&LogFilter::default(), 0, PAGE).unwrap();
    assert_eq!(all.len(), 6);
    assert_eq!(all[0].summary, "Round 4");
    assert_eq!(all[5].summary, "Initial commit");
    assert_eq!(all[0].parents, [all[1].id.clone()]);
    assert!(all[5].parents.is_empty());
    assert!(!all[0].date.is_empty() && all[0].time > 0);

    let page = repo.log(&LogFilter::default(), 2, 2).unwrap();
    let summaries: Vec<&str> = page.iter().map(|commit| commit.summary.as_str()).collect();
    assert_eq!(summaries, ["Round 2", "Round 1"]);
    assert!(repo.log(&LogFilter::default(), 6, PAGE).unwrap().is_empty());

    let detail = repo.commit_detail(&all[0]).unwrap();
    assert_eq!(detail.files.len(), 1);
    assert_eq!(detail.files[0].kind, ChangeKind::Modified);
    let diff = repo.diff_commit_file(&all[0].id, &detail.files[0]).unwrap();
    assert_eq!((diff.added, diff.removed), (1, 1));
}

#[test]
fn branches_are_made_listed_and_switched() {
    let (_dir, repo) = seeded();
    repo.create_branch("feature/login").unwrap();
    assert_eq!(
        repo.status().unwrap().head,
        Head::Branch("feature/login".to_owned())
    );
    let branches = repo.branches().unwrap();
    let names: Vec<(&str, bool)> = branches
        .iter()
        .map(|branch| (branch.name.as_str(), branch.current))
        .collect();
    assert_eq!(names, [("feature/login", true), ("main", false)]);

    let main = branches
        .iter()
        .find(|branch| branch.name == "main")
        .unwrap();
    repo.checkout(main).unwrap();
    assert_eq!(repo.status().unwrap().head, Head::Branch("main".to_owned()));

    assert!(repo.create_branch("bad..name").is_err());
    assert!(repo.create_branch("main").is_err());
    assert_eq!(
        repo.create_branch(" ").unwrap_err().to_string(),
        "A branch needs a name."
    );
}

#[test]
fn a_branch_publishes_pushes_and_pulls_through_its_remote() {
    let (_dir, repo) = seeded();
    let remote = tempfile::tempdir().unwrap();
    git(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    assert!(repo.remotes().unwrap().is_empty());
    let url = remote.path().to_string_lossy().into_owned();
    git(repo.root(), &["remote", "add", "origin", &url]);
    assert_eq!(repo.remotes().unwrap(), ["origin"]);

    assert_eq!(repo.status().unwrap().upstream, None);
    repo.publish("origin", "main").unwrap();
    let status = repo.status().unwrap();
    assert_eq!(status.upstream.as_deref(), Some("origin/main"));
    assert_eq!((status.ahead, status.behind), (0, 0));

    write(&repo, "README.md", "# Demo\n\nMore.\n");
    repo.stage_all().unwrap();
    repo.commit("Say more", "", None).unwrap();
    assert_eq!(repo.status().unwrap().ahead, 1);
    repo.push().unwrap();
    assert_eq!(repo.status().unwrap().ahead, 0);

    // Someone else's clone pushes; a fetch sees it, a pull brings it in.
    let other = tempfile::tempdir().unwrap();
    git(other.path(), &["clone", "--quiet", &url, "."]);
    let theirs = init(other.path());
    write(&theirs, "theirs.txt", "hello\n");
    theirs.stage_all().unwrap();
    theirs.commit("Theirs", "", None).unwrap();
    theirs.push().unwrap();

    repo.fetch().unwrap();
    assert_eq!(repo.status().unwrap().behind, 1);
    repo.pull().unwrap();
    assert_eq!(repo.status().unwrap().behind, 0);
    assert!(repo.absolute("theirs.txt").exists());
    assert_eq!(
        repo.log(&LogFilter::default(), 0, PAGE).unwrap()[0].summary,
        "Theirs"
    );
}

#[test]
fn an_untracked_file_shows_as_far_as_it_is_read() {
    let (_dir, repo) = seeded();
    for (bytes, cut) in [(diff::MOST_BYTES, false), (diff::MOST_BYTES + 1, true)] {
        write(&repo, "data.txt", &"0".repeat(bytes));
        let status = repo.status().unwrap();
        let file = status.file("data.txt").unwrap();
        let diff = repo.diff_change(file, Side::Unstaged, true).unwrap();
        assert_eq!(diff.lines[1].text.len(), diff::MOST_BYTES);
        assert_eq!(diff.truncated, cut);
    }
}

#[test]
fn the_refs_are_the_same_until_a_commit_a_branch_or_a_tag_moves() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(init(dir.path()).refs().unwrap(), None);

    let (_dir, repo) = seeded();
    let mut seen = vec![repo.refs().unwrap()];
    write(&repo, "README.md", "# Changed\n");
    repo.stage_all().unwrap();
    assert_eq!(repo.refs().unwrap(), seen[0]);

    let moves: [&dyn Fn(); 4] = [
        &|| repo.commit("Second", "", None).unwrap(),
        &|| git(repo.root(), &["tag", "v1"]),
        &|| git(repo.root(), &["branch", "other", "HEAD~1"]),
        &|| git(repo.root(), &["checkout", "--quiet", "other"]),
    ];
    for moved in moves {
        moved();
        let now = repo.refs().unwrap();
        assert!(now.is_some() && !seen.contains(&now));
        seen.push(now);
    }
}
