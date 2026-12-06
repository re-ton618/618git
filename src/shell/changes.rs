//! The Changes tab: the files that differ from the last commit, each with
//! the mark that stages it, over the form that commits what is staged.

use nsh_core::prelude::*;

use super::parts;
use crate::{
    format,
    git::{ChangeKind, FileStatus, Staged},
    store::Store,
    theme,
    ui::{self, Mark, Tone, Voice},
};

/// A changed file's line, and the title over the list: 28 and their line.
const LINE: Points = px(29.0);
/// The title's inset.
const TITLE_PADDING: Points = px(10.0);

pub(super) fn body(store: Store) -> View {
    let count = computed(move || store.status.with(|status| status.files.len()));
    let list = virtual_list(move || count.get(), move |at| line(store, at))
        .estimated_item_size(LINE)
        .keys(move || {
            store.status.with(|status| {
                status
                    .files
                    .iter()
                    .map(|file| file.path.clone())
                    .collect::<Vec<_>>()
            })
        })
        .empty(ui::strip("No local changes.", Voice::Plain))
        .flex_1()
        .min_h(px(0.0));

    view()
        .test_id("changes")
        .flex_1()
        .min_h(px(0.0))
        .flex_col()
        .child(title(store))
        .child(list)
        .child(confirm_discard(store))
        .child(commit_form(store))
}

/// The bar over the list: how many files changed, and the cell that stages
/// them all, or unstages them when all are staged.
fn title(store: Store) -> View {
    let none = move || store.status.with(|status| status.files.is_empty());
    view()
        .h(LINE)
        .w_full()
        .flex_none()
        .flex_row()
        .bg(theme::SURFACE)
        .border_b_1()
        .border_color(theme::BORDER)
        .child(
            view()
                .h_full()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .px(TITLE_PADDING)
                .text_color(theme::TEXT_MUTED)
                .child(
                    text(move || {
                        let status = store.status.get();
                        let changed = format::counted(status.files.len(), "changed file");
                        match status.staged_count() {
                            0 => changed,
                            staged => format!("{changed}, {staged} staged"),
                        }
                    })
                    .number_of_lines(1),
                ),
        )
        .child(
            mark_cell(move || store.all_staged())
                .label("Stage all changes")
                .test_id("stage-all")
                .disabled(none)
                .hover(|style| style.bg(theme::PANEL))
                .disabled_style(|style| style.opacity(0.5))
                .tooltip(ui::hint(move || {
                    if store.all_staged() == Mark::Checked {
                        "Unstage all".to_owned()
                    } else {
                        "Stage all".to_owned()
                    }
                }))
                .on_press(move || store.toggle_all_staged()),
        )
}

/// A square trailing cell holding a check mark, with its left edge: the
/// whole cell takes the press. The caller gives it its label and what a
/// press does.
fn mark_cell(mark: impl Fn() -> Mark + Copy + 'static) -> View {
    view()
        .h_full()
        .w(ui::LINE_HEIGHT)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .border_l_1()
        .border_color(theme::BORDER)
        .role(AccessibilityRole::Checkbox)
        .accessibility_state(move || AccessibilityState {
            checked: Some(mark().checked()),
            ..Default::default()
        })
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .child(ui::check_mark(mark))
}

/// A cell of the list: it shows whichever changed file it is given. A line
/// with its bottom edge: the file's name and folder, the tag of how it
/// changed, and the mark that stages it. A press shows its diff; the
/// secondary button opens its menu.
fn line(store: Store, at: Position) -> impl IntoElement {
    let file = computed(move || {
        store
            .status
            .with(|status| status.files.get(at.index()).cloned())
    });
    let path = move || {
        file.with(|file| {
            file.as_ref()
                .map(|file| file.path.clone())
                .unwrap_or_default()
        })
    };
    let kind = move || file.with(|file| file.as_ref().map(|file| file.kind));
    let selected = move || {
        let path = path();
        !path.is_empty()
            && store
                .selected
                .with(|selected| selected.as_deref() == Some(&path))
    };
    let mark = move || match file.with(|file| file.as_ref().map(|file| file.staged)) {
        Some(Staged::All) => Mark::Checked,
        Some(Staged::Partial) => Mark::Partly,
        Some(Staged::None) | None => Mark::Unchecked,
    };
    // The file the cell shows when it is asked about, not when it was made.
    let ask = move |about: &dyn Fn(&FileStatus)| {
        if let Some(file) = file.get_untracked() {
            about(&file);
        }
    };

    let face = view()
        .h(LINE)
        .w_full()
        .flex_row()
        .border_b_1()
        .border_color(theme::BORDER)
        .role(AccessibilityRole::Button)
        .label(move || {
            let said = kind().map_or("", ChangeKind::word);
            format!("{}, {said}", path())
        })
        .accessibility_state(move || AccessibilityState {
            selected: selected(),
            ..Default::default()
        })
        .transition_colors()
        .style_when(selected, |style| style.bg(theme::SURFACE))
        .hover(|style| style.bg(theme::SURFACE))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .on_press(move || ask(&|file| store.select(&file.path)))
        .child(parts::path_cell(path, selected))
        .child(parts::kind_cell(kind))
        .child(
            mark_cell(mark)
                .label(move || format!("Stage {}", path()))
                .on_press(move || ask(&|file| store.toggle_staged(&file.path))),
        );

    ui::subject_menu(face)
        .child(ui::menu_row("Open", move || {
            ask(&|file| store.select(&file.path))
        }))
        .child(ui::group_start(ui::menu_row(
            move || {
                if mark() == Mark::Checked {
                    "Unstage".to_owned()
                } else {
                    "Stage".to_owned()
                }
            },
            move || ask(&|file| store.toggle_staged(&file.path)),
        )))
        .child(ui::menu_row("Copy path", move || {
            ask(&|file| drop(set_clipboard(file.path.clone())))
        }))
        .child(ui::menu_row("Show in file manager", move || {
            ask(&|file| {
                if let Some(repo) = store.repo.get_untracked() {
                    drop(reveal_path(repo.absolute(&file.path)));
                }
            })
        }))
        .child(ui::menu_row("Open file", move || {
            ask(&|file| {
                if let Some(repo) = store.repo.get_untracked() {
                    drop(open_path(repo.absolute(&file.path)));
                }
            })
        }))
        .child(
            ui::group_start(ui::menu_row("Discard changes…", move || {
                ask(&|file| store.ask_discard(&file.path))
            }))
            .text_color(theme::DANGER),
        )
}

/// What discarding a change asks before it does, in place: a row of two
/// equal halves under the list, which shows while there is a question.
/// Discarding cannot be undone.
fn confirm_discard(store: Store) -> impl IntoElement {
    dynamic(move || {
        store.discarding.get().map(|path| {
            let name = crate::git::name_of(&path).to_owned();
            view()
                .test_id("confirm-discard")
                .h(ui::ROW_HEIGHT + ui::EDGE)
                .w_full()
                .flex_none()
                .flex_row()
                .border_t_1()
                .border_color(theme::BORDER)
                .child(
                    ui::button("Cancel", Tone::Normal)
                        .flex_1()
                        .justify_center()
                        .test_id("discard-cancel")
                        .on_press(move || store.answer_discard(false)),
                )
                .child(
                    ui::button(format!("Discard {name}"), Tone::Danger)
                        .flex_1()
                        .min_w(px(0.0))
                        .justify_center()
                        .border_l_1()
                        .border_color(theme::DANGER)
                        .label(format!("Discard the changes to {path}"))
                        .test_id("discard-confirm")
                        .tooltip(ui::hint(move || {
                            format!("Discard the changes to {path}. This cannot be undone.")
                        }))
                        .on_press(move || store.answer_discard(true)),
                )
        })
    })
}

/// The commit form, pinned under the list: the summary, the description,
/// and the row that commits what is staged to the branch. Return in the
/// summary commits too.
fn commit_form(store: Store) -> View {
    let row = || {
        view()
            .w_full()
            .flex_none()
            .flex_row()
            .border_t_1()
            .border_color(theme::BORDER)
    };
    let says = move || {
        let status = store.status.get();
        let staged = status.staged_count();
        let branch = status.head.label();
        if staged == 0 {
            "Stage changes to commit".to_owned()
        } else if branch.is_empty() {
            format!("Commit {}", format::counted(staged, "file"))
        } else {
            format!("Commit {} to {branch}", format::counted(staged, "file"))
        }
    };
    view()
        .w_full()
        .flex_none()
        .flex_col()
        .child(
            row().h(ui::ROW_HEIGHT + ui::EDGE).child(
                ui::text_field(store.summary)
                    .flex_1()
                    .placeholder("Summary")
                    .label("Commit summary")
                    .test_id("commit-summary")
                    .on_submit(move |_: &str| store.commit()),
            ),
        )
        .child(
            row().child(
                ui::text_area(store.description)
                    .placeholder("Description")
                    .label("Commit description")
                    .test_id("commit-description"),
            ),
        )
        .child(
            row().h(ui::ROW_HEIGHT + ui::EDGE).child(
                ui::button(says, Tone::Accent)
                    .flex_1()
                    .min_w(px(0.0))
                    .justify_center()
                    .label("Commit")
                    .test_id("commit")
                    .disabled(move || !store.can_commit())
                    .on_press(move || store.commit()),
            ),
        )
}
