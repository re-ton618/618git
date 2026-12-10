//! The Changes tab: the files that differ from the last commit, each with
//! the mark that stages it, and the form that commits what is staged, a
//! tile of its own under them, with the bar of the commit's options.

use std::rc::Rc;

use nsh_core::prelude::*;

use super::parts;
use crate::{
    format,
    git::{ChangeKind, FileStatus, OperationKind, Staged},
    store::Store,
    theme,
    ui::{self, Icon, Mark, MenuRow, RowMenu, RowScroll, Tone, Voice},
};

/// A changed file's line, and the title over the list: 28 and their line.
const LINE: Points = px(29.0);
/// The title's inset.
const TITLE_PADDING: Points = px(10.0);
/// The commit bar: its inset, the note at its far edge, and the room
/// between the last commit's summary and that note (and between a menu
/// row's words and its mark).
const LAST_PADDING: Points = px(10.0);
const LAST_NOTE_TEXT_SIZE: Points = px(10.0);
const LAST_GAP: Points = px(8.0);
/// The committer's GitHub picture, a circle; GitHub is asked for it at
/// three times its size, for the sharpest screens.
const AVATAR_SIZE: Points = px(16.0);
const AVATAR_RADIUS: Points = px(8.0);
const AVATAR_PIXELS: u32 = 48;

pub(super) fn body(store: Store) -> View {
    let count = computed(move || store.status.with(|status| status.files.len()));
    let rows = element_ref();
    let scroll = RowScroll::new(rows, LINE, move || count.get());
    let menu = RowMenu::new();
    let list = scroll
        .drive(list(move || count.get(), move |at| line(store, menu, at)))
        .element_ref(&rows)
        .estimated_item_size(LINE)
        .keys(move || {
            store.status.with(|status| {
                status
                    .files
                    .iter()
                    .map(|file| ui::row_key(&file.path))
                    .collect::<Vec<_>>()
            })
        })
        .empty(ui::strip("No local changes.", Voice::Plain));
    let list = scroll
        .frame(view().flex_1().min_h(px(0.0)), list, "Scroll the changes")
        .test_id("changes-list");
    let list = menu.around(list, scroll, move |row| file_menu(store, row));

    view()
        .test_id("changes")
        .flex_1()
        .min_h(px(0.0))
        .flex_col()
        .child(title(store))
        .child(list)
        .child(confirm_discard(store))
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
                            staged => format!("{changed}, {} staged", format::grouped(staged)),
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
/// secondary button opens the list's menu about it ([`file_menu`]).
fn line(store: Store, menu: RowMenu, at: Position) -> impl IntoElement {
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

    menu.row(face, at)
}

/// The rows of the menu about the changed file at `row` of the list. They
/// are about that file from then on, wherever a later reading of the
/// repository puts it in the list.
fn file_menu(store: Store, row: usize) -> Vec<MenuRow> {
    let path = store
        .status
        .with_untracked(|status| status.files.get(row).map(|file| file.path.clone()));
    let Some(path) = path else {
        return Vec::new();
    };
    let path = Rc::<str>::from(path);
    let staged = {
        let path = path.clone();
        move || {
            store.status.with(|status| {
                status
                    .file(&path)
                    .is_some_and(|file| file.staged == Staged::All)
            })
        }
    };
    let about = move |does: fn(Store, &str)| {
        let path = path.clone();
        move || does(store, &path)
    };
    vec![
        ui::menu_row("Open", about(|store, path| store.select(path))),
        ui::group_start(ui::menu_row(
            move || {
                if staged() {
                    "Unstage".to_owned()
                } else {
                    "Stage".to_owned()
                }
            },
            about(|store, path| store.toggle_staged(path)),
        )),
        ui::menu_row(
            "Copy path",
            about(|_, path| drop(set_clipboard_text(path.to_owned()))),
        ),
        ui::menu_row(
            "Show in file manager",
            about(|store, path| {
                if let Some(repo) = store.repo.get_untracked() {
                    drop(reveal_path(repo.absolute(path)));
                }
            }),
        ),
        ui::menu_row(
            "Open file",
            about(|store, path| {
                if let Some(repo) = store.repo.get_untracked() {
                    drop(open_path(repo.absolute(path)));
                }
            }),
        ),
        ui::menu_row(
            "File history",
            about(|store, path| store.show_file_history(path)),
        ),
        ui::group_start(ui::menu_row(
            "Discard changes…",
            about(|store, path| store.ask_discard(path)),
        ))
        .text_color(theme::DANGER),
    ]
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
                        .disabled(move || store.waiting())
                        .tooltip(ui::hint(move || {
                            format!("Discard the changes to {path}. This cannot be undone.")
                        }))
                        .on_press(move || store.answer_discard(true)),
                )
        })
    })
}

/// The commit form, a tile of its own under the list: the summary, the
/// description, and the row that commits what is staged to the branch.
/// Return in the summary commits too. Each row draws the line above it, so
/// the first one shown (the last commit's, absent before the first commit)
/// is the tile's top edge.
/// The commit form, a tile of its own under the list: the bar about the
/// commit (who makes it, the one it goes on, its options), the summary,
/// the description, and the row that commits what is staged to the
/// branch. Return in the summary commits too. Each row draws the line
/// above it, so the bar's is the tile's top edge. The bar and the commit
/// row are `SURFACE`, as every bar is; the fields between them are the
/// background, as every field is.
pub(super) fn commit_form(store: Store) -> View {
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
        match store.operation_kind() {
            Some(OperationKind::Merge) => {
                return match store.conflicts() {
                    0 => "Commit the merge".to_owned(),
                    _ => "Settle the conflicts to commit".to_owned(),
                };
            }
            // The others make their commits themselves.
            Some(kind) => return format::capitalized(kind.in_progress()),
            None => {}
        }
        if store.amend.get() {
            return match staged {
                0 => "Amend the last commit".to_owned(),
                staged => format!("Amend with {}", format::counted(staged, "file")),
            };
        }
        if staged == 0 && store.allow_empty.get() {
            return if branch.is_empty() {
                "Make an empty commit".to_owned()
            } else {
                format!("Empty commit to {branch}")
            };
        }
        if staged == 0 {
            "Stage changes to commit".to_owned()
        } else if branch.is_empty() {
            format!("Commit {}", format::counted(staged, "file"))
        } else {
            format!("Commit {} to {branch}", format::counted(staged, "file"))
        }
    };
    view()
        .test_id("commit-form")
        .w_full()
        .flex_none()
        .flex_col()
        .bg(theme::BACKGROUND)
        .border_l_1()
        .border_r_1()
        .border_b_1()
        .border_color(theme::BORDER)
        .child(commit_bar(store))
        .child(
            row().h(ui::ROW_HEIGHT + ui::EDGE).child(
                ui::text_field(store.summary)
                    .flex_1()
                    .placeholder("Summary (required)")
                    .label("Commit summary")
                    .test_id("commit-summary")
                    .on_submit(move |_: &str| store.commit()),
            ),
        )
        .child(
            row().child(
                ui::text_area(store.description)
                    .placeholder("Description (optional)")
                    .label("Commit description")
                    .test_id("commit-description"),
            ),
        )
        .child(
            row().h(ui::ROW_HEIGHT + ui::EDGE).bg(theme::SURFACE).child(
                ui::button(says, Tone::Accent)
                    .flex_1()
                    .min_w(px(0.0))
                    .justify_center()
                    .hover(|style| style.bg(theme::PANEL))
                    .label("Commit")
                    .test_id("commit")
                    .disabled(move || !store.can_commit())
                    .on_press(move || store.commit()),
            ),
        )
}

/// The last commit, over the form that makes the next one: its summary,
/// when it was made, and the two things done to it. `Amend` is a check:
/// while it is on, the form holds that commit's message and the next
/// commit takes its place. `Undo` takes it back, its changes staged again
/// and its message in the form. Both rewrite the commit, so neither is
/// offered once a remote has it, nor for a merge: the line then says which
/// in place of the commit's age. Absent before the first commit.
/// The bar over the form that makes the next commit: who makes it (their
/// GitHub picture, where GitHub has one), the commit it goes on, with its
/// summary and when it was made, and the menu of what changes the next
/// commit ([`commit_options`]). Where the last commit is not to be
/// rewritten, the line says why in place of its age.
fn commit_bar(store: Store) -> View {
    let refused = move || store.rewrite_refused();
    let summary = move || {
        store
            .last
            .with(|last| last.as_ref().map(|last| last.summary.clone()))
            .unwrap_or_else(|| "No commits yet".to_owned())
    };
    let note = move || {
        let Some(time) = store.last.with(|last| last.as_ref().map(|last| last.time)) else {
            return String::new();
        };
        refused().map_or_else(|| format::ago(format::now(), time), str::to_owned)
    };
    let hint = move || match refused().filter(|_| store.last.with(Option::is_some)) {
        Some(why) => format!(
            "{}\nNot amended or undone here: {why}. Both would rewrite it.",
            summary()
        ),
        None => summary(),
    };
    view()
        .test_id("last-commit")
        .h(LINE)
        .w_full()
        .flex_none()
        .flex_row()
        .bg(theme::SURFACE)
        .border_t_1()
        .border_color(theme::BORDER)
        .child(committer(store))
        .child(
            view()
                .h_full()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(LAST_GAP)
                .px(LAST_PADDING)
                .tooltip(ui::hint(hint))
                .child(
                    text(summary)
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_color(theme::TEXT_MUTED),
                )
                .child(
                    text(note)
                        .flex_none()
                        .tabular_nums()
                        .number_of_lines(1)
                        .text_size(LAST_NOTE_TEXT_SIZE)
                        .text_color(move || {
                            if refused().is_some() {
                                theme::WARNING.get()
                            } else {
                                theme::TEXT_FAINT.get()
                            }
                        }),
                ),
        )
        .child(commit_options(store))
}

/// The bar's first cell: the GitHub picture of whoever Git's config says
/// commits ([`crate::git::Identity::avatar_url`]), with who that is in its
/// tooltip. Absent without an address, and once GitHub has none to give
/// (or cannot be reached).
fn committer(store: Store) -> View {
    let url = move || {
        store
            .identity
            .with(|identity| identity.avatar_url(AVATAR_PIXELS))
    };
    let failed = signal(None::<String>);
    let shows = move || {
        let url = url();
        url.is_some() && failed.get() != url
    };
    let who = move || {
        store.identity.with(|identity| {
            match (identity.name.is_empty(), identity.email.is_empty()) {
                (false, false) => format!("{} <{}>", identity.name, identity.email),
                (true, _) => identity.email.clone(),
                (false, true) => identity.name.clone(),
            }
        })
    };
    view()
        .test_id("committer")
        .h_full()
        .w(ui::LINE_HEIGHT)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .border_r_1()
        .border_color(theme::BORDER)
        .label(move || format!("Committing as {}", who()))
        .tooltip(ui::hint(move || format!("Committing as {}", who())))
        .style_when(move || !shows(), |style| style.hidden())
        .child(
            image(move || url().unwrap_or_default())
                .w(AVATAR_SIZE)
                .h(AVATAR_SIZE)
                .flex_shrink_0()
                .rounded(AVATAR_RADIUS)
                .on_error(move |_: &str| failed.set(url())),
        )
}

/// The bar's last cell and its menu: what changes the next commit, and the
/// one thing done to the last. `Amend` is a check: while it is on, the form
/// holds that commit's message and the next commit takes its place.
/// `Allow empty` lets the next commit change nothing. Both are for the one
/// commit. `Undo` takes the last commit back, its changes staged again and
/// its message in the form. Amending and undoing rewrite the commit, so
/// neither is offered once a remote has it, nor for a merge (the bar says
/// which). The cell reads in the accent while an option is on, and its
/// tooltip names the options that are.
fn commit_options(store: Store) -> impl IntoElement {
    let rewrites = move || store.rewrite_refused().is_some() || store.waiting();
    let mark = |on: Signal<bool>| {
        move || {
            if on.get() {
                Mark::Checked
            } else {
                Mark::Unchecked
            }
        }
    };
    let checks = |row: MenuRow, on: Signal<bool>| {
        row.checked(move || Some(on.get()))
            .justify_between()
            .gap(LAST_GAP)
            .child(ui::check_mark(mark(on)))
    };
    let on = move || {
        let mut on = Vec::new();
        if store.amend.get() {
            on.push("amending the last commit");
        }
        if store.allow_empty.get() {
            on.push("allowing an empty commit");
        }
        on
    };
    let said = move || match on().as_slice() {
        [] => "Commit options".to_owned(),
        on => format::capitalized(&on.join(", ")),
    };
    let trigger = ui::icon_cell(Icon::Options, ui::LINE_HEIGHT)
        .border_l_1()
        .border_color(theme::BORDER)
        .text_color(move || {
            if on().is_empty() {
                theme::TEXT_MUTED.get()
            } else {
                theme::ACCENT.get()
            }
        })
        .hover(|style| style.bg(theme::PANEL))
        .label(move || match on().as_slice() {
            [] => "Commit options".to_owned(),
            on => format!("Commit options: {}", on.join(", ")),
        })
        .test_id("commit-options")
        .tooltip(ui::hint(said));

    ui::bar_menu(trigger)
        .child(
            checks(
                ui::menu_row("Amend last commit", move || {
                    store.set_amend(!store.amend.get_untracked());
                }),
                store.amend,
            )
            .disabled(rewrites)
            .test_id("amend")
            .tooltip(ui::hint(|| {
                "The next commit takes the last one's place, with its message to edit".to_owned()
            })),
        )
        .child(
            checks(
                ui::menu_row("Allow empty commit", move || {
                    store.allow_empty.set(!store.allow_empty.get_untracked());
                }),
                store.allow_empty,
            )
            .disabled(move || store.waiting() || store.operation_kind().is_some())
            .test_id("allow-empty")
            .tooltip(ui::hint(|| {
                "The next commit may change nothing: no file needs to be staged".to_owned()
            })),
        )
        .child(
            ui::group_start(ui::menu_row("Undo last commit", move || store.undo_commit()))
                .disabled(rewrites)
                .test_id("undo-commit")
                .tooltip(ui::hint(|| {
                    "Takes the last commit back: its changes are staged again, its message is in the form"
                        .to_owned()
                })),
        )
}
