//! What shows while no repository is open: the one floating piece that
//! gets one. Its first row chooses what for: opening one that is on this
//! machine (by its path, from a folder dialog, or again from the ones
//! opened before), or cloning one from its URL into a folder. A folder
//! that turns out to be no repository can be made one where the form says
//! so.

use std::path::{Path, PathBuf};

use nsh_core::{file_dialog::OpenDialog, prelude::*};

use crate::{
    git::{self, name_of},
    store::{Entry, Store},
    theme,
    ui::{self, Tone},
};

/// The piece: at most this wide, with this much around it.
const FORM_MAX_WIDTH: Points = px(360.0);
const FORM_MARGIN: Points = px(16.0);
/// A trailing cell (`Open`, `Browse`, `Create`), and a line's `×`.
const ACTION_WIDTH: Points = px(60.0);
/// A remembered repository's inset, the room between its name and where it
/// is, and the size that is written in.
const LINE_PADDING: Points = px(10.0);
const NAME_GAP: Points = px(8.0);
const PLACE_TEXT_SIZE: Points = px(10.0);

/// The entry form, in the middle of the window's body.
pub(super) fn form(store: Store) -> View {
    let is = move |entry: Entry| move || store.entry.get() == entry;
    let choice = |entry: Entry, says: &'static str, id: &'static str| {
        ui::segment(says, is(entry))
            .flex_1()
            .hover(|style| style.bg(theme::SURFACE))
            .test_id(id)
            // A clone that is running is the form's business until it ends.
            .disabled(move || store.cloning.with(|cloning| cloning.is_some()))
            .on_press(move || {
                store.entry.set(entry);
                store.opening.set(None);
                store.creatable.set(None);
                store.missing.set(None);
            })
    };
    let choose = view()
        .h(ui::ROW_HEIGHT)
        .w_full()
        .flex_none()
        .flex_row()
        .child(choice(Entry::Open, "Open", "entry-open"))
        .child(
            choice(Entry::Clone, "Clone", "entry-clone")
                .border_l_1()
                .border_color(theme::BORDER),
        );

    // What the last try has to say: why it failed, with the cell that makes
    // a repository of a folder that is none.
    let said = dynamic(move || {
        store.opening.get().map(|said| {
            let create = store.creatable.with(|folder| folder.is_some()).then(|| {
                ui::strip_action("Create", Tone::Accent)
                    .w(ACTION_WIDTH)
                    .flex_none()
                    .justify_center()
                    .border_l_1()
                    .border_color(theme::BORDER)
                    .label("Make this folder a repository")
                    .test_id("create-repository")
                    .tooltip(ui::hint(|| {
                        "Makes a new, empty repository in this folder".to_owned()
                    }))
                    .on_press(move || store.create_repository())
            });
            let strip = view()
                .w_full()
                .flex_none()
                .flex_row()
                .border_t_1()
                .border_color(theme::BORDER)
                .child(ui::strip(said.text, said.voice).flex_1().min_w(px(0.0)))
                .children(create);
            // A remembered repository whose folder is gone: where it is
            // now, or out of the app.
            let missing = store.missing.get().map(|path| {
                row()
                    .child(
                        ui::button("Locate…", Tone::Accent)
                            .flex_1()
                            .justify_center()
                            .label("Choose where the repository is now")
                            .test_id("locate-repository")
                            .on_press(move || store.locate_missing()),
                    )
                    .child(
                        ui::button("Remove from 618git", Tone::Normal)
                            .flex_1()
                            .justify_center()
                            .border_l_1()
                            .border_color(theme::BORDER)
                            .test_id("remove-missing")
                            .on_press(move || store.remove_repository(&path)),
                    )
            });
            view()
                .w_full()
                .flex_none()
                .flex_col()
                .child(strip)
                .children(missing)
        })
    });
    let cloning = computed(move || store.cloning.with(|cloning| cloning.is_some()));
    let progress = dynamic(move || {
        cloning.get().then(|| {
            // What Git says, a line for what it is doing and how far it is,
            // and one for what it has received and how fast.
            let report = computed(move || {
                store.cloning.with(|cloning| {
                    cloning
                        .as_ref()
                        .map(|progress| progress.report())
                        .unwrap_or_default()
                })
            });
            let part = move |of: fn(&git::Report) -> &String| {
                move || report.with(|report| of(report).clone())
            };
            let doing = ui::progress_line(
                part(|report| &report.phase),
                part(|report| &report.count),
                part(|report| &report.percent),
            );
            let transfer = move || {
                report.with(|report| {
                    [report.moved.as_str(), report.rate.as_str()]
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join("  ·  ")
                })
            };
            let received = ui::progress_line("Received", transfer, String::new)
                .style_when(move || transfer().is_empty(), |style| style.hidden());
            let fraction = move || {
                store
                    .cloning
                    .with(|cloning| cloning.as_ref().and_then(|progress| progress.fraction))
            };
            ui::progress([doing, received], fraction)
                .test_id("clone-progress")
                .border_t_1()
                .border_color(theme::BORDER)
        })
    });

    view()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .p(FORM_MARGIN)
        .child(
            view()
                .test_id("welcome")
                .w_full()
                .max_w(FORM_MAX_WIDTH)
                .flex_col()
                .bg(theme::PANEL)
                .border_1()
                .border_color(theme::BORDER)
                .child(choose)
                .child(open_rows(store).style_when(is(Entry::Clone), |style| style.hidden()))
                .child(clone_rows(store).style_when(is(Entry::Open), |style| style.hidden()))
                .child(progress)
                .child(said),
        )
}

/// A row of the form after its first: with its top line.
fn row() -> View {
    view()
        .h(ui::ROW_HEIGHT + ui::EDGE)
        .w_full()
        .flex_none()
        .flex_row()
        .border_t_1()
        .border_color(theme::BORDER)
}

/// A trailing cell of a row, 60 wide with its left edge.
fn action(says: &'static str, tone: Tone) -> View {
    ui::button(says, tone)
        .w(ACTION_WIDTH)
        .flex_none()
        .justify_center()
        .border_l_1()
        .border_color(theme::BORDER)
}

/// Opening: a path and its `Open`, the folder dialog, and the repositories
/// opened before.
fn open_rows(store: Store) -> View {
    let typed = signal(String::new());
    let open_typed = move || {
        let path = typed.get_untracked();
        let path = path.trim();
        if !path.is_empty() {
            store.open(PathBuf::from(path));
        }
    };
    let by_path = row()
        .child(
            ui::text_field(typed)
                .flex_1()
                .placeholder("Path of a repository")
                .label("Repository path")
                .test_id("open-path")
                .on_submit(move |_: &str| open_typed()),
        )
        .child(
            action("Open", Tone::Normal)
                .label("Open the repository at the path")
                .test_id("open-typed")
                .on_press(open_typed),
        );
    let by_dialog = row().child(
        ui::button("Choose a folder…", Tone::Accent)
            .flex_1()
            .justify_center()
            .test_id("choose-folder")
            .on_press(move || store.choose_folder()),
    );
    let recent = each(
        move || store.recent.get(),
        |path: &String| path.clone(),
        move |path, _| remembered(store, path.get_untracked()),
    );
    view()
        .w_full()
        .flex_none()
        .flex_col()
        .child(by_path)
        .child(by_dialog)
        .child(recent)
}

/// Cloning: the URL, the folder the clone goes into (in a folder of its
/// own, named as Git names it) with the dialog that picks one, and the row
/// that starts it, which stops it while it runs.
fn clone_rows(store: Store) -> View {
    let url = signal(String::new());
    // Beside the repository opened last, to begin with: where the user
    // keeps them.
    let beside = store.recent.with_untracked(|recent| {
        let last = recent.first()?;
        Some(Path::new(last).parent()?.display().to_string())
    });
    let folder = signal(beside.unwrap_or_default());
    let cloning = move || store.cloning.with(|cloning| cloning.is_some());
    let start = move || {
        if untracked(cloning) {
            store.stop_clone();
        } else {
            store.clone_repository(&url.get_untracked(), &folder.get_untracked());
        }
    };
    let browse = move || {
        let dialog = OpenDialog::folders()
            .title("Clone into")
            .button_label("Choose");
        spawn(async move {
            if let Ok(picked) = pick_paths(dialog).await
                && let Some(path) = picked.into_iter().flatten().next()
            {
                folder.set(path.display().to_string());
            }
        });
    };
    let missing =
        move || url.with(|url| url.trim().is_empty()) || folder.with(|f| f.trim().is_empty());
    view()
        .w_full()
        .flex_none()
        .flex_col()
        .child(
            row().child(
                ui::text_field(url)
                    .flex_1()
                    .placeholder("URL of a repository")
                    .label("Repository URL")
                    .test_id("clone-url")
                    .disabled(cloning)
                    .on_submit(move |_: &str| start()),
            ),
        )
        .child(
            row()
                .child(
                    ui::text_field(folder)
                        .flex_1()
                        .placeholder("Folder to clone into")
                        .label("Folder to clone into")
                        .test_id("clone-folder")
                        .disabled(cloning)
                        .on_submit(move |_: &str| start()),
                )
                .child(
                    action("Browse", Tone::Normal)
                        .label("Choose the folder to clone into")
                        .test_id("clone-browse")
                        .disabled(cloning)
                        .on_press(browse),
                ),
        )
        .child(
            row().child(
                ui::button(
                    move || if cloning() { "Stop" } else { "Clone" }.to_owned(),
                    Tone::Accent,
                )
                .flex_1()
                .justify_center()
                .label(move || {
                    if cloning() {
                        "Stop the clone"
                    } else {
                        "Clone the repository"
                    }
                    .to_owned()
                })
                .test_id("clone")
                .disabled(move || !cloning() && missing())
                .on_press(start),
            ),
        )
}

/// A repository opened before: its name and where it is, which open it
/// again, and the `×` that removes it from the app. The secondary button
/// opens its menu, which can also move its folder to the Trash.
fn remembered(store: Store, path: String) -> impl IntoElement {
    let name = name_of(&path.replace('\\', "/")).to_owned();
    let (opened, forgotten, trashed, whole) =
        (path.clone(), path.clone(), path.clone(), path.clone());
    let open = move || store.open(PathBuf::from(opened.clone()));
    let forget = move || store.remove_repository(&forgotten);
    let shown = path.clone();
    let face = row()
        .child(
            view()
                .h_full()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(NAME_GAP)
                .px(LINE_PADDING)
                .role(AccessibilityRole::Button)
                .label(format!("Open {name}"))
                .test_id(&format!("recent-{name}"))
                .hover(|style| style.bg(theme::SURFACE))
                .active(|style| style.bg(theme::BORDER))
                .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
                .tooltip(ui::hint(move || whole.clone()))
                .on_press(open.clone())
                .child(text(name).flex_none().number_of_lines(1))
                .child(
                    text(path)
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(PLACE_TEXT_SIZE)
                        .text_color(theme::TEXT_MUTED),
                ),
        )
        .child(
            ui::button("×", Tone::Quiet)
                .w(ui::ROW_HEIGHT)
                .flex_none()
                .justify_center()
                .border_l_1()
                .border_color(theme::BORDER)
                .label("Remove from 618git")
                .on_press(forget.clone()),
        );

    ui::subject_menu(face)
        .child(ui::menu_row("Open", open))
        .child(ui::group_start(ui::menu_row(
            "Show in file manager",
            move || drop(reveal_path(PathBuf::from(shown.clone()))),
        )))
        .child(ui::group_start(ui::menu_row("Remove from 618git", forget)))
        .child(
            ui::menu_row("Remove and move to Trash…", move || {
                store.ask_trash(&trashed)
            })
            .text_color(theme::DANGER),
        )
}
