//! The shell, headless: the app's root on an engine without a window,
//! against real repositories in temporary folders. These check what the
//! views show and do; how they look needs a real host.

use std::path::Path;

use nsh_core::prelude::*;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, MemoryStorage, StubNetwork, StubResponse};

use crate::git::{
    LineKind, LogFilter, PAGE, Repo, Side, Staged,
    tests::{git, init, many_commits, seeded, write},
};

const SETTINGS_KEY: &str = "618git.settings.v1";

/// The app, with `open` saved as the repository that was open last.
fn start(open: Option<&Path>) -> Headless {
    let saved = open.map(|path| {
        let settings = serde_json::json!({ "open": path.display().to_string() });
        (SETTINGS_KEY.to_owned(), settings.to_string())
    });
    Headless::start(desktop(MemoryStorage::new(saved))).unwrap()
}

/// The app as it runs on a desktop, where there is a mouse to hover and
/// to turn the wheel with, in a window of the default size.
fn desktop(storage: std::sync::Arc<MemoryStorage>) -> EngineConfig {
    let mut config = EngineConfig::new(nsh_testing::windowed_root::<crate::App>());
    config.viewport = Size::new(px(1280.0), px(800.0));
    config.environment.os = nsh_core::platform::Os::Windows;
    config.environment.idiom = nsh_core::platform::Idiom::Desktop;
    config.storage = Some(storage);
    config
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
fn a_repository_without_changes_opens_its_folder_elsewhere() {
    let (_dir, repo) = seeded();
    let settings = serde_json::json!({
        "open": repo.root().display().to_string(),
        "editor": "custom",
        "custom_editor": { "name": "My Editor", "command": "my-editor --wait" },
    });
    let storage = MemoryStorage::new(Some((SETTINGS_KEY.to_owned(), settings.to_string())));
    let mut app = Headless::start(desktop(storage)).unwrap();
    app.wait_for("id:no-changes").unwrap();
    let lead = format!("Nothing in {} differs from its last commit.", repo.name());
    assert!(app.shows(&lead));
    // The editor's button is the editor, by its name.
    app.wait_for("id:open-in-editor >> text:My Editor").unwrap();
    assert!(app.shows("Open folder"));

    // Its secondary button changes the default, in Settings.
    app.right_click("id:open-in-editor").unwrap();
    app.wait_for("Change default…").unwrap();
    app.press("text:Change default…").unwrap();
    app.wait_for("id:settings").unwrap();
    // The rows that add an editor only show from "Other…".
    assert!(!app.shows("Location"));
    app.press("label:Editor").unwrap();
    app.press("text:Other…").unwrap();
    app.wait_for("id:other-editor").unwrap();
    assert!(app.shows("Location"));
    app.press("id:other-editor-remove").unwrap();
    app.wait_for_gone("text:My Editor", std::time::Duration::from_secs(5))
        .unwrap();
    app.press("id:panel-close").unwrap();

    // A change takes its place.
    write(&repo, "notes.txt", "todo\n");
    app.press("id:refresh").unwrap();
    app.wait_for("1 changed file").unwrap();
    assert!(!app.shows(&lead));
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
    assert!(app.shows("Add remote"));

    // A press on the other file shows its diff.
    app.press("label:src/main.rs, modified").unwrap();
    app.wait_for("text:/println!\\(\"two\"\\);/").unwrap();
    assert!(app.shows("+1"));
    assert!(app.shows("−1"));
}

#[test]
fn a_changed_word_is_marked_in_its_line() {
    let (_dir, repo) = seeded();
    write(
        &repo,
        "src/main.rs",
        "fn main() {\n    println!(\"two\");\n}\n",
    );
    let mut app = start(Some(repo.root()));
    app.wait_for("label:src/main.rs, modified").unwrap();
    app.press("label:src/main.rs, modified").unwrap();
    app.wait_for("text:/println!\\(\"two\"\\);/").unwrap();

    // The word each line has that the other has not sits on a tint of its
    // own; the rest of the code does not.
    let marked = |word: &str| {
        let style = app
            .screen()
            .span_style(&format!("id:diff >> text:{word}"))
            .unwrap();
        style.background.is_some()
    };
    assert!(marked("two"));
    assert!(marked("one"));
    assert!(!marked("main"));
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
    let log = repo.log(&LogFilter::default(), 0, PAGE).unwrap();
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
fn a_lists_one_menu_is_about_the_row_it_is_asked_on() {
    let (_dir, repo) = seeded();
    for file in 1..=60 {
        write(&repo, &format!("many/file-{file:03}.txt"), "new\n");
    }
    let mut app = start(Some(repo.root()));
    app.wait_for("60 changed files").unwrap();

    // The secondary button: the file under the pointer.
    app.right_click("label:many/file-003.txt, new").unwrap();
    app.wait_for("Copy path").unwrap();
    app.press("Stage").unwrap();
    app.wait_for("60 changed files, 1 staged").unwrap();
    let staged = |path: &str| repo.status().unwrap().file(path).unwrap().staged;
    assert_eq!(staged("many/file-003.txt"), Staged::All);
    assert_eq!(staged("many/file-002.txt"), Staged::None);
    app.wait_for_gone("Copy path", nsh_testing::WAIT).unwrap();

    // Also once the rows are scrolled: it is the row that shows there.
    wheel_rows(&mut app, "id:changes-list", 40.0, 29.0);
    app.wait_for("label:many/file-045.txt, new").unwrap();
    app.right_click("label:many/file-045.txt, new").unwrap();
    app.wait_for("Copy path").unwrap();
    press_when_ready(&mut app, "Stage");
    app.wait_for("60 changed files, 2 staged").unwrap();
    assert_eq!(staged("many/file-045.txt"), Staged::All);
    app.wait_for_gone("Copy path", nsh_testing::WAIT).unwrap();

    // A held finger: the row it is held on.
    app.long_press("label:many/file-050.txt, new").unwrap();
    app.wait_for("Discard changes…").unwrap();
    app.press("Discard changes…").unwrap();
    app.wait_for("Discard file-050.txt").unwrap();
    app.press("id:discard-cancel").unwrap();

    // The scroll bar is no row: there is no menu about it.
    app.right_click("id:changes-list >> id:scrollbar").unwrap();
    app.wait(std::time::Duration::from_millis(100)).unwrap();
    assert!(!app.shows("Copy path"));
}

#[test]
fn a_list_has_no_menu_where_it_has_no_row() {
    let (_dir, repo) = seeded();
    write(&repo, "notes.txt", "todo\n");
    let mut app = start(Some(repo.root()));
    app.wait_for("1 changed file").unwrap();
    // The middle of the list, far below its one row.
    app.right_click("id:changes-list").unwrap();
    app.wait(std::time::Duration::from_millis(100)).unwrap();
    assert!(!app.shows("Copy path"));
    app.right_click("label:notes.txt, new").unwrap();
    app.wait_for("Copy path").unwrap();
}

#[test]
fn the_history_lists_the_commits_and_opens_the_newest() {
    let (_dir, repo) = seeded();
    write(&repo, "src/main.rs", "fn main() {}\n");
    repo.stage_all().unwrap();
    repo.commit("Empty the main function", "It printed too much.", None)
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
fn the_history_is_searched_from_its_field() {
    let (_dir, repo) = seeded();
    write(&repo, "src/main.rs", "fn main() {}\n");
    repo.stage_all().unwrap();
    repo.commit("Empty the main function", "", None).unwrap();

    let mut app = start(Some(repo.root()));
    app.wait_for("id:changes").unwrap();
    app.press("id:tab-history").unwrap();
    app.wait_for("label:Commit Empty the main function")
        .unwrap();

    // Only the first commit touched README.md.
    app.type_text("id:history-search", "path:README.md")
        .unwrap();
    app.submit("id:history-search").unwrap();
    app.wait_for_gone("label:Commit Empty the main function", nsh_testing::WAIT)
        .unwrap();
    app.wait_for("label:Commit Initial commit").unwrap();

    // Nobody made any: the list follows the typing, without Return.
    app.clear("id:history-search").unwrap();
    app.type_text("id:history-search", "author:nobody").unwrap();
    app.wait_for("No commit matches.").unwrap();

    // Cleared, every commit is back.
    app.press("id:history-search-clear").unwrap();
    app.wait_for("label:Commit Empty the main function")
        .unwrap();
}

/// Presses the view `selector` names once it takes presses: the controls
/// that change the repository wait while something runs and until the
/// repository has been read again after it.
fn press_when_ready(app: &mut Headless, selector: &str) {
    let mut failed = String::new();
    for _ in 0..200 {
        match app.press(selector) {
            Ok(()) => return,
            Err(error) => failed = error,
        }
        app.wait(std::time::Duration::from_millis(25)).unwrap();
    }
    panic!("{selector} never took a press: {failed}");
}

/// The wheel turned by `rows` rows of `height` over the view `selector`
/// names.
fn wheel_rows(app: &mut Headless, selector: &str, rows: f32, height: f32) {
    app.wheel(selector, point(px(0.0), px(rows * height)))
        .unwrap();
}

#[test]
fn a_long_history_scrolls_as_the_app_says_and_reads_its_next_pages() {
    let (_dir, repo) = seeded();
    many_commits(&repo, 700);
    let mut app = start(Some(repo.root()));
    app.wait_for("id:changes").unwrap();
    app.press("id:tab-history").unwrap();
    app.wait_for("label:Commit Commit 700").unwrap();

    // The wheel moves the rows: a hundred down, the newest is out of sight
    // and the hundredth after it shows.
    wheel_rows(&mut app, "id:history-list", 100.0, 41.0);
    app.wait_for("label:Commit Commit 600").unwrap();
    app.wait_for_gone("label:Commit Commit 700", nsh_testing::WAIT)
        .unwrap();
    // Near the end of the first 300, the next 300 are read, and the rows
    // go on past where the first page ended.
    wheel_rows(&mut app, "id:history-list", 190.0, 41.0);
    app.wait_for("label:Commit Commit 410").unwrap();
    // (The page is read off the UI thread: the wheel turns until it has
    // come and the rows can go on.)
    for _ in 0..100 {
        wheel_rows(&mut app, "id:history-list", 10.0, 41.0);
        if app.shows("Commit 310") {
            break;
        }
        app.wait(std::time::Duration::from_millis(50)).unwrap();
    }
    app.wait_for("label:Commit Commit 310").unwrap();

    // The scroll keys are the list's while the pointer is over it: End
    // goes to the last commit read, and reads the rest; then to the first
    // commit of all.
    app.hover("id:history-list").unwrap();
    app.press_key("end").unwrap();
    app.wait_for("label:Commit Commit 101").unwrap();
    for _ in 0..100 {
        app.press_key("end").unwrap();
        if app.shows("Initial commit") {
            break;
        }
        app.wait(std::time::Duration::from_millis(50)).unwrap();
    }
    app.wait_for("label:Commit Initial commit").unwrap();
    app.press_key("home").unwrap();
    app.wait_for("label:Commit Commit 700").unwrap();
    app.press_key("pagedown").unwrap();
    app.wait_for_gone("label:Commit Commit 700", nsh_testing::WAIT)
        .unwrap();

    // A press on a row scrolled to opens that commit.
    app.press_key("end").unwrap();
    app.wait_for("label:Commit Commit 1").unwrap();
    app.press("label:Commit Commit 1").unwrap();
    app.wait_for("text:/^round 1$/").unwrap();
}

#[test]
fn a_long_diff_and_a_long_list_of_changes_scroll_by_the_wheel() {
    let (_dir, repo) = seeded();
    let long: String = (1..=1500).map(|line| format!("line {line}\n")).collect();
    write(&repo, "a-long.txt", &long);
    for file in 1..=120 {
        write(&repo, &format!("many/file-{file:03}.txt"), "new\n");
    }
    let mut app = start(Some(repo.root()));
    app.wait_for("121 changed files").unwrap();
    app.wait_for("text:/^line 1$/").unwrap();
    assert!(!app.shows("line 900"));

    // The diff's rows are one height: 900 of them down is line 900.
    wheel_rows(&mut app, "id:diff-lines", 900.0, 20.0);
    app.wait_for("text:/^line 900$/").unwrap();
    assert!(!app.shows("line 1"));
    app.hover("id:diff-lines").unwrap();
    app.press_key("end").unwrap();
    app.wait_for("text:/^line 1500$/").unwrap();
    app.press_key("home").unwrap();
    app.wait_for("text:/^line 1$/").unwrap();

    // The changes: a hundred files down, and the one there stages.
    assert!(!app.shows("file-100.txt"));
    wheel_rows(&mut app, "id:changes-list", 95.0, 29.0);
    app.wait_for("label:many/file-100.txt, new").unwrap();
    assert!(!app.shows("file-001.txt"));
    app.press("label:Stage many/file-100.txt").unwrap();
    app.wait_for("121 changed files, 1 staged").unwrap();
    assert!(app.shows("file-100.txt"));
}

#[test]
fn a_lists_scroll_bar_shows_while_it_scrolls_and_goes_once_it_rests() {
    let (_dir, repo) = seeded();
    for file in 1..=120 {
        write(&repo, &format!("many/file-{file:03}.txt"), "new\n");
    }
    let mut app = start(Some(repo.root()));
    app.wait_for("120 changed files").unwrap();
    let bar = "id:changes-list >> id:scrollbar";
    let shown = |screen: &nsh_testing::Screen| {
        let style = screen.view_style(bar).unwrap();
        style.expect("the changes have a scroll bar").opacity > 0.5
    };
    // At rest it is out of sight; it is 6 points of the list's right edge.
    assert!(!shown(app.screen()));
    let width = app.screen().layout(bar).unwrap().unwrap().bounds.size.width;
    assert_eq!(width, px(6.0));

    // Several moves, one after another: it shows, and stays while they go
    // on. (The wait for the rest must outlive each move that follows the
    // first.)
    for _ in 0..4 {
        wheel_rows(&mut app, "id:changes-list", 3.0, 29.0);
        app.wait(std::time::Duration::from_millis(60)).unwrap();
        assert!(shown(app.screen()));
    }
    // Half a second after the last, it goes.
    app.wait_until("the bar goes", nsh_testing::WAIT, |screen| !shown(screen))
        .unwrap();
    // And comes back with the next move.
    wheel_rows(&mut app, "id:changes-list", 3.0, 29.0);
    assert!(shown(app.screen()));
    app.wait_until("the bar goes again", nsh_testing::WAIT, |screen| {
        !shown(screen)
    })
    .unwrap();
}

#[test]
fn a_long_line_does_not_wrap_and_the_lists_say_when_they_are_empty() {
    let dir = tempfile::tempdir().unwrap();
    let repo = init(dir.path());
    let mut app = start(Some(repo.root()));
    app.wait_for("No local changes.").unwrap();
    app.press("id:tab-history").unwrap();
    app.wait_for("No commits yet.").unwrap();

    // A line far wider than the pane is still one row of the diff: the
    // line after it is the next row down.
    write(
        &repo,
        "wide.txt",
        &format!("{}\nsecond\n", "wide ".repeat(400)),
    );
    app.press("id:tab-changes").unwrap();
    app.press("id:refresh").unwrap();
    app.wait_for("text:/^second$/").unwrap();
    let top_of = |app: &Headless, wanted: &str| {
        let nodes = app.screen().layout_nodes().into_iter();
        nodes
            .filter(|node| {
                let text = node.text.as_ref();
                text.is_some_and(|text| text.text.text.starts_with(wanted))
            })
            .map(|node| node.bounds.origin.y.0)
            .next()
            .unwrap_or_else(|| panic!("no text {wanted:?}"))
    };
    let (first, second) = (top_of(&app, "wide wide"), top_of(&app, "second"));
    assert_eq!(second - first, 20.0);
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
    let mut app = Headless::start(desktop(storage.clone())).unwrap();
    app.wait_for("id:welcome").unwrap();

    app.press("id:settings-button").unwrap();
    app.wait_for("id:settings").unwrap();
    assert!(app.shows("Dark Modern"));
    app.press("id:theme-next").unwrap();
    app.wait_for("Dark").unwrap();
    let saved = storage.entries().remove(SETTINGS_KEY).unwrap();
    assert!(saved.contains("\"theme\":\"dark\""), "{saved}");
}

/// A packaged app's assets: the update configuration alone.
struct Packaged;

impl nsh_engine::Assets for Packaged {
    fn read(&self, uri: &str) -> Result<Vec<u8>, String> {
        let config = serde_json::json!({
            "id": "com.git618.app",
            "name": "618git",
            "version": "0.2.2",
            "github": "re-ton618/618git",
        });
        match uri {
            "asset:/nsh-updater.json" => Ok(config.to_string().into_bytes()),
            _ => Err(format!("no {uri}")),
        }
    }
}

/// The app as it was packaged, its settings `settings`, whose newest
/// release is `newest`: none for a machine without a network. It is not
/// where a package is installed, so it cannot replace itself.
fn packaged(
    newest: Option<&str>,
    settings: &serde_json::Value,
) -> (
    Headless,
    std::sync::Arc<MemoryStorage>,
    std::sync::Arc<StubNetwork>,
) {
    let page = "https://github.com/re-ton618/618git/releases";
    let route = newest.map(|version| {
        let manifest = serde_json::json!({
            "id": "com.git618.app",
            "version": version,
            "notes": "618git moves on.\n\n- Updates: **checked** from Settings",
            "platforms": {
                nsh_updater::platform(): { "url": format!("{page}/download/new.tar.gz") },
            },
        });
        let mut response = StubResponse::default();
        response.status = 200;
        response.body = manifest.to_string().into_bytes();
        (format!("{page}/latest/download/latest.json"), response)
    });
    let network = std::sync::Arc::new(StubNetwork::new(route));
    let storage = MemoryStorage::new([(SETTINGS_KEY.to_owned(), settings.to_string())]);
    let mut config = desktop(storage.clone());
    config.assets = Some(std::sync::Arc::new(Packaged));
    config.network = Some(network.clone());
    (Headless::start(config).unwrap(), storage, network)
}

fn saved(storage: &MemoryStorage) -> serde_json::Value {
    serde_json::from_str(&storage.entries()[SETTINGS_KEY]).unwrap()
}

#[test]
fn a_new_version_is_offered_at_launch_until_it_is_ignored() {
    let nothing = serde_json::json!({});
    let (mut app, storage, _) = packaged(Some("9.9.9"), &nothing);
    app.wait_for("id:update-prompt").unwrap();
    assert!(app.shows("618git 9.9.9 is available"));
    assert!(app.shows("You have 0.2.2"));
    assert!(app.shows("Updates: checked from Settings"));

    // Closed, Settings has it and opens it again.
    app.press("id:update-later").unwrap();
    app.wait_for_gone("id:update-prompt", nsh_testing::WAIT)
        .unwrap();
    app.press("id:settings-button").unwrap();
    app.wait_for("9.9.9 is available.").unwrap();
    app.press("id:update-view").unwrap();
    app.wait_for("id:update-prompt").unwrap();

    app.press("id:update-ignore").unwrap();
    app.wait_for_gone("id:update-prompt", nsh_testing::WAIT)
        .unwrap();
    assert!(!app.shows("9.9.9 is available."));
    assert_eq!(saved(&storage)["ignored_update"], "9.9.9");

    // The next launch says nothing of it; the user's own check does.
    let (mut app, _, network) = packaged(Some("9.9.9"), &saved(&storage));
    app.wait_for("id:welcome").unwrap();
    app.press("id:settings-button").unwrap();
    app.wait_until("the check at launch", nsh_testing::WAIT, |screen| {
        !network.requests().is_empty() && screen.enabled("id:update-check") == Ok(true)
    })
    .unwrap();
    assert!(!app.shows("618git 9.9.9 is available"));
    app.press("id:update-check").unwrap();
    app.wait_for("id:update-prompt").unwrap();

    // An app that cannot replace itself opens the release.
    app.press("id:update-open").unwrap();
    app.wait_for_gone("id:update-prompt", nsh_testing::WAIT)
        .unwrap();
    let opened = app.screen().opened_urls();
    assert!(opened[0].ends_with("/download/new.tar.gz"), "{opened:?}");
}

#[test]
fn settings_check_for_updates_and_keep_when_and_how() {
    let off = serde_json::json!({ "update_every": 0 });
    let (mut app, storage, network) = packaged(Some("0.2.2"), &off);
    app.wait_for("id:welcome").unwrap();
    app.press("id:settings-button").unwrap();
    app.wait_for("id:update-check").unwrap();
    assert!(network.requests().is_empty(), "checks are off");
    app.press("id:update-check").unwrap();
    app.wait_for("618git is up to date.").unwrap();
    assert!(!app.shows("id:update-prompt"));

    app.press("label:Check for updates every 6 hours").unwrap();
    app.press("text:When asked").unwrap();
    assert_eq!(saved(&storage)["update_every"], 6);
    assert_eq!(saved(&storage)["update_on_quit"], false);
}

#[test]
fn a_check_that_fails_says_so_in_settings_only() {
    let (mut app, _, _) = packaged(None, &serde_json::json!({}));
    app.wait_for("id:welcome").unwrap();
    app.press("id:settings-button").unwrap();
    app.wait_for("text:/^Could not check for updates: /")
        .unwrap();
    app.press("id:update-check").unwrap();
    app.wait_for("text:/^Could not check for updates: /")
        .unwrap();
}

#[test]
fn a_development_build_does_not_update() {
    let mut app = start(None);
    app.wait_for("id:welcome").unwrap();
    app.press("id:settings-button").unwrap();
    app.wait_for("A development build does not update itself.")
        .unwrap();
    assert!(app.shows(&format!("{} (development)", env!("CARGO_PKG_VERSION"))));
}

/// The lines `side` of `path`'s change adds and takes out, as they are
/// drawn: `+text` and `-text`.
fn changed_lines(repo: &Repo, path: &str, side: Side) -> Vec<String> {
    let status = repo.status().unwrap();
    let file = status.file(path).unwrap();
    let diff = repo.diff_change(file, side, true).unwrap();
    let lines = diff.lines.iter().filter_map(|line| match line.kind {
        LineKind::Added => Some(format!("+{}", line.text)),
        LineKind::Removed => Some(format!("-{}", line.text)),
        _ => None,
    });
    lines.collect()
}

#[test]
fn a_menu_asked_for_from_the_keyboard_is_about_the_focused_row() {
    let (_dir, repo) = seeded();
    for file in 1..=3 {
        write(&repo, &format!("file-{file}.txt"), "new\n");
    }
    // Linux: where Shift+F10 asks for the menu of what has the focus.
    let settings = serde_json::json!({ "open": repo.root().display().to_string() });
    let saved = [(SETTINGS_KEY.to_owned(), settings.to_string())];
    let mut config = desktop(MemoryStorage::new(saved));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("3 changed files").unwrap();

    // Tab until a row of the list has the focus: the first one that
    // answers the key with the list's menu. Return on the menu's first
    // row, which has the focus, opens the file the menu is about.
    let asks = |app: &mut Headless| {
        app.press_key("shift+f10").unwrap();
        app.wait(std::time::Duration::from_millis(30)).unwrap();
        app.shows("Copy path")
    };
    let mut reached = false;
    for _ in 0..60 {
        app.press_key("tab").unwrap();
        if asks(&mut app) {
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab reaches the list's first row");
    app.press_key("enter").unwrap();
    app.wait_for_gone("Copy path", nsh_testing::WAIT).unwrap();
    assert_eq!(app.screen().count("text:/^file-1\\.txt$/").unwrap(), 2);

    // The focus is back on that row: Tab goes on to its mark, then to the
    // second row, whose menu is about the second file.
    app.press_key("tab").unwrap();
    app.press_key("tab").unwrap();
    assert!(asks(&mut app), "the second row has the focus");
    app.press_key("enter").unwrap();
    app.wait_for_gone("Copy path", nsh_testing::WAIT).unwrap();
    app.wait_until("the second file shows", nsh_testing::WAIT, |screen| {
        screen.count("text:/^file-2\\.txt$/") == Ok(2)
    })
    .unwrap();
}

#[test]
fn the_menus_of_a_diff_and_of_the_history_are_about_the_row_asked_on() {
    let (_dir, repo) = seeded();
    write(&repo, "notes.txt", "todo\n");
    repo.stage_all().unwrap();
    repo.commit("Add the notes", "", None).unwrap();
    write(
        &repo,
        "src/main.rs",
        "fn main() {\n    println!(\"one\");\n    more();\n    and_more();\n}\n",
    );
    let mut app = start(Some(repo.root()));
    app.wait_for("text:/more\\(\\);$/").unwrap();

    // A line of the diff: the second of the two added ones is staged alone.
    app.right_click("label:Pick added line 4 to stage").unwrap();
    app.wait_for("Copy line").unwrap();
    app.press("Stage line").unwrap();
    app.wait_until("the line is staged", nsh_testing::WAIT, |_| {
        changed_lines(&repo, "src/main.rs", Side::Staged) == ["+    and_more();"]
    })
    .unwrap();
    // A line that is no change has only what it can do.
    // Once the diff has been read again: asked before, the menu would be
    // about the rows that are being replaced.
    app.wait_for_gone("label:Pick added line 4 to stage", nsh_testing::WAIT)
        .unwrap();
    app.right_click("text:/^fn main\\(\\) \\{$/").unwrap();
    app.wait_for("Copy line").unwrap();
    assert!(app.shows("Stage hunk"));
    assert!(!app.shows("Stage line"));
    app.press_key("escape").unwrap();
    app.wait_for_gone("Copy line", nsh_testing::WAIT).unwrap();

    // A commit of the history: the older one opens from its menu.
    app.press("id:tab-history").unwrap();
    app.wait_for("label:Commit Initial commit").unwrap();
    app.right_click("label:Commit Initial commit").unwrap();
    app.wait_for("Copy commit ID").unwrap();
    app.press("Open").unwrap();
    app.wait_for("# Demo").unwrap();
    // And a file of the commit, from the menu of its files.
    app.right_click("id:commit-files >> label:src/main.rs")
        .unwrap();
    app.wait_for("Copy path").unwrap();
    app.press("Open").unwrap();
    app.wait_for("text:/println!\\(\"one\"\\);$/").unwrap();
}

#[test]
fn a_hunk_and_picked_lines_are_staged_and_unstaged_from_the_diff() {
    let (_dir, repo) = seeded();
    let numbered = |changed: &[(usize, &str)]| -> String {
        let line = |number: usize| {
            let found = changed.iter().find(|(at, _)| *at == number);
            found.map_or_else(
                || format!("line {number}\n"),
                |(_, text)| format!("{text}\n"),
            )
        };
        (1..=30).map(line).collect()
    };
    write(&repo, "list.txt", &numbered(&[]));
    repo.stage_all().unwrap();
    repo.commit("A list", "", None).unwrap();
    // Two hunks: the second line, and the last three.
    write(
        &repo,
        "list.txt",
        &numbered(&[(2, "two"), (28, "x"), (29, "y"), (30, "z")]),
    );

    let mut app = start(Some(repo.root()));
    app.wait_for("1 changed file").unwrap();
    app.wait_for("text:/^two$/").unwrap();
    // One change only so far: there is no side to choose.
    assert!(app.press("id:side-staged").is_err());

    // The first hunk's header stages it. The file is then partly staged,
    // and the diff goes on showing what is not: the second hunk.
    app.press("label:Stage hunk >> nth=0").unwrap();
    app.wait_for("1 changed file, 1 staged").unwrap();
    app.wait_for_gone("text:/^two$/", nsh_testing::WAIT)
        .unwrap();
    assert_eq!(
        changed_lines(&repo, "list.txt", Side::Staged),
        ["-line 2", "+two"]
    );
    assert_eq!(
        repo.status().unwrap().file("list.txt").unwrap().staged,
        Staged::Partial
    );

    // Lines are picked by their numbers; the header's cell stages what is
    // picked. Shift picks through to the line pressed.
    app.press("label:Pick added line 28 to stage").unwrap();
    app.wait_for("Stage 1 line").unwrap();
    app.hold_keys("shift", true).unwrap();
    app.press("label:Pick added line 29 to stage").unwrap();
    app.hold_keys("shift", false).unwrap();
    app.wait_for("Stage 2 lines").unwrap();
    // The `×` lets go of them; a press on a picked line lets go of it.
    app.press("id:unpick").unwrap();
    app.wait_for_gone("id:apply-picked", nsh_testing::WAIT)
        .unwrap();
    app.press("label:Pick added line 28 to stage").unwrap();
    app.press("label:Pick added line 30 to stage").unwrap();
    app.press("label:Pick added line 28 to stage").unwrap();
    app.wait_for("Stage 1 line").unwrap();
    app.press("id:apply-picked").unwrap();
    app.wait_until("the line is staged", nsh_testing::WAIT, |_| {
        changed_lines(&repo, "list.txt", Side::Staged) == ["-line 2", "+two", "+z"]
    })
    .unwrap();
    // What is left to stage shows: `z` is in the index now, a line both
    // sides have.
    app.wait_for("@@ -25,7 +25,6 @@ line 24").unwrap();

    // The other side: what is staged, where the same cells unstage.
    app.press("id:side-staged").unwrap();
    app.wait_for("text:/^two$/").unwrap();
    app.wait_for("text:/^z$/").unwrap();
    app.press("label:Pick added line 31 to unstage").unwrap();
    app.wait_for("Unstage 1 line").unwrap();
    app.press("id:apply-picked").unwrap();
    app.wait_for_gone("text:/^z$/", nsh_testing::WAIT).unwrap();
    app.wait_until("the line is unstaged", nsh_testing::WAIT, |_| {
        changed_lines(&repo, "list.txt", Side::Staged) == ["-line 2", "+two"]
    })
    .unwrap();
    // The last staged hunk unstaged: the file has one side again, and the
    // diff shows it.
    app.press("label:Unstage hunk").unwrap();
    app.wait_for("text:/^x$/").unwrap();
    app.wait_for("label:Stage hunk >> nth=0").unwrap();
    assert_eq!(repo.status().unwrap().staged_count(), 0);
    assert!(app.press("id:side-staged").is_err());
    // The working tree was never touched.
    assert_eq!(
        std::fs::read_to_string(repo.absolute("list.txt")).unwrap(),
        numbered(&[(2, "two"), (28, "x"), (29, "y"), (30, "z")])
    );
}

#[test]
fn a_file_git_cannot_split_has_no_cells_to_stage_a_part_of_it() {
    let (_dir, repo) = seeded();
    write(&repo, "notes.txt", "todo\nmore\n");
    let mut app = start(Some(repo.root()));
    app.wait_for("text:/^todo$/").unwrap();
    // A new file is staged whole, by its mark: its hunk's header has no
    // cell and its lines are not picked.
    assert!(app.press("label:Stage hunk").is_err());
    assert!(app.press("label:Pick added line 1 to stage").is_err());
    // Staged, it is in the index, where its lines can be told apart.
    app.press("label:Stage notes.txt").unwrap();
    app.wait_for("label:Unstage hunk").unwrap();
    app.press("label:Pick added line 2 to unstage").unwrap();
    app.press("id:apply-picked").unwrap();
    app.wait_for("id:side-unstaged").unwrap();
    assert_eq!(changed_lines(&repo, "notes.txt", Side::Staged), ["+todo"]);
}

#[test]
fn the_last_commit_is_amended_and_undone_from_the_commit_form() {
    let (_dir, repo) = seeded();
    write(&repo, "notes.txt", "todo\n");
    let mut app = start(Some(repo.root()));
    app.wait_for("1 changed file").unwrap();
    // The line names the last commit.
    app.wait_for("id:last-commit").unwrap();
    assert!(app.shows("Initial commit"));

    app.press("id:stage-all").unwrap();
    app.wait_for("1 changed file, 1 staged").unwrap();
    app.type_text("id:commit-summary", "Add notes").unwrap();
    app.press("id:commit").unwrap();
    app.wait_for("Committed “Add notes”.").unwrap();
    // The line names the commit just made, once it is read.
    app.wait_for("Add notes").unwrap();

    // Amending: the form holds the commit's message, and the commit made
    // from it takes that commit's place.
    app.type_text("id:commit-summary", "A draft").unwrap();
    app.press("id:commit-options").unwrap();
    app.press("id:amend").unwrap();
    app.wait_for("Amend the last commit").unwrap();
    app.type_text("id:commit-summary", " for later").unwrap();
    app.press("id:commit").unwrap();
    app.wait_for("Amended the last commit: “Add notes for later”.")
        .unwrap();
    let log = repo.log(&LogFilter::default(), 0, PAGE).unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].summary, "Add notes for later");
    // What was being written before is back in the form, and amending is
    // off again.
    app.wait_for("Stage changes to commit").unwrap();
    app.wait_for("Add notes for later").unwrap();

    // Undoing: the commit is gone, its change is staged, and its message
    // is in the form, so a press commits it again.
    app.press("id:commit-options").unwrap();
    app.press("id:undo-commit").unwrap();
    app.wait_for("Undid “Add notes for later”: its changes are staged again.")
        .unwrap();
    assert_eq!(repo.log(&LogFilter::default(), 0, PAGE).unwrap().len(), 1);
    assert_eq!(repo.status().unwrap().staged_count(), 1);
    app.wait_for("Commit 1 file to main").unwrap();
    app.press("id:commit").unwrap();
    app.wait_for("Committed “Add notes for later”.").unwrap();
    assert_eq!(
        repo.log(&LogFilter::default(), 0, PAGE).unwrap()[0].summary,
        "Add notes for later"
    );
}

#[test]
fn an_empty_commit_is_made_once_the_options_allow_it() {
    let (_dir, repo) = seeded();
    let mut app = start(Some(repo.root()));
    app.wait_for("id:last-commit").unwrap();
    app.wait_for("Stage changes to commit").unwrap();
    app.type_text("id:commit-summary", "Mark the release")
        .unwrap();
    assert!(app.press("id:commit").is_err());

    app.press("id:commit-options").unwrap();
    app.press("id:allow-empty").unwrap();
    app.wait_for("Empty commit to main").unwrap();
    app.press("id:commit").unwrap();
    app.wait_for("Committed “Mark the release”.").unwrap();
    let log = repo.log(&LogFilter::default(), 0, PAGE).unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].summary, "Mark the release");
    // The option was for the one commit.
    app.wait_for("Stage changes to commit").unwrap();
}

#[test]
fn a_pushed_commit_is_neither_amended_nor_undone() {
    let (_dir, repo) = seeded();
    let remote = tempfile::tempdir().unwrap();
    git(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    let url = remote.path().to_string_lossy().into_owned();
    git(repo.root(), &["remote", "add", "origin", &url]);

    let mut app = start(Some(repo.root()));
    app.wait_for("label:Publish branch").unwrap();
    // Only here so far: both are offered.
    app.press("id:commit-options").unwrap();
    app.press("id:amend").unwrap();
    app.wait_for("Amend the last commit").unwrap();
    app.press("id:sync").unwrap();
    app.wait_for("Published main to origin.").unwrap();
    // On the remote: the line says so, both cells wait, and amending,
    // which was on, is off.
    app.wait_for("already pushed").unwrap();
    app.wait_for("Stage changes to commit").unwrap();
    app.press("id:commit-options").unwrap();
    assert!(app.press("id:amend").is_err());
    assert!(app.press("id:undo-commit").is_err());
    assert_eq!(repo.log(&LogFilter::default(), 0, PAGE).unwrap().len(), 1);
}

#[test]
fn a_repository_is_cloned_from_the_entry_form() {
    let (_dir, origin) = seeded();
    let remote = tempfile::tempdir().unwrap();
    git(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    let url = remote.path().to_string_lossy().into_owned();
    git(origin.root(), &["push", "--quiet", &url, "main"]);
    let parent = tempfile::tempdir().unwrap();

    let mut app = start(None);
    app.wait_for("id:welcome").unwrap();
    app.press("id:entry-clone").unwrap();
    // Nothing to clone yet: the row waits for a URL and a folder.
    assert!(app.press("id:clone").is_err());

    // A URL that names nothing there is: the form says why, in Git's
    // words, and nothing is left of the try.
    let missing = parent.path().join("missing.git");
    app.type_text("id:clone-url", &missing.to_string_lossy())
        .unwrap();
    app.type_text("id:clone-folder", &parent.path().to_string_lossy())
        .unwrap();
    app.press("id:clone").unwrap();
    // Git before 2.5x said a path that names nothing "does not appear to be
    // a git repository"; later ones, that it "does not exist".
    app.wait_for("text:/(does not appear to be a git repository|does not exist)\\.$/")
        .unwrap();
    assert_eq!(std::fs::read_dir(parent.path()).unwrap().count(), 0);

    // The real one: it is cloned into a folder of its name, and opens.
    app.clear("id:clone-url").unwrap();
    app.type_text("id:clone-url", &url).unwrap();
    app.press("id:clone").unwrap();
    app.wait_for("id:changes").unwrap();
    app.wait_for("label:Branch, main").unwrap();
    let name = remote.path().file_name().unwrap().to_string_lossy();
    let cloned = Repo::open(&parent.path().join(&*name)).unwrap();
    assert_eq!(cloned.log(&LogFilter::default(), 0, PAGE).unwrap().len(), 1);
    assert!(app.shows(&cloned.name()));
    // It came with its remote: the next step is to fetch from it.
    app.wait_for("label:Fetch origin").unwrap();
}

#[test]
fn a_folder_that_is_no_repository_is_made_one_from_the_form() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("notes.txt"), "todo\n").unwrap();
    let mut app = start(None);
    app.wait_for("id:welcome").unwrap();
    // Nothing to make one of yet.
    assert!(app.press("id:create-repository").is_err());
    app.type_text("id:open-path", &folder.path().display().to_string())
        .unwrap();
    app.press("id:open-typed").unwrap();
    app.wait_for("text:/is not a Git repository\\.$/").unwrap();

    app.press("id:create-repository").unwrap();
    app.wait_for("1 changed file").unwrap();
    assert!(app.shows("notes.txt"));
    let made = Repo::open(folder.path()).unwrap();
    assert!(made.last_commit().unwrap().is_none());
    // No commit yet: there is none to amend or undo.
    app.wait_for("No commits yet").unwrap();
    app.press("id:commit-options").unwrap();
    assert!(app.press("id:undo-commit").is_err());
}

#[test]
fn a_remote_is_added_from_the_sync_cell() {
    let (_dir, repo) = seeded();
    let remote = tempfile::tempdir().unwrap();
    git(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    let mut app = start(Some(repo.root()));
    app.wait_for("label:Add remote").unwrap();
    app.press("id:sync").unwrap();
    app.wait_for("id:remote").unwrap();
    // It needs a URL.
    assert!(app.press("id:remote-add").is_err());
    app.type_text("id:remote-url", &remote.path().to_string_lossy())
        .unwrap();
    app.press("id:remote-add").unwrap();
    app.wait_for("Added the remote origin.").unwrap();
    app.wait_for_gone("id:remote", nsh_testing::WAIT).unwrap();
    assert_eq!(repo.remotes().unwrap(), ["origin"]);
    // With a remote, the cell is the next step towards it again.
    app.wait_for("label:Publish branch").unwrap();
    press_when_ready(&mut app, "id:sync");
    app.wait_for("Published main to origin.").unwrap();
}

#[test]
fn branches_are_renamed_and_deleted_from_the_panel() {
    let (_dir, repo) = seeded();
    repo.create_branch("feature").unwrap();
    write(&repo, "feature.txt", "f\n");
    repo.stage_all().unwrap();
    repo.commit("Feature", "", None).unwrap();
    git(repo.root(), &["checkout", "--quiet", "main"]);
    git(repo.root(), &["branch", "spare"]);
    // By name: the list's own order is by when each last moved.
    let names = |repo: &Repo| -> Vec<String> {
        let branches = repo.branches().unwrap();
        let mut names: Vec<String> = branches.into_iter().map(|branch| branch.name).collect();
        names.sort();
        names
    };

    let mut app = start(Some(repo.root()));
    app.wait_for("id:changes").unwrap();
    app.press("id:branch").unwrap();
    app.wait_for("id:branch-spare").unwrap();
    // The branch that is checked out is renamed, never deleted or merged
    // into itself.
    assert!(app.press("id:delete-main").is_err());
    assert!(app.press("id:merge-main").is_err());

    // Renaming: the row's field holds the name, and its cell renames.
    app.press("id:rename-spare").unwrap();
    app.wait_for("label:Rename spare").unwrap();
    app.clear("id:branch-name").unwrap();
    app.type_text("id:branch-name", "extra").unwrap();
    app.press("id:branch-create").unwrap();
    app.wait_for("Renamed spare to extra.").unwrap();
    app.wait_for("id:branch-extra").unwrap();
    assert_eq!(names(&repo), ["extra", "feature", "main"]);

    // A branch with nothing of its own goes at once.
    press_when_ready(&mut app, "id:delete-extra");
    app.wait_for("Deleted extra.").unwrap();
    app.wait_for_gone("id:branch-extra", nsh_testing::WAIT)
        .unwrap();

    // One with a commit of its own: Git keeps it, and the panel asks, in
    // Git's words, before it forces it.
    press_when_ready(&mut app, "id:delete-feature");
    app.wait_for("id:confirm-delete").unwrap();
    app.wait_for("text:/not fully merged/").unwrap();
    assert_eq!(names(&repo), ["feature", "main"]);
    app.press("id:delete-cancel").unwrap();
    app.wait_for_gone("id:confirm-delete", nsh_testing::WAIT)
        .unwrap();
    assert_eq!(names(&repo), ["feature", "main"]);
    press_when_ready(&mut app, "id:delete-feature");
    app.wait_for("id:confirm-delete").unwrap();
    press_when_ready(&mut app, "id:delete-confirm");
    app.wait_for("Deleted feature, and the commits only it had.")
        .unwrap();
    assert_eq!(names(&repo), ["main"]);
}

/// A repository where `main` and `other` both changed `README.md`, with
/// `main` checked out.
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
fn a_branch_merges_in_from_the_panel() {
    let (_dir, repo) = seeded();
    repo.create_branch("feature").unwrap();
    write(&repo, "feature.txt", "f\n");
    repo.stage_all().unwrap();
    repo.commit("Feature", "", None).unwrap();
    git(repo.root(), &["checkout", "--quiet", "main"]);

    let mut app = start(Some(repo.root()));
    app.wait_for("id:changes").unwrap();
    app.press("id:branch").unwrap();
    app.wait_for("id:merge-feature").unwrap();
    app.press("id:merge-feature").unwrap();
    app.wait_for("Merged feature into main.").unwrap();
    app.wait_for_gone("id:branches", nsh_testing::WAIT).unwrap();
    assert!(repo.absolute("feature.txt").exists());
    assert_eq!(
        repo.log(&LogFilter::default(), 0, PAGE).unwrap()[0].summary,
        "Feature"
    );
    assert!(repo.operation().unwrap().is_none());
}

#[test]
fn a_merge_in_conflict_is_said_and_concluded_by_a_commit() {
    let (_dir, repo) = diverged();
    let mut app = start(Some(repo.root()));
    app.wait_for("id:changes").unwrap();
    app.press("id:branch").unwrap();
    app.wait_for("id:merge-other").unwrap();
    app.press("id:merge-other").unwrap();

    // It stops: the strip that stays says so, the file shows in conflict,
    // and the commit waits for it.
    app.wait_for("id:operation").unwrap();
    app.wait_for(
        "Merging other: 1 file in conflict. Settle each in its file, stage it, then commit.",
    )
    .unwrap();
    app.wait_for("label:README.md, in conflict").unwrap();
    app.wait_for("Settle the conflicts to commit").unwrap();
    assert!(app.press("id:commit").is_err());
    // A merge in progress is not the time to rewrite the last commit.
    app.wait_for("merge in progress").unwrap();
    assert!(app.press("id:amend").is_err());

    // Settled and staged, the commit concludes the merge, with the message
    // Git wrote for it.
    write(&repo, "README.md", "# Ours and theirs\n");
    press_when_ready(&mut app, "label:Stage README.md");
    app.wait_for("Merging other: nothing is in conflict any more. Commit to conclude the merge.")
        .unwrap();
    app.wait_for("Commit the merge").unwrap();
    press_when_ready(&mut app, "id:commit");
    app.wait_for("Committed “Merge branch 'other'”.").unwrap();
    app.wait_for_gone("id:operation", nsh_testing::WAIT)
        .unwrap();
    let last = repo.last_commit().unwrap().unwrap();
    assert_eq!(
        (last.parents, last.summary.as_str()),
        (2, "Merge branch 'other'")
    );
    assert!(repo.operation().unwrap().is_none());
    // The merge commit is neither amended nor undone.
    app.wait_for("merge commit").unwrap();
}

#[test]
fn a_merge_in_progress_found_on_opening_is_given_up_after_asking() {
    let (_dir, repo) = diverged();
    // Begun outside the app, as a pull that stops in conflict is.
    assert!(matches!(
        repo.merge("other").unwrap(),
        crate::git::Merged::Conflicted(_)
    ));
    let mut app = start(Some(repo.root()));
    app.wait_for("id:operation").unwrap();
    app.wait_for("label:README.md, in conflict").unwrap();

    // The first press asks, the second does it.
    app.press("id:operation-abort").unwrap();
    app.wait_for("Abort?").unwrap();
    assert!(repo.operation().unwrap().is_some());
    app.press("id:operation-abort").unwrap();
    app.wait_for("Gave the merge up: everything is as it was before it.")
        .unwrap();
    app.wait_for_gone("id:operation", nsh_testing::WAIT)
        .unwrap();
    app.wait_for("No local changes.").unwrap();
    assert!(repo.operation().unwrap().is_none());
    assert_eq!(
        repo.log(&LogFilter::default(), 0, PAGE).unwrap()[0].summary,
        "Ours"
    );
}

#[test]
fn a_file_is_blamed_and_its_history_listed() {
    let (_dir, repo) = seeded();
    write(&repo, "src/main.rs", "fn main() {}\n");
    repo.stage_all().unwrap();
    repo.commit("Empty the main function", "", None).unwrap();
    write(&repo, "README.md", "# Retitled\n");
    repo.stage_all().unwrap();
    repo.commit("Retitle", "", None).unwrap();
    write(&repo, "src/main.rs", "fn main() {\n    run();\n}\n");

    // The blame of a commit's file: a press on a line's commit opens it,
    // with its diff.
    let mut app = start(Some(repo.root()));
    app.wait_for("id:changes").unwrap();
    app.press("id:tab-history").unwrap();
    app.wait_for("label:Commit Initial commit").unwrap();
    app.press("label:Commit Initial commit").unwrap();
    app.wait_for("# Demo").unwrap();
    app.press("id:view-blame").unwrap();
    app.wait_for("id:blame-lines").unwrap();
    app.wait_for("text:/^[0-9a-f]{7} Test /").unwrap();
    app.press("label:Line 1, Initial commit").unwrap();
    app.wait_for("id:commit-header").unwrap();
    app.wait_for_gone("id:blame-lines", nsh_testing::WAIT)
        .unwrap();

    // The history of a changed file: the commits that changed it, only.
    app.press("id:tab-changes").unwrap();
    app.wait_for("label:src/main.rs, modified").unwrap();
    app.right_click("label:src/main.rs, modified").unwrap();
    app.wait_for("File history").unwrap();
    app.press("File history").unwrap();
    app.wait_for("label:Commit Empty the main function")
        .unwrap();
    app.wait_for("label:Commit Initial commit").unwrap();
    app.wait_for_gone("label:Commit Retitle", nsh_testing::WAIT)
        .unwrap();
}

#[test]
fn a_commit_of_another_branch_is_cherry_picked_from_the_history() {
    let (_dir, repo) = diverged();
    let mut app = start(Some(repo.root()));
    app.wait_for("id:changes").unwrap();
    app.press("id:tab-history").unwrap();
    app.wait_for("label:Commit Ours").unwrap();
    app.type_text("id:history-search", "branch:other").unwrap();
    app.submit("id:history-search").unwrap();
    app.wait_for("label:Commit Theirs").unwrap();

    // It stops in conflict: the strip says so, and its Continue waits for
    // the conflict to be settled.
    app.right_click("label:Commit Theirs").unwrap();
    app.wait_for("Cherry-pick onto main").unwrap();
    app.press("Cherry-pick onto main").unwrap();
    app.wait_for("id:operation").unwrap();
    app.wait_for("text:/^Cherry-picking [0-9a-f]+ Theirs: 1 file in conflict/")
        .unwrap();
    assert!(app.press("id:operation-continue").is_err());

    write(&repo, "README.md", "# Ours and theirs\n");
    press_when_ready(&mut app, "label:Stage README.md");
    press_when_ready(&mut app, "id:operation-continue");
    app.wait_for("Finished the cherry-pick.").unwrap();
    app.wait_for_gone("id:operation", nsh_testing::WAIT)
        .unwrap();
    assert!(repo.operation().unwrap().is_none());
    let top = repo.log(&LogFilter::default(), 0, 1).unwrap();
    assert_eq!(top[0].summary, "Theirs");
}

#[test]
fn a_commit_is_tagged_from_the_history() {
    let (_dir, repo) = seeded();
    let mut app = start(Some(repo.root()));
    app.wait_for("id:changes").unwrap();
    app.press("id:tab-history").unwrap();
    app.wait_for("label:Commit Initial commit").unwrap();
    app.right_click("label:Commit Initial commit").unwrap();
    app.wait_for("Tag…").unwrap();
    app.press("Tag…").unwrap();
    app.wait_for("id:tag-entry").unwrap();
    app.type_text("id:tag-name", "v1").unwrap();
    press_when_ready(&mut app, "id:tag-create");
    app.wait_for("text:/^Tagged [0-9a-f]{7} as v1\\.$/")
        .unwrap();
    app.wait_for_gone("id:tag-entry", nsh_testing::WAIT)
        .unwrap();
    // The line of the commit names its tag beside its branch.
    app.wait_for("main, v1").unwrap();
}

#[test]
fn a_tag_on_a_commit_far_down_the_history_shows_on_its_line() {
    let (_dir, repo) = seeded();
    many_commits(&repo, 400);
    let mut app = start(Some(repo.root()));
    app.wait_for("id:changes").unwrap();
    app.press("id:tab-history").unwrap();
    app.wait_for("label:Commit Commit 400").unwrap();

    // Past the first 300 commits read: the wheel turns until the next
    // page has come and the rows go on.
    wheel_rows(&mut app, "id:history-list", 290.0, 41.0);
    for _ in 0..100 {
        wheel_rows(&mut app, "id:history-list", 10.0, 41.0);
        if app.shows("Commit 60") {
            break;
        }
        app.wait(std::time::Duration::from_millis(50)).unwrap();
    }
    app.wait_for("label:Commit Commit 60").unwrap();

    app.right_click("label:Commit Commit 60").unwrap();
    app.wait_for("Tag…").unwrap();
    app.press("Tag…").unwrap();
    app.wait_for("id:tag-entry").unwrap();
    app.type_text("id:tag-name", "deep-tag").unwrap();
    press_when_ready(&mut app, "id:tag-create");
    app.wait_for("text:/^Tagged [0-9a-f]{7} as deep-tag\\.$/")
        .unwrap();
    // The commit's line names it, though the first page is as it was.
    app.wait_for("text:/^deep-tag$/").unwrap();
    assert!(app.shows("Commit 60"));
}

#[test]
fn a_new_file_has_no_blame_and_says_so() {
    let (_dir, repo) = seeded();
    write(&repo, "notes.txt", "n\n");
    let mut app = start(Some(repo.root()));
    app.wait_for("label:notes.txt, new").unwrap();
    app.press("label:notes.txt, new").unwrap();
    app.press("id:view-blame").unwrap();
    app.wait_for("This file is new: none of its lines is committed yet.")
        .unwrap();
    assert!(!app.shows("Reading the blame…"));
}

#[test]
fn a_rebase_found_stopped_is_skipped_after_asking() {
    let (_dir, repo) = diverged();
    git(repo.root(), &["checkout", "--quiet", "other"]);
    let rebased = std::process::Command::new("git")
        .current_dir(repo.root())
        .args(["-c", "rerere.enabled=false", "rebase", "main"])
        .env("GIT_EDITOR", "true")
        .output()
        .unwrap();
    assert!(!rebased.status.success(), "the rebase did not stop");

    let mut app = start(Some(repo.root()));
    app.wait_for("id:operation").unwrap();
    app.wait_for("text:/^Rebasing other, commit 1 of 1: 1 file in conflict/")
        .unwrap();
    // The rebase makes its commits itself.
    app.wait_for("Rebase in progress").unwrap();

    // The first press asks, the second does it.
    app.press("id:operation-skip").unwrap();
    app.wait_for("Skip?").unwrap();
    assert!(repo.operation().unwrap().is_some());
    app.press("id:operation-skip").unwrap();
    app.wait_for("Skipped the commit: the rebase is finished.")
        .unwrap();
    app.wait_for_gone("id:operation", nsh_testing::WAIT)
        .unwrap();
    assert!(repo.operation().unwrap().is_none());
}

#[test]
fn changes_are_stashed_shown_applied_popped_and_dropped() {
    let (_dir, repo) = seeded();
    write(&repo, "src/main.rs", "fn main() {}\n");
    write(&repo, "notes.txt", "todo\n");
    let mut app = start(Some(repo.root()));
    app.wait_for("2 changed files").unwrap();
    app.press("id:tab-stashes").unwrap();
    app.wait_for("No stashes.").unwrap();

    // Everything goes aside, the untracked file too.
    app.type_text("id:stash-name", "Half an idea").unwrap();
    app.press("id:stash-all").unwrap();
    app.wait_for("Stashed the changes.").unwrap();
    app.wait_for("label:Stash Half an idea").unwrap();
    assert!(repo.status().unwrap().files.is_empty());
    assert!(!repo.absolute("notes.txt").exists());
    // It shows as a commit does: its files, and the first one's diff.
    app.wait_for("STASH").unwrap();
    app.wait_for("text:/^todo$/").unwrap();
    app.press("label:src/main.rs").unwrap();
    app.wait_for("text:/^fn main\\(\\) \\{\\}$/").unwrap();

    // Applied: the changes are back and the stash stays.
    press_when_ready(&mut app, "id:stash-apply");
    app.wait_for("Applied “Half an idea”: the stash is kept.")
        .unwrap();
    app.wait_for("2 changed files").unwrap();
    assert_eq!(repo.stashes().unwrap().len(), 1);

    // Dropping asks again in place.
    app.press("id:tab-stashes").unwrap();
    press_when_ready(&mut app, "id:stash-drop");
    app.wait_for("id:confirm-drop").unwrap();
    app.press("id:drop-cancel").unwrap();
    app.wait_for("id:stash-actions").unwrap();
    assert_eq!(repo.stashes().unwrap().len(), 1);
    app.press("id:stash-drop").unwrap();
    press_when_ready(&mut app, "id:drop-confirm");
    app.wait_for("Dropped “Half an idea”.").unwrap();
    app.wait_for("No stashes.").unwrap();
    assert!(repo.stashes().unwrap().is_empty());

    // Stashed again and popped: back, and gone from the list.
    press_when_ready(&mut app, "id:stash-all");
    app.wait_for("Stashed the changes.").unwrap();
    app.wait_for("id:stash-actions").unwrap();
    press_when_ready(&mut app, "id:stash-pop");
    app.wait_for("text:/^Popped “WIP on main/").unwrap();
    app.wait_for("2 changed files").unwrap();
    assert!(repo.stashes().unwrap().is_empty());
    assert!(repo.absolute("notes.txt").exists());
}

/// The app with `open` open, and `recent` remembered.
fn start_with(open: &Path, recent: &[&Path]) -> Headless {
    let recent: Vec<String> = recent
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    let settings = serde_json::json!({ "open": open.display().to_string(), "recent": recent });
    let saved = Some((SETTINGS_KEY.to_owned(), settings.to_string()));
    Headless::start(desktop(MemoryStorage::new(saved))).unwrap()
}

/// Takes `dir` away from under the app. On Windows a folder that a `git`
/// the app still runs in (or a file it holds open) cannot be removed until
/// that `git` ends, so it tries again until then.
fn remove_while_git_lets_go(dir: &Path) {
    let deadline = std::time::Instant::now() + nsh_testing::WAIT;
    loop {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) if std::time::Instant::now() >= deadline => {
                panic!("{} could not be removed: {error}", dir.display())
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }
}

#[test]
fn a_repository_is_removed_from_the_app_and_its_folder_stays() {
    let (_a_dir, a) = seeded();
    let (_b_dir, b) = seeded();
    let mut app = start_with(a.root(), &[a.root(), b.root()]);
    app.wait_for("id:changes").unwrap();

    // The secondary button on a repository of the bar's menu opens its own.
    // Moving one to the Trash asks first; cancelling keeps it.
    let row = b.name();
    app.press("id:repository").unwrap();
    app.wait_for(&row).unwrap();
    app.right_click(&row).unwrap();
    app.wait_for("Remove and move to Trash…").unwrap();
    app.press("Remove and move to Trash…").unwrap();
    app.wait_for("id:confirm-trash").unwrap();
    app.press("id:trash-cancel").unwrap();
    app.wait_for_gone("id:confirm-trash", nsh_testing::WAIT)
        .unwrap();
    assert!(b.root().exists());

    // Removed from the app, the folder stays where it is.
    app.press("id:repository").unwrap();
    app.wait_for(&row).unwrap();
    app.right_click(&row).unwrap();
    app.wait_for("Remove from 618git").unwrap();
    app.press("Remove from 618git").unwrap();
    app.wait_for_gone("Remove from 618git", nsh_testing::WAIT)
        .unwrap();
    if !app.shows("Clone repository…") {
        app.press("id:repository").unwrap();
        app.wait_for("Clone repository…").unwrap();
    }
    assert!(!app.shows(&row));
    assert!(b.root().exists());
    app.wait_for("id:changes").unwrap();
}

#[test]
fn a_repository_gone_from_under_the_app_is_located_or_removed() {
    let (_dir, repo) = seeded();
    let (_other_dir, other) = seeded();
    let mut app = start_with(repo.root(), &[repo.root(), other.root()]);
    app.wait_for("id:changes").unwrap();

    remove_while_git_lets_go(repo.root());
    app.press_key("f5").unwrap();
    app.wait_for("id:locate-repository").unwrap();
    app.wait_for("text:/is no longer at/").unwrap();
    app.wait_for(&format!("id:recent-{}", repo.name())).unwrap();

    app.press("id:remove-missing").unwrap();
    app.wait_for_gone("id:locate-repository", nsh_testing::WAIT)
        .unwrap();
    assert!(app.press(&format!("id:recent-{}", repo.name())).is_err());
    app.wait_for(&format!("id:recent-{}", other.name()))
        .unwrap();
}
