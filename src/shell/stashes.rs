//! The Stashes tab: the changes put aside, the newest first, a line each.
//! The opened one shows in the content as a commit does, and the row under
//! the list brings it back or throws it away. The list ends in the row that
//! makes one of all the changes there are.

use nsh_core::prelude::*;

use crate::{
    format,
    git::Stash,
    store::Store,
    theme,
    ui::{self, Tone, Voice},
};

/// A stash's line: its title over how Git names it, and its line.
const LINE: Points = px(41.0);
const LINE_PADDING: Points = px(10.0);
/// The room between the two lines of text, and between a line's text and
/// the note at its far edge.
const TEXT_GAP: Points = px(2.0);
const NOTE_GAP: Points = px(8.0);
const TITLE_TEXT_SIZE: Points = px(12.0);
const NOTE_TEXT_SIZE: Points = px(10.0);
/// The trailing `Stash` cell.
const ACTION_WIDTH: Points = px(60.0);

pub(super) fn body(store: Store) -> View {
    let lines = each(
        move || (*store.stashes.get()).clone(),
        |stash: &Stash| stash.id.clone(),
        move |stash, _| line(store, stash.get_untracked()),
    );
    let nothing = dynamic(move || {
        store
            .stashes
            .with(|stashes| stashes.is_empty())
            .then(|| ui::strip("No stashes.", Voice::Plain))
    });
    view()
        .test_id("stashes")
        .flex_1()
        .min_h(px(0.0))
        .flex_col()
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.0))
                .child(view().w_full().flex_col().child(lines).child(nothing)),
        )
        .child(actions(store))
        .child(entry(store))
}

/// A stash's line, with its bottom edge: the opened one on the surface with
/// its title in the accent. A press opens it; the secondary button opens
/// its menu.
fn line(store: Store, stash: Stash) -> impl IntoElement {
    let id = stash.id.clone();
    let opened = {
        let id = id.clone();
        move || {
            store
                .stash
                .with(|open| open.as_deref() == Some(id.as_str()))
        }
    };
    let title = stash.title().to_owned();
    let whole = stash.message.clone();
    let act = move |about: fn(Store, &str)| {
        let id = id.clone();
        move || about(store, &id)
    };
    let first = view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(NOTE_GAP)
        .child(
            text(title.clone())
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(TITLE_TEXT_SIZE)
                .font_weight(FontWeight::MEDIUM)
                .text_color({
                    let opened = opened.clone();
                    move || {
                        if opened() {
                            theme::ACCENT.get()
                        } else {
                            theme::TEXT.get()
                        }
                    }
                }),
        )
        .child(
            text(format::ago(format::now(), stash.time))
                .flex_none()
                .tabular_nums()
                .text_size(NOTE_TEXT_SIZE)
                .text_color(theme::TEXT_FAINT),
        );
    let face = view()
        .h(LINE)
        .w_full()
        .flex_none()
        .flex_col()
        .justify_center()
        .gap(TEXT_GAP)
        .px(LINE_PADDING)
        .border_b_1()
        .border_color(theme::BORDER)
        .role(AccessibilityRole::Button)
        .label(format!("Stash {title}"))
        .accessibility_state({
            let opened = opened.clone();
            move || AccessibilityState {
                selected: opened(),
                ..Default::default()
            }
        })
        .transition_colors()
        .style_when(opened, |style| style.bg(theme::SURFACE))
        .hover(|style| style.bg(theme::SURFACE))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .tooltip(ui::hint(move || whole.clone()))
        .on_press(act(|store, id| store.open_stash(id)))
        .child(first)
        .child(
            text(stash.name.clone())
                .truncate()
                .text_size(NOTE_TEXT_SIZE)
                .text_color(theme::TEXT_MUTED),
        );

    ui::subject_menu(face)
        .child(ui::menu_row("Open", act(|store, id| store.open_stash(id))))
        .child(ui::group_start(ui::menu_row(
            "Apply",
            act(|store, id| store.restore_stash(id, false)),
        )))
        .child(ui::menu_row(
            "Pop",
            act(|store, id| store.restore_stash(id, true)),
        ))
        .child(
            ui::group_start(ui::menu_row("Drop…", act(|store, id| store.ask_drop(id))))
                .text_color(theme::DANGER),
        )
}

/// What is done with the opened stash, a row of equal cells: `Apply` brings
/// its changes back and keeps it, `Pop` brings them back and drops it,
/// `Drop` throws it away. Dropping cannot be undone, so it asks again in
/// place: the row becomes the question. Absent while no stash is open.
fn actions(store: Store) -> impl IntoElement {
    let row = || {
        view()
            .h(ui::ROW_HEIGHT + ui::EDGE)
            .w_full()
            .flex_none()
            .flex_row()
            .border_t_1()
            .border_color(theme::BORDER)
    };
    let cell = |says: &'static str, tone: Tone| ui::button(says, tone).flex_1().justify_center();
    let open = move || store.stash.get_untracked().unwrap_or_default();
    dynamic(move || {
        let opened = store.stash.get()?;
        let stashes = store.stashes.get();
        let stash = stashes.iter().find(|stash| stash.id == opened)?;
        let title = stash.title().to_owned();
        if store.dropping.get().as_deref() == Some(opened.as_str()) {
            let asked = title.clone();
            return Some(
                row()
                    .test_id("confirm-drop")
                    .child(
                        cell("Cancel", Tone::Normal)
                            .test_id("drop-cancel")
                            .on_press(move || store.answer_drop(false)),
                    )
                    .child(
                        ui::button(format!("Drop {title}"), Tone::Danger)
                            .flex_1()
                            .min_w(px(0.0))
                            .justify_center()
                            .border_l_1()
                            .border_color(theme::DANGER)
                            .label(format!("Drop the stash {asked}"))
                            .test_id("drop-confirm")
                            .disabled(move || store.waiting())
                            .tooltip(ui::hint(move || {
                                format!("Drop the stash “{asked}”. This cannot be undone.")
                            }))
                            .on_press(move || store.answer_drop(true)),
                    ),
            );
        }
        let waits = move || store.waiting();
        let edge = |cell: View| cell.border_l_1().border_color(theme::BORDER);
        Some(
            row()
                .test_id("stash-actions")
                .child(
                    cell("Apply", Tone::Normal)
                        .label("Apply the stash and keep it")
                        .test_id("stash-apply")
                        .disabled(waits)
                        .tooltip(ui::hint(|| {
                            "Brings its changes back; the stash stays".to_owned()
                        }))
                        .on_press(move || store.restore_stash(&open(), false)),
                )
                .child(
                    edge(cell("Pop", Tone::Normal))
                        .label("Apply the stash and drop it")
                        .test_id("stash-pop")
                        .disabled(waits)
                        .tooltip(ui::hint(|| {
                            "Brings its changes back, then drops the stash".to_owned()
                        }))
                        .on_press(move || store.restore_stash(&open(), true)),
                )
                .child(
                    edge(cell("Drop", Tone::Quiet))
                        .label("Drop the stash")
                        .test_id("stash-drop")
                        .disabled(waits)
                        .on_press(move || store.ask_drop(&open())),
                ),
        )
    })
}

/// The list's entry row: a name for the stash, which Git gives one where
/// there is none, and the cell that puts every change aside, the files Git
/// does not track yet too.
fn entry(store: Store) -> View {
    let name = signal(String::new());
    let nothing = move || store.waiting() || store.status.with(|status| status.files.is_empty());
    let stash = move || {
        if untracked(nothing) {
            return;
        }
        store.stash_all(&name.get_untracked(), move || name.set(String::new()));
    };
    view()
        .h(ui::ROW_HEIGHT + ui::EDGE)
        .w_full()
        .flex_none()
        .flex_row()
        .border_t_1()
        .border_color(theme::BORDER)
        .child(
            ui::text_field(name)
                .flex_1()
                .placeholder("Name for a stash of all changes")
                .label("Stash name")
                .test_id("stash-name")
                .on_submit(move |_: &str| stash()),
        )
        .child(
            ui::button("Stash", Tone::Accent)
                .w(ACTION_WIDTH)
                .flex_none()
                .justify_center()
                .border_l_1()
                .border_color(theme::BORDER)
                .label("Stash all changes")
                .test_id("stash-all")
                .disabled(nothing)
                .tooltip(ui::hint(|| {
                    "Puts every change aside, untracked files too".to_owned()
                }))
                .on_press(stash),
        )
}
