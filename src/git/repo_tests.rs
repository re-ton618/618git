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
    assert_eq!(repo.log(&LogFilter::default(), 0, PAGE).unwrap().len(), 41);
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
    assert_eq!(repo.log(&LogFilter::default(), 0, PAGE).unwrap().len(), 41);
}

#[test]
fn a_clone_that_cannot_be_made_says_why_and_leaves_nothing() {
    let parent = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let nowhere = parent.path().join("nowhere.git");
    let error = Repo::clone_from(&nowhere.to_string_lossy(), parent.path(), &stop, |_| {});
    let error = error.unwrap_err().to_string();
    // In the words of the Git that runs: older ones and newer ones differ.
    assert!(
        error.contains("does not appear to be a git repository")
            || error.contains("does not exist"),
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

    assert_eq!(repo.operation().unwrap(), None);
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
    let (theirs, summary, _) = merging(&repo);
    assert_eq!(theirs, "other");
    assert_eq!(summary, "Merge branch 'other'");
    let status = repo.status().unwrap();
    assert_eq!(
        status.file("README.md").unwrap().kind,
        ChangeKind::Conflicted
    );
    // What merged cleanly is staged already.
    assert_eq!(status.file("theirs.txt").unwrap().staged, Staged::All);
    // No commit while a file is in conflict.
    assert!(repo.commit(&summary, "", None).is_err());

    // Given up: as before it began.
    repo.abort_operation(OperationKind::Merge).unwrap();
    assert_eq!(repo.operation().unwrap(), None);
    assert!(repo.status().unwrap().files.is_empty());
    assert!(repo.abort_operation(OperationKind::Merge).is_err());

    // Again, settled this time: the file staged, the commit concludes it.
    assert!(matches!(
        repo.merge("other").unwrap(),
        Merged::Conflicted(_)
    ));
    write(&repo, "README.md", "# Ours and theirs\n");
    let status = repo.status().unwrap();
    repo.stage(status.file("README.md").unwrap()).unwrap();
    let (_, summary, description) = merging(&repo);
    repo.commit(&summary, &description, None).unwrap();
    assert_eq!(repo.operation().unwrap(), None);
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
    // A pull that merges, whatever the machine's own Git config chose
    // (`pull.rebase = true` would rebase instead).
    git(repo.root(), &["config", "pull.rebase", "false"]);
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
    let (_, summary, _) = merging(&repo);
    assert!(summary.starts_with("Merge branch 'main' of"), "{summary}");
    let status = repo.status().unwrap();
    assert_eq!(
        status.file("README.md").unwrap().kind,
        ChangeKind::Conflicted
    );
}

/// [`diverged`] with `other` checked out and rebased onto `main`: stopped
/// at its one commit, in conflict.
fn stopped_rebase() -> (tempfile::TempDir, Repo) {
    let (dir, repo) = diverged();
    git(repo.root(), &["checkout", "--quiet", "other"]);
    let rebased = std::process::Command::new("git")
        .current_dir(repo.root())
        .args(["-c", "rerere.enabled=false", "rebase", "main"])
        .env("GIT_EDITOR", "true")
        .output()
        .unwrap();
    assert!(!rebased.status.success(), "the rebase did not stop");
    (dir, repo)
}

/// The summaries of the commit checked out and of its parent.
fn top_two(repo: &Repo) -> Vec<String> {
    let commits = repo.log(&LogFilter::default(), 0, 2).unwrap();
    commits.into_iter().map(|commit| commit.summary).collect()
}

#[test]
fn a_rebase_that_stops_is_continued_skipped_or_given_up() {
    // Continued: refused while the conflict stands, then done.
    let (_dir, repo) = stopped_rebase();
    assert_eq!(
        repo.operation().unwrap(),
        Some(Operation::Rebase {
            branch: "other".to_owned(),
            step: Some((1, 1)),
        })
    );
    assert!(matches!(
        repo.continue_operation(OperationKind::Rebase).unwrap(),
        Outcome::Stopped(_)
    ));
    assert!(repo.operation().unwrap().is_some());
    write(&repo, "README.md", "# Ours and theirs\n");
    let status = repo.status().unwrap();
    repo.stage(status.file("README.md").unwrap()).unwrap();
    assert_eq!(
        repo.continue_operation(OperationKind::Rebase).unwrap(),
        Outcome::Done
    );
    assert_eq!(repo.operation().unwrap(), None);
    assert_eq!(top_two(&repo), ["Theirs", "Ours"]);

    // Skipped: the commit is left out.
    let (_dir, repo) = stopped_rebase();
    assert_eq!(
        repo.skip_operation(OperationKind::Rebase).unwrap(),
        Outcome::Done
    );
    assert_eq!(repo.operation().unwrap(), None);
    assert_eq!(top_two(&repo)[0], "Ours");

    // Given up: as before it began.
    let (_dir, repo) = stopped_rebase();
    repo.abort_operation(OperationKind::Rebase).unwrap();
    assert_eq!(repo.operation().unwrap(), None);
    assert_eq!(top_two(&repo)[0], "Theirs");
    assert!(repo.status().unwrap().files.is_empty());

    // A merge is concluded by its commit: it has neither.
    let (_dir, repo) = diverged();
    assert!(matches!(
        repo.merge("other").unwrap(),
        Merged::Conflicted(_)
    ));
    assert!(repo.continue_operation(OperationKind::Merge).is_err());
    assert!(repo.skip_operation(OperationKind::Merge).is_err());
}

#[test]
fn the_history_is_searched_by_its_terms() {
    let (_dir, repo) = seeded();
    write(&repo, "notes.txt", "n\n");
    repo.stage_all().unwrap();
    git(
        repo.root(),
        &[
            "commit",
            "--quiet",
            "--author=Ada <ada@example.com>",
            "-m",
            "Add notes",
        ],
    );
    repo.create_branch("other").unwrap();
    write(&repo, "theirs.txt", "t\n");
    repo.stage_all().unwrap();
    repo.commit("Theirs", "", None).unwrap();
    git(repo.root(), &["checkout", "--quiet", "main"]);

    let found = |query: &str| -> Vec<String> {
        let commits = repo.log(&LogFilter::parse(query), 0, PAGE).unwrap();
        commits.into_iter().map(|commit| commit.summary).collect()
    };
    assert_eq!(found("author:ada"), ["Add notes"]);
    assert_eq!(found("path:notes.txt"), ["Add notes"]);
    assert_eq!(found("initial"), ["Initial commit"]);
    // Every word, in any order; a quoted part as it is written.
    assert_eq!(found("COMMIT initial"), ["Initial commit"]);
    assert!(found("\"commit initial\"").is_empty());
    assert!(found("initial notes").is_empty());
    assert_eq!(found("author:ada notes"), ["Add notes"]);
    assert!(found("author:ada initial").is_empty());
    assert_eq!(found("branch:other")[0], "Theirs");
    assert_eq!(found("")[0], "Add notes");
    assert!(found("before:2000-01-01").is_empty());
    let error = repo
        .log(&LogFilter::parse("branch:nope"), 0, PAGE)
        .unwrap_err();
    assert!(error.to_string().contains("Bad revision"), "{error}");
}

/// The newest commit of `branch`.
fn tip(repo: &Repo, branch: &str) -> Commit {
    let filter = LogFilter::parse(&format!("branch:{branch}"));
    repo.log(&filter, 0, 1).unwrap().remove(0)
}

#[test]
fn a_commit_is_cherry_picked_and_reverted() {
    let (_dir, repo) = seeded();
    repo.create_branch("other").unwrap();
    write(&repo, "theirs.txt", "t\n");
    repo.stage_all().unwrap();
    repo.commit("Theirs", "", None).unwrap();
    git(repo.root(), &["checkout", "--quiet", "main"]);

    let theirs = tip(&repo, "other");
    assert_eq!(repo.cherry_pick(&theirs).unwrap(), Outcome::Done);
    assert!(repo.absolute("theirs.txt").exists());
    let error = repo.cherry_pick(&tip(&repo, "main")).unwrap_err();
    assert!(
        error.to_string().contains("has this commit already"),
        "{error}"
    );

    let picked = tip(&repo, "main");
    assert_eq!(repo.revert(&picked).unwrap(), Outcome::Done);
    assert!(!repo.absolute("theirs.txt").exists());
    let top = tip(&repo, "main");
    assert!(top.summary.starts_with("Revert \""), "{}", top.summary);
}

#[test]
fn a_cherry_pick_that_stops_is_continued() {
    let (_dir, repo) = diverged();
    let Outcome::Stopped(_) = repo.cherry_pick(&tip(&repo, "other")).unwrap() else {
        panic!("the cherry-pick did not stop");
    };
    let Some(Operation::CherryPick { commit }) = repo.operation().unwrap() else {
        panic!("no cherry-pick is in progress");
    };
    assert!(commit.ends_with(" Theirs"), "{commit}");
    write(&repo, "README.md", "# Ours and theirs\n");
    let status = repo.status().unwrap();
    repo.stage(status.file("README.md").unwrap()).unwrap();
    assert_eq!(
        repo.continue_operation(OperationKind::CherryPick).unwrap(),
        Outcome::Done
    );
    assert_eq!(repo.operation().unwrap(), None);
    assert_eq!(tip(&repo, "main").summary, "Theirs");
}

#[test]
fn a_file_is_blamed_at_a_commit_and_in_the_working_tree() {
    let (_dir, repo) = seeded();
    write(
        &repo,
        "src/main.rs",
        "fn main() {\n    println!(\"two\");\n}\n",
    );
    repo.stage_all().unwrap();
    repo.commit("Print two", "", None).unwrap();
    let head = tip(&repo, "main").id;

    let blame = repo.blame(&BlameOf::at(&head, "src/main.rs")).unwrap();
    let summaries: Vec<&str> = blame
        .lines
        .iter()
        .map(|line| blame.commits[line.commit as usize].summary.as_str())
        .collect();
    assert_eq!(summaries, ["Initial commit", "Print two", "Initial commit"]);
    assert_eq!(blame.lines[1].number, 2);

    write(
        &repo,
        "src/main.rs",
        "fn start() {\n    println!(\"two\");\n}\n",
    );
    let blame = repo.blame(&BlameOf::working_tree("src/main.rs")).unwrap();
    assert!(blame.commits[blame.lines[0].commit as usize].uncommitted());
    assert!(!blame.commits[blame.lines[1].commit as usize].uncommitted());
    assert!(repo.blame(&BlameOf::working_tree("nope.rs")).is_err());
}

#[test]
fn a_file_renamed_and_not_committed_is_blamed_where_it_was() {
    let (_dir, repo) = seeded();
    git(repo.root(), &["mv", "src/main.rs", "src/start.rs"]);
    write(
        &repo,
        "src/start.rs",
        "fn main() {\n    println!(\"two\");\n}\n",
    );
    let committed = |of: &BlameOf| -> Vec<bool> {
        let blame = repo.blame(of).unwrap();
        let lines = blame.lines.iter();
        lines
            .map(|line| !blame.commits[line.commit as usize].uncommitted())
            .collect()
    };
    // Where the working tree has it, Git knows no history of it.
    assert_eq!(
        committed(&BlameOf::working_tree("src/start.rs")),
        [false, false, false]
    );
    assert_eq!(
        committed(&BlameOf {
            rev: None,
            path: "src/main.rs".to_owned(),
            renamed_to: Some("src/start.rs".to_owned()),
        }),
        [true, false, true]
    );

    // A file Git does not track has no lines to blame.
    write(&repo, "notes.txt", "n\n");
    assert!(repo.blame(&BlameOf::working_tree("notes.txt")).is_err());
}

/// The merge in progress: what is merged in, and the message Git wrote for
/// the commit that concludes it, its first line and the rest.
fn merging(repo: &Repo) -> (String, String, String) {
    let Some(Operation::Merge {
        theirs,
        summary,
        description,
    }) = repo.operation().unwrap()
    else {
        panic!("no merge is in progress");
    };
    (theirs, summary, description)
}

#[test]
fn a_revert_that_stops_is_skipped() {
    let (_dir, repo) = seeded();
    for title in ["One", "Two"] {
        write(&repo, "README.md", &format!("# {title}\n"));
        repo.stage_all().unwrap();
        repo.commit(title, "", None).unwrap();
    }
    // Undoing `One` would bring back the line `Two` has changed since.
    let one = repo.log(&LogFilter::default(), 1, 1).unwrap().remove(0);
    let Outcome::Stopped(said) = repo.revert(&one).unwrap() else {
        panic!("the revert did not stop");
    };
    assert!(said.starts_with("Could not revert"), "{said}");
    let Some(Operation::Revert { commit }) = repo.operation().unwrap() else {
        panic!("no revert is in progress");
    };
    assert!(commit.ends_with(" One"), "{commit}");

    assert_eq!(
        repo.skip_operation(OperationKind::Revert).unwrap(),
        Outcome::Done
    );
    assert_eq!(repo.operation().unwrap(), None);
    assert_eq!(tip(&repo, "main").summary, "Two");
    assert!(repo.status().unwrap().files.is_empty());
}

#[test]
fn a_step_that_fails_under_another_operation_is_an_error() {
    // A cherry-pick refused because a merge is in progress did not stop
    // in a conflict of its own.
    let (_dir, repo) = diverged();
    assert!(matches!(
        repo.merge("other").unwrap(),
        Merged::Conflicted(_)
    ));
    assert!(repo.cherry_pick(&tip(&repo, "other")).is_err());
    assert_eq!(merging(&repo).0, "other");
}

#[test]
fn a_series_of_patches_that_stops_is_not_a_rebase() {
    // `Theirs` as a patch, onto a `main` whose `README.md` it does not
    // apply to.
    let (_dir, repo) = diverged();
    let patches = tempfile::tempdir().unwrap();
    let out = patches.path().to_string_lossy().into_owned();
    git(
        repo.root(),
        &["format-patch", "--quiet", "-1", "other", "-o", &out],
    );
    let patch = fs::read_dir(patches.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let applied = std::process::Command::new("git")
        .current_dir(repo.root())
        .arg("am")
        .arg(&patch)
        .output()
        .unwrap();
    assert!(!applied.status.success(), "the patch applied");

    assert_eq!(
        repo.operation().unwrap(),
        Some(Operation::Am { step: Some((1, 1)) })
    );
    // Nothing was settled: it stays stopped, in Git's words.
    assert!(matches!(
        repo.continue_operation(OperationKind::Am).unwrap(),
        Outcome::Stopped(_)
    ));
    repo.abort_operation(OperationKind::Am).unwrap();
    assert_eq!(repo.operation().unwrap(), None);
    assert_eq!(tip(&repo, "main").summary, "Ours");
}

#[test]
fn a_tag_is_made_on_a_commit_and_pushed() {
    let (_dir, repo) = seeded();
    let id = tip(&repo, "main").id;
    repo.create_tag("v1", &id).unwrap();
    assert_eq!(tip(&repo, "main").tags, ["v1"]);
    assert!(repo.create_tag("v1", &id).is_err());
    for name in ["-x", "a b"] {
        let error = repo.create_tag(name, &id).unwrap_err().to_string();
        assert!(error.ends_with("is not a valid tag name."), "{error}");
    }
    assert_eq!(
        repo.create_tag("  ", &id).unwrap_err().to_string(),
        "A tag needs a name."
    );

    let remote = tempfile::tempdir().unwrap();
    git(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    let url = remote.path().to_string_lossy().into_owned();
    repo.add_remote("origin", &url).unwrap();
    repo.push_tag("origin", "v1").unwrap();
    let listed = std::process::Command::new("git")
        .args(["ls-remote", "--tags", &url])
        .output()
        .unwrap();
    let listed = String::from_utf8_lossy(&listed.stdout);
    assert!(listed.contains("refs/tags/v1"), "{listed}");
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
