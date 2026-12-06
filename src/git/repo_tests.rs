//! Cloning, making repositories, remotes, branches, merges and stashes,
//! against real Git in temporary folders.

use std::{
    fs,
    path::Path,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

use super::{
    tests::{git, init, many_commits, seeded, write},
    *,
};

/// `path` as a URL Git fetches through its transport, as it does a
/// remote's, instead of copying the folder.
fn file_url(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    format!("file:///{}", path.trim_start_matches('/'))
}

/// A bare repository holding `main` of a seeded one with some history.
fn remote_with_history() -> (tempfile::TempDir, String) {
    let (_dir, repo) = seeded();
    many_commits(&repo, 40);
    let remote = tempfile::tempdir().unwrap();
    git(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    let url = remote.path().to_string_lossy().into_owned();
    git(repo.root(), &["push", "--quiet", &url, "main"]);
    (remote, url)
}

#[test]
fn a_repository_is_cloned_with_its_progress_heard() {
    let (remote, _) = remote_with_history();
    let parent = tempfile::tempdir().unwrap();
    let url = file_url(remote.path());
    let name = remote
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        clone_target(&url, parent.path()).unwrap(),
        parent.path().join(&name)
    );

    let mut heard = Vec::new();
    let stop = AtomicBool::new(false);
    let repo =
        Repo::clone_from(&url, parent.path(), &stop, |progress| heard.push(progress)).unwrap();
    assert_eq!(repo.name(), name);
    assert_eq!(repo.log(0, PAGE).unwrap().len(), 41);
    assert_eq!(repo.remotes().unwrap(), ["origin"]);
    assert_eq!(
        repo.status().unwrap().upstream.as_deref(),
        Some("origin/main")
    );
    // What Git reported while it ran: where it clones into, and how far
    // the objects are, up to all of them.
    assert!(
        heard
            .iter()
            .any(|said| said.text.starts_with("Cloning into"))
    );
    let fractions: Vec<f32> = heard.iter().filter_map(|said| said.fraction).collect();
    assert!(!fractions.is_empty(), "{heard:?}");
    assert!(
        fractions.windows(2).all(|pair| pair[0] <= pair[1]),
        "{fractions:?}"
    );
    assert!(fractions.last().is_some_and(|last| *last >= 0.8));

    // A folder that is there with something in it is not cloned over.
    let error = Repo::clone_from(&url, parent.path(), &stop, |_| {}).unwrap_err();
    assert!(
        error
            .to_string()
            .ends_with("is already there, and is not empty."),
        "{error}"
    );
    assert_eq!(repo.log(0, PAGE).unwrap().len(), 41);
}

#[test]
fn a_clone_that_cannot_be_made_says_why_and_leaves_nothing() {
    let parent = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let nowhere = parent.path().join("nowhere.git");
    let error = Repo::clone_from(&nowhere.to_string_lossy(), parent.path(), &stop, |_| {});
    let error = error.unwrap_err().to_string();
    assert!(
        error.contains("does not appear to be a git repository"),
        "{error}"
    );
    assert!(!parent.path().join("nowhere").exists());

    // What is asked for wrongly is refused before Git is run.
    for (url, said) in [
        ("", "A clone needs the URL of a repository."),
        ("https://host/..", "https://host/.. names no repository."),
    ] {
        let error = Repo::clone_from(url, parent.path(), &stop, |_| {}).unwrap_err();
        assert_eq!(error.to_string(), said);
    }
    let error = Repo::clone_from("https://host/x.git", &nowhere, &stop, |_| {}).unwrap_err();
    assert!(error.to_string().ends_with("is not a folder."), "{error}");

    // Stopped: it ends, with nothing left of it.
    let (remote, _) = remote_with_history();
    let stopped = AtomicBool::new(true);
    let error = Repo::clone_from(&file_url(remote.path()), parent.path(), &stopped, |_| {});
    assert_eq!(error.unwrap_err().to_string(), "The clone was stopped.");
    assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 0);
}

#[test]
fn a_clone_from_a_host_that_does_not_answer_fails_in_gits_own_words() {
    // Nothing listens on this port of this machine: both transports are
    // refused, and Git says so. Neither waits for a name or a password
    // that there is no terminal to type into.
    let parent = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    for url in [
        "https://127.0.0.1:9/owner/project.git",
        "ssh://git@127.0.0.1:9/owner/project.git",
    ] {
        let began = Instant::now();
        let error = Repo::clone_from(url, parent.path(), &stop, |_| {}).unwrap_err();
        assert!(began.elapsed() < Duration::from_secs(90), "{url}");
        let said = error.to_string();
        assert!(
            !said.is_empty() && !said.starts_with("Git failed"),
            "{url}: {said}"
        );
        assert!(!parent.path().join("project").exists(), "{url}");
    }
}

#[test]
fn a_folder_becomes_a_repository_and_gets_a_remote() {
    let folder = tempfile::tempdir().unwrap();
    assert!(Repo::open(folder.path()).is_err());
    let repo = Repo::init(folder.path()).unwrap();
    assert!(matches!(repo.status().unwrap().head, Head::Unborn(_)));
    // Again, it is the repository it is.
    assert_eq!(Repo::init(folder.path()).unwrap(), repo);
    assert!(Repo::init(&folder.path().join("missing")).is_err());

    assert!(repo.remotes().unwrap().is_empty());
    repo.add_remote(" origin ", " https://example.com/owner/project.git ")
        .unwrap();
    assert_eq!(repo.remotes().unwrap(), ["origin"]);
    let url = run::text(repo.root(), &["remote", "get-url", "origin"]).unwrap();
    assert_eq!(url.trim(), "https://example.com/owner/project.git");
    // Git refuses a second one of the name; the app, one with no name, and
    // one that would read as an option.
    assert!(
        repo.add_remote("origin", "https://example.com/b.git")
            .is_err()
    );
    assert!(repo.add_remote("", "https://example.com/b.git").is_err());
    assert!(repo.add_remote("other", " ").is_err());
    assert!(repo.add_remote("--mirror", "x").is_err());
    assert_eq!(repo.remotes().unwrap(), ["origin"]);
}

/// The branches' names, in their own order: by name, as the list's order is
/// by when each last moved, which a test's commits do within one second.
fn names(repo: &Repo) -> Vec<String> {
    let branches = repo.branches().unwrap();
    let mut names: Vec<String> = branches.into_iter().map(|branch| branch.name).collect();
    names.sort();
    names
}

#[test]
fn branches_are_renamed_and_deleted_and_an_unmerged_one_is_kept_until_forced() {
    let (_dir, repo) = seeded();
    repo.create_branch("feature").unwrap();
    write(&repo, "feature.txt", "f\n");
    repo.stage_all().unwrap();
    repo.commit("Feature", "", None).unwrap();
    git(repo.root(), &["branch", "merged"]);
    git(repo.root(), &["checkout", "--quiet", "main"]);
    git(repo.root(), &["branch", "same"]);

    // The one checked out, and another.
    repo.rename_branch("main", "trunk").unwrap();
    repo.rename_branch("same", "spare").unwrap();
    assert_eq!(
        repo.status().unwrap().head,
        Head::Branch("trunk".to_owned())
    );
    assert_eq!(names(&repo), ["feature", "merged", "spare", "trunk"]);
    assert!(repo.rename_branch("spare", "feature").is_err());
    assert!(repo.rename_branch("spare", "bad..name").is_err());
    assert!(repo.rename_branch("spare", " ").is_err());

    // A branch whose commits are all here goes at once.
    assert_eq!(repo.delete_branch("spare", false).unwrap(), Deletion::Done);
    // The one checked out never does.
    assert!(repo.delete_branch("trunk", false).is_err());
    assert!(repo.delete_branch("trunk", true).is_err());
    // One with a commit of its own is kept, in Git's words, until forced.
    let Deletion::Unmerged(said) = repo.delete_branch("feature", false).unwrap() else {
        panic!("an unmerged branch was deleted");
    };
    assert!(said.contains("not fully merged"), "{said}");
    assert_eq!(names(&repo), ["feature", "merged", "trunk"]);
    assert_eq!(repo.delete_branch("feature", true).unwrap(), Deletion::Done);
    assert_eq!(names(&repo), ["merged", "trunk"]);
    assert!(repo.delete_branch("gone", false).is_err());
}

/// A repository where `main` and `other` both changed the first line of
/// `README.md`, with `main` checked out.
fn diverged() -> (tempfile::TempDir, Repo) {
    let (dir, repo) = seeded();
    repo.create_branch("other").unwrap();
    write(&repo, "README.md", "# Theirs\n");
    write(&repo, "theirs.txt", "t\n");
    repo.stage_all().unwrap();
    repo.commit("Theirs", "", None).unwrap();
    git(repo.root(), &["checkout", "--quiet", "main"]);
    write(&repo, "README.md", "# Ours\n");
    repo.stage_all().unwrap();
    repo.commit("Ours", "", None).unwrap();
    (dir, repo)
}

#[test]
fn a_branch_merges_in_and_a_merge_already_made_says_so() {
    let (_dir, repo) = seeded();
    repo.create_branch("feature").unwrap();
    write(&repo, "feature.txt", "f\n");
    repo.stage_all().unwrap();
    repo.commit("Feature", "", None).unwrap();
    git(repo.root(), &["checkout", "--quiet", "main"]);

    assert_eq!(repo.merging().unwrap(), None);
    assert_eq!(repo.merge("feature").unwrap(), Merged::Done);
    assert!(repo.absolute("feature.txt").exists());
    assert_eq!(repo.merge("feature").unwrap(), Merged::UpToDate);
    assert!(repo.merge("no-such-branch").is_err());
    assert!(repo.merge("--abort").is_err());
    assert_eq!(
        repo.delete_branch("feature", false).unwrap(),
        Deletion::Done
    );
}

#[test]
fn a_merge_that_stops_in_conflict_is_concluded_by_a_commit_or_given_up() {
    let (_dir, repo) = diverged();
    let Merged::Conflicted(said) = repo.merge("other").unwrap() else {
        panic!("the merge did not stop");
    };
    assert!(said.contains("Automatic merge failed"), "{said}");
    let merging = repo.merging().unwrap().unwrap();
    assert_eq!(merging.theirs, "other");
    assert_eq!(merging.summary, "Merge branch 'other'");
    let status = repo.status().unwrap();
    assert_eq!(
        status.file("README.md").unwrap().kind,
        ChangeKind::Conflicted
    );
    // What merged cleanly is staged already.
    assert_eq!(status.file("theirs.txt").unwrap().staged, Staged::All);
    // No commit while a file is in conflict.
    assert!(repo.commit(&merging.summary, "", None).is_err());

    // Given up: as before it began.
    repo.abort_merge().unwrap();
    assert_eq!(repo.merging().unwrap(), None);
    assert!(repo.status().unwrap().files.is_empty());
    assert!(repo.abort_merge().is_err());

    // Again, settled this time: the file staged, the commit concludes it.
    assert!(matches!(
        repo.merge("other").unwrap(),
        Merged::Conflicted(_)
    ));
    write(&repo, "README.md", "# Ours and theirs\n");
    let status = repo.status().unwrap();
    repo.stage(status.file("README.md").unwrap()).unwrap();
    let merging = repo.merging().unwrap().unwrap();
    repo.commit(&merging.summary, &merging.description, None)
        .unwrap();
    assert_eq!(repo.merging().unwrap(), None);
    let last = repo.last_commit().unwrap().unwrap();
    assert_eq!(
        (last.parents, last.summary.as_str()),
        (2, "Merge branch 'other'")
    );
    assert_eq!(last.fixed(), Some("merge commit"));
}

#[test]
fn a_pull_that_stops_in_conflict_leaves_a_merge_in_progress() {
    let (_dir, repo) = seeded();
    let remote = tempfile::tempdir().unwrap();
    git(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    let url = remote.path().to_string_lossy().into_owned();
    repo.add_remote("origin", &url).unwrap();
    repo.publish("origin", "main").unwrap();
    let other = tempfile::tempdir().unwrap();
    git(other.path(), &["clone", "--quiet", &url, "."]);
    let theirs = init(other.path());
    write(&theirs, "README.md", "# Theirs\n");
    theirs.stage_all().unwrap();
    theirs.commit("Theirs", "", None).unwrap();
    theirs.push().unwrap();

    write(&repo, "README.md", "# Ours\n");
    repo.stage_all().unwrap();
    repo.commit("Ours", "", None).unwrap();
    repo.fetch().unwrap();
    assert!(repo.pull().is_err());
    let merging = repo.merging().unwrap().unwrap();
    assert!(
        merging.summary.starts_with("Merge branch 'main' of"),
        "{}",
        merging.summary
    );
    let status = repo.status().unwrap();
    assert_eq!(
        status.file("README.md").unwrap().kind,
        ChangeKind::Conflicted
    );
}

#[test]
fn changes_are_stashed_shown_and_brought_back() {
    let (_dir, repo) = seeded();
    assert_eq!(
        repo.stash_all("").unwrap_err().to_string(),
        "There are no changes to stash."
    );
    assert!(repo.stashes().unwrap().is_empty());

    // Staged, not staged, and not tracked: all of it goes.
    write(&repo, "README.md", "# Demo\n\nStaged.\n");
    repo.stage_all().unwrap();
    write(&repo, "src/main.rs", "fn main() {}\n");
    write(&repo, "notes/todo.txt", "todo\n");
    repo.stash_all("Half an idea").unwrap();
    assert!(repo.status().unwrap().files.is_empty());
    assert!(!repo.absolute("notes/todo.txt").exists());
    let stashes = repo.stashes().unwrap();
    assert_eq!(stashes.len(), 1);
    let stash = stashes[0].clone();
    assert_eq!(
        (stash.name.as_str(), stash.title()),
        ("stash@{0}", "Half an idea")
    );
    assert!(stash.time > 0);

    // It shows as a commit does: its files, the untracked one among them,
    // each with its diff.
    let detail = repo.stash_detail(&stash).unwrap();
    assert_eq!(detail.commit.summary, "Half an idea");
    let files: Vec<(&str, ChangeKind)> = detail
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.kind))
        .collect();
    assert_eq!(
        files,
        [
            ("README.md", ChangeKind::Modified),
            ("notes/todo.txt", ChangeKind::Untracked),
            ("src/main.rs", ChangeKind::Modified),
        ]
    );
    let diffs: Vec<(u32, u32)> = detail
        .files
        .iter()
        .map(|file| {
            let diff = repo.diff_commit_file(&detail.commit.id, file).unwrap();
            (diff.added, diff.removed)
        })
        .collect();
    assert_eq!(diffs, [(2, 0), (1, 0), (1, 3)]);

    // Applied: the changes are back, what was staged staged, and the stash
    // stays.
    repo.stash_apply(&stash).unwrap();
    let status = repo.status().unwrap();
    let back: Vec<(&str, Staged)> = status
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.staged))
        .collect();
    assert_eq!(
        back,
        [
            ("README.md", Staged::All),
            ("notes/todo.txt", Staged::None),
            ("src/main.rs", Staged::None),
        ]
    );
    assert_eq!(repo.stashes().unwrap().len(), 1);
    // Onto changes it would overwrite, Git refuses, and the stash stays.
    assert!(repo.stash_apply(&stash).is_err());
    assert_eq!(repo.stashes().unwrap().len(), 1);

    // A second stash is the newest; the first is still told by its commit.
    repo.stash_all("").unwrap();
    let stashes = repo.stashes().unwrap();
    assert_eq!(stashes.len(), 2);
    assert_eq!(stashes[1].id, stash.id);
    assert!(stashes[0].title().starts_with("WIP on main"));
    // Dropped by the name it had when it was listed, it is the one that
    // goes, not the one that has that name now.
    repo.stash_drop(&stash).unwrap();
    let left = repo.stashes().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, stashes[0].id);
    assert_eq!(
        repo.stash_drop(&stash).unwrap_err().to_string(),
        "That stash is gone."
    );

    // Popped: back, and gone from the list.
    repo.stash_pop(&left[0]).unwrap();
    assert!(repo.stashes().unwrap().is_empty());
    assert_eq!(repo.status().unwrap().files.len(), 3);
    assert!(repo.absolute("notes/todo.txt").exists());
}
