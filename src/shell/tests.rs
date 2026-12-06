//! The shell, headless: the app's root on an engine without a window,
//! against real repositories in temporary folders. These check what the
//! views show and do; how they look needs a real host.

use std::path::Path;

use nsh_core::prelude::*;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, MemoryStorage};

use crate::git::{
    PAGE,
    tests::{git, seeded, write},
};

const SETTINGS_KEY: &str = "618git.settings.v1";

/// The app, with `open` saved as the repository that was open last.
fn start(open: Option<&Path>) -> Headless {
    let saved = open.map(|path| {
        let settings = serde_json::json!({ "open": path.display().to_string() });
        (SETTINGS_KEY.to_owned(), settings.to_string())
    });
    let mut config = EngineConfig::new(nsh_testing::windowed_root::<crate::App>());
    config.viewport = Size::new(px(1280.0), px(800.0));
    config.storage = Some(MemoryStorage::new(saved));
    Headless::start(config).unwrap()
}

#[test]
fn the_entry_form_shows_while_no_repository_is_open() {
    let mut app = start(None);
    app.wait_for("id:welcome").unwrap();
    assert!(app.shows("Choose a folder…"));
    assert!(app.shows("618GIT"));
    assert!(app.shows("Open repository"));
}

#[test]
fn a_folder_that_is_no_repository_says_so_in_the_form() {
    let folder = tempfile::tempdir().unwrap();
    let mut app = start(None);
    app.wait_for("id:welcome").unwrap();
    app.type_text("id:open-path", &folder.path().display().to_string())
        .unwrap();
    app.press("id:open-typed").unwrap();
    app.wait_for("text:/is not a Git repository\\.$/").unwrap();
    assert!(app.shows("Choose a folder…"));
}

#[test]
fn a_repository_opens_by_its_path_and_lists_its_changes() {
    let (_dir, repo) = seeded();
    write(
        &repo,
        "src/main.rs",
        "fn main() {\n    println!(\"two\");\n}\n",
    );
    write(&repo, "notes.txt", "todo\n");

    let mut app = start(None);
    app.wait_for("id:welcome").unwrap();
    app.type_text("id:open-path", &repo.root().display().to_string())
        .unwrap();
    app.submit("id:open-path").unwrap();
    app.wait_for("2 changed files").unwrap();
    // The bar names the repository and its branch; the first file's diff
    // shows.
    assert!(app.shows(&repo.name()));
    assert!(app.shows("main"));
    assert!(app.shows("notes.txt"));
    assert!(app.shows("main.rs"));
    app.wait_for("text:/^@@ -0,0 \\+1,1 @@/").unwrap();
    assert!(app.shows("todo"));
    assert!(app.shows("No remote"));

    // A press on the other file shows its diff.
    app.press("label:src/main.rs, modified").unwrap();
    app.wait_for("text:/println!\\(\"two\"\\);/").unwrap();
    assert!(app.shows("+1"));
    assert!(app.shows("−1"));
}

#[test]
fn changes_are_staged_and_committed() {
    let (_dir, repo) = seeded();
    write(&repo, "src/main.rs", "fn main() {}\n");
    write(&repo, "notes.txt", "todo\n");

    let mut app = start(Some(repo.root()));
    app.wait_for("2 changed files").unwrap();
    assert!(app.shows("Stage changes to commit"));

    // One file, by its mark.
    app.press("label:Stage notes.txt").unwrap();
    app.wait_for("2 changed files, 1 staged").unwrap();
    assert_eq!(repo.status().unwrap().staged_count(), 1);
    app.wait_for("Commit 1 file to main").unwrap();

    // All of them, by the title's.
    app.press("id:stage-all").unwrap();
    app.wait_for("2 changed files, 2 staged").unwrap();

    app.type_text("id:commit-summary", "Tidy up").unwrap();
    app.press("id:commit").unwrap();
    app.wait_for("No local changes.").unwrap();
    app.wait_for("Committed “Tidy up”.").unwrap();
    let log = repo.log(0, PAGE).unwrap();
    assert_eq!(log[0].summary, "Tidy up");
    assert_eq!(log.len(), 2);
    assert!(repo.status().unwrap().files.is_empty());
}

#[test]
fn discarding_asks_again_before_it_throws_a_change_away() {
    let (_dir, repo) = seeded();
    write(&repo, "notes.txt", "todo\n");
    let mut app = start(Some(repo.root()));
    app.wait_for("1 changed file").unwrap();

    // The question shows in place; cancelling keeps the file.
    app.long_press("label:notes.txt, new").unwrap();
    app.wait_for("Discard changes…").unwrap();
    app.press("Discard changes…").unwrap();
    app.wait_for("id:confirm-discard").unwrap();
    app.press("id:discard-cancel").unwrap();
    app.wait_for_gone("id:confirm-discard", nsh_testing::WAIT)
        .unwrap();
    assert!(repo.absolute("notes.txt").exists());

    app.long_press("label:notes.txt, new").unwrap();
    app.wait_for("Discard changes…").unwrap();
    app.press("Discard changes…").unwrap();
    app.press("id:discard-confirm").unwrap();
    app.wait_for("No local changes.").unwrap();
    assert!(!repo.absolute("notes.txt").exists());
}

#[test]
fn the_history_lists_the_commits_and_opens_the_newest() {
    let (_dir, repo) = seeded();
    write(&repo, "src/main.rs", "fn main() {}\n");
    repo.stage_all().unwrap();
    repo.commit("Empty the main function", "It printed too much.")
        .unwrap();

    let mut app = start(Some(repo.root()));
    app.wait_for("id:changes").unwrap();
    app.press("id:tab-history").unwrap();
    app.wait_for("id:commit-header").unwrap();
    assert!(app.shows("Initial commit"));
    assert!(app.shows("It printed too much."));
    assert!(app.shows("COMMIT"));
    app.wait_for("text:/^@@ -1,3 \\+1 @@/").unwrap();

    // The older commit, and its two files.
    app.press("label:Commit Initial commit").unwrap();
    app.wait_for("README.md").unwrap();
    app.wait_for("# Demo").unwrap();
}

#[test]
fn a_branch_is_made_from_the_panel_and_switched_back() {
    let (_dir, repo) = seeded();
    let mut app = start(Some(repo.root()));
    app.wait_for("id:changes").unwrap();

    app.press("id:branch").unwrap();
    app.wait_for("id:branches").unwrap();
    app.type_text("id:branch-name", "feature/login").unwrap();
    app.press("id:branch-create").unwrap();
    app.wait_for("label:Branch, feature/login").unwrap();
    assert_eq!(repo.status().unwrap().head.label(), "feature/login");
    app.wait_for_gone("id:branches", nsh_testing::WAIT).unwrap();

    app.press("id:branch").unwrap();
    app.wait_for("id:branch-main").unwrap();
    app.press("id:branch-main").unwrap();
    app.wait_for("label:Branch, main").unwrap();
    assert_eq!(repo.status().unwrap().head.label(), "main");
}

#[test]
fn the_sync_cell_takes_the_next_step_towards_the_remote() {
    let (_dir, repo) = seeded();
    let remote = tempfile::tempdir().unwrap();
    git(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    let url = remote.path().to_string_lossy().into_owned();
    git(repo.root(), &["remote", "add", "origin", &url]);

    // Not on the remote yet: the step is to publish it.
    let mut app = start(Some(repo.root()));
    app.wait_for("label:Publish branch").unwrap();
    app.press("id:sync").unwrap();
    app.wait_for("Published main to origin.").unwrap();
    app.wait_for("label:Fetch origin").unwrap();
    assert_eq!(
        repo.status().unwrap().upstream.as_deref(),
        Some("origin/main")
    );

    // A commit made in the app is one to push.
    write(&repo, "notes.txt", "todo\n");
    app.press("id:refresh").unwrap();
    app.wait_for("1 changed file").unwrap();
    app.press("id:stage-all").unwrap();
    app.wait_for("1 changed file, 1 staged").unwrap();
    app.type_text("id:commit-summary", "Add notes").unwrap();
    app.press("id:commit").unwrap();
    app.wait_for("label:Push origin 1").unwrap();
    app.press("id:sync").unwrap();
    app.wait_for("Pushed.").unwrap();
    app.wait_for("label:Fetch origin").unwrap();
    assert_eq!(repo.status().unwrap().ahead, 0);
}

#[test]
fn settings_switch_the_theme_and_keep_the_choice() {
    let storage = MemoryStorage::new([]);
    let mut config = EngineConfig::new(nsh_testing::windowed_root::<crate::App>());
    config.viewport = Size::new(px(1280.0), px(800.0));
    config.storage = Some(storage.clone());
    let mut app = Headless::start(config).unwrap();
    app.wait_for("id:welcome").unwrap();

    app.press("id:settings-button").unwrap();
    app.wait_for("id:settings").unwrap();
    assert!(app.shows("Dark"));
    app.press("id:theme-next").unwrap();
    app.wait_for("Light").unwrap();
    let saved = storage.entries().remove(SETTINGS_KEY).unwrap();
    assert!(saved.contains("\"theme\":\"light\""), "{saved}");
}
