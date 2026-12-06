//! What shows while no repository is open: the one floating piece that
//! opens one, by its path, from a folder dialog, or again from the ones
//! opened before.

use std::path::PathBuf;

use nsh_core::prelude::*;

use crate::{
    git::name_of,
    store::Store,
    theme,
    ui::{self, Tone},
};

/// The piece: at most this wide, with this much around it.
const FORM_MAX_WIDTH: Points = px(360.0);
const FORM_MARGIN: Points = px(16.0);
/// The trailing `Open` cell, and a line's `×`.
const ACTION_WIDTH: Points = px(60.0);
/// A remembered repository's inset, the room between its name and where it
/// is, and the size that is written in.
const LINE_PADDING: Points = px(10.0);
const NAME_GAP: Points = px(8.0);
const PLACE_TEXT_SIZE: Points = px(10.0);

/// The entry form, in the middle of the window's body.
pub(super) fn form(store: Store) -> View {
    let typed = signal(String::new());
    let open_typed = move || {
        let path = typed.get_untracked();
        let path = path.trim();
        if !path.is_empty() {
            store.open(PathBuf::from(path));
        }
    };

    let by_path = view()
        .h(ui::ROW_HEIGHT)
        .w_full()
        .flex_row()
        .child(
            ui::text_field(typed)
                .flex_1()
                .placeholder("Path of a repository")
                .label("Repository path")
                .test_id("open-path")
                .on_submit(move |_: &str| open_typed()),
        )
        .child(
            ui::button("Open", Tone::Normal)
                .w(ACTION_WIDTH)
                .flex_none()
                .justify_center()
                .border_l_1()
                .border_color(theme::BORDER)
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
    let said = dynamic(move || {
        store.opening.get().map(|said| {
            ui::strip(said.text, said.voice)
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
                .child(by_path)
                .child(by_dialog)
                .child(recent)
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

/// A repository opened before: its name and where it is, which open it
/// again, and the `×` that forgets it. The secondary button opens its
/// menu.
fn remembered(store: Store, path: String) -> impl IntoElement {
    let name = name_of(&path.replace('\\', "/")).to_owned();
    let (opened, forgotten, whole) = (path.clone(), path.clone(), path.clone());
    let open = move || store.open(PathBuf::from(opened.clone()));
    let forget = move || store.forget_recent(&forgotten);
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
                .label("Forget this repository")
                .on_press(forget.clone()),
        );

    ui::subject_menu(face)
        .child(ui::menu_row("Open", open))
        .child(ui::group_start(ui::menu_row(
            "Show in file manager",
            move || drop(reveal_path(PathBuf::from(shown.clone()))),
        )))
        .child(ui::menu_row("Forget", forget))
}
