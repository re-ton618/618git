//! The Branches panel, which the app bar's branch cell opens: the branches
//! to switch between, each local one with the cells that merge it into the
//! one checked out, rename it and delete it, over the row that filters
//! them and makes a new one.

use nsh_core::prelude::*;

use crate::{
    format,
    git::Branch,
    store::Store,
    theme,
    ui::{self, Icon, RowScroll, Side, Tone, Voice},
};

const PANEL_WIDTH: Points = px(340.0);
/// The most of the list that shows before it scrolls.
const LIST_MAX_HEIGHT: Points = px(320.0);
/// The trailing `Create` (or `Rename`) cell.
const ACTION_WIDTH: Points = px(60.0);
/// A line's inset and text, and a note at its far edge.
const LINE_PADDING: Points = px(10.0);
const LINE_TEXT_SIZE: Points = px(11.0);
const NOTE_TEXT_SIZE: Points = px(10.0);

/// The Branches panel, below the left end of `anchor`.
pub(super) fn panel(
    store: Store,
    anchor: &ElementRef,
    on_close: impl Fn() + Clone + 'static,
) -> Overlay {
    // The row's field does both: what is typed filters the list, and is
    // the name of the branch `Create` makes. While a branch is being
    // renamed, it is that branch's new name instead.
    let draft = signal(String::new());
    let renaming = signal(None::<String>);
    // The branches listed, by where they are among the repository's.
    let shown = computed(move || {
        let wanted = match renaming.get() {
            Some(_) => String::new(),
            None => draft.get().trim().to_lowercase(),
        };
        store.branches.with(|branches| {
            branches
                .iter()
                .enumerate()
                .filter(|(_, branch)| {
                    wanted.is_empty() || branch.name.to_lowercase().contains(&wanted)
                })
                .map(|(index, _)| index)
                .collect::<Vec<usize>>()
        })
    });
    // A name is free to take while no local branch has it.
    let cannot_name = move || {
        let name = draft.get();
        let name = name.trim();
        name.is_empty()
            || store.waiting()
            || store
                .branches
                .with(|branches| branches.iter().any(|b| !b.remote && b.name == name))
    };

    let count = move || shown.with(|shown| shown.len());
    let rows = element_ref();
    let list_scroll = RowScroll::new(rows, ui::LINE_HEIGHT, count);
    let lines = {
        let on_close = on_close.clone();
        list(count, move |at| {
            let branch = computed(move || {
                let index = shown.with(|shown| shown.get(at.index()).copied())?;
                store.branches.with(|branches| branches.get(index).cloned())
            });
            let rename = move |name: &str| {
                renaming.set(Some(name.to_owned()));
                draft.set(name.to_owned());
            };
            let on_close = on_close.clone();
            // A line is made for its branch, and made again for another.
            view().h(ui::LINE_HEIGHT).w_full().child(dynamic(move || {
                branch
                    .get()
                    .map(|branch| line(store, branch, at, rename, on_close.clone()))
            }))
        })
    };
    let lines = list_scroll
        .drive(lines)
        .element_ref(&rows)
        .estimated_item_size(ui::LINE_HEIGHT)
        .keys(move || {
            store.branches.with(|branches| {
                shown.with(|shown| {
                    let named = shown.iter().filter_map(|&index| branches.get(index));
                    named
                        .map(|branch| ui::row_key(&branch.name))
                        .collect::<Vec<_>>()
                })
            })
        });
    let lines = list_scroll.frame(
        view()
            .w_full()
            .h(move || px((count() as f32 * ui::LINE_HEIGHT.0).min(LIST_MAX_HEIGHT.0))),
        lines,
        "Scroll the branches",
    );
    let nothing = dynamic(move || {
        shown.with(|shown| shown.is_empty()).then(|| {
            let wanted = draft.get();
            let wanted = wanted.trim();
            let said = if wanted.is_empty() {
                "No branches yet.".to_owned()
            } else {
                format!("No branch matches “{wanted}”.")
            };
            ui::strip(said, Voice::Plain)
        })
    });

    let submit = {
        let on_close = on_close.clone();
        move || {
            if untracked(cannot_name) {
                return;
            }
            let name = draft.get_untracked();
            match renaming.get_untracked() {
                Some(branch) => store.rename_branch(&branch, &name, move || {
                    renaming.set(None);
                    draft.set(String::new());
                }),
                None => store.create_branch(&name, on_close.clone()),
            }
        }
    };
    let entry = view()
        .h(ui::ROW_HEIGHT + ui::EDGE)
        .w_full()
        .flex_none()
        .flex_row()
        .border_t_1()
        .border_color(theme::BORDER)
        .child(
            ui::text_field(draft)
                .flex_1()
                .placeholder("Filter, or name a new branch")
                .label("Branch name")
                .test_id("branch-name")
                .auto_focus(true)
                .on_submit({
                    let submit = submit.clone();
                    move |_: &str| submit()
                }),
        )
        .child(
            ui::button(
                move || {
                    match renaming.get() {
                        Some(_) => "Rename",
                        None => "Create",
                    }
                    .to_owned()
                },
                Tone::Accent,
            )
            .w(ACTION_WIDTH)
            .flex_none()
            .justify_center()
            .border_l_1()
            .border_color(theme::BORDER)
            .label(move || match renaming.get() {
                Some(branch) => format!("Rename {branch}"),
                None => "Create branch".to_owned(),
            })
            .test_id("branch-create")
            .disabled(cannot_name)
            .on_press(submit),
        )
        // What gives the renaming up, while there is one.
        .child(
            ui::button("×", Tone::Quiet)
                .w(ui::ROW_HEIGHT)
                .flex_none()
                .justify_center()
                .border_l_1()
                .border_color(theme::BORDER)
                .label("Keep the branch's name")
                .test_id("rename-cancel")
                .style_when(
                    move || renaming.with(|renaming| renaming.is_none()),
                    |style| style.hidden(),
                )
                .on_press(move || {
                    renaming.set(None);
                    draft.set(String::new());
                }),
        );

    let body = view()
        .test_id("branches")
        .flex_col()
        .text_size(LINE_TEXT_SIZE)
        .child(lines)
        .child(nothing)
        .child(confirm_delete(store))
        .child(entry);
    ui::floating_panel(anchor, Side::Left, PANEL_WIDTH, "Branches", on_close, body)
}

/// What deleting a branch asks before it forces it, in place: Git kept the
/// branch because it has commits no other branch has, and says so; under
/// its words, a row of two equal halves. Forcing it cannot be undone.
fn confirm_delete(store: Store) -> impl IntoElement {
    dynamic(move || {
        store.deleting.get().map(|(branch, said)| {
            let named = branch.clone();
            view()
                .test_id("confirm-delete")
                .w_full()
                .flex_none()
                .flex_col()
                .border_t_1()
                .border_color(theme::BORDER)
                .child(ui::strip(said, Voice::Waiting))
                .child(
                    view()
                        .h(ui::ROW_HEIGHT + ui::EDGE)
                        .w_full()
                        .flex_row()
                        .border_t_1()
                        .border_color(theme::BORDER)
                        .child(
                            ui::button("Cancel", Tone::Normal)
                                .flex_1()
                                .justify_center()
                                .test_id("delete-cancel")
                                .on_press(move || store.answer_delete(false)),
                        )
                        .child(
                            ui::button(format!("Delete {branch}"), Tone::Danger)
                                .flex_1()
                                .min_w(px(0.0))
                                .justify_center()
                                .border_l_1()
                                .border_color(theme::DANGER)
                                .label(format!("Delete {branch} and the commits only it has"))
                                .test_id("delete-confirm")
                                .disabled(move || store.waiting())
                                .tooltip(ui::hint(move || {
                                    format!(
                                        "Delete {named} with the commits only it has. This cannot be undone."
                                    )
                                }))
                                .on_press(move || store.answer_delete(true)),
                        ),
                )
        })
    })
}

/// A square trailing cell of a branch's line, with its left edge.
fn cell(icon: Icon, store: Store) -> View {
    ui::icon_cell(icon, ui::LINE_HEIGHT)
        .border_l_1()
        .border_color(theme::BORDER)
        .disabled(move || store.waiting())
        .hover(|style| style.bg(theme::SURFACE).text_color(theme::TEXT))
}

/// A branch's line: its name, at the far edge whose it is or when it last
/// moved, and for a local one the cells that merge it in, rename it and
/// delete it. Lines stack as a panel's rows do: each after the first with
/// its top edge. The current one is on the surface in the accent; a press
/// on another switches to it, and the secondary button opens its menu.
fn line(
    store: Store,
    branch: Branch,
    at: Position,
    rename: impl Fn(&str) + Clone + 'static,
    on_close: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    let name = branch.name.clone();
    let (current, local) = (branch.current, !branch.remote);
    let switch = {
        let (branch, on_close) = (branch.clone(), on_close.clone());
        move || {
            store.checkout(&branch);
            on_close();
        }
    };
    let merge = {
        let branch = branch.clone();
        move || {
            store.merge(&branch);
            on_close();
        }
    };
    let rename = {
        let name = name.clone();
        move || rename(&name)
    };
    let delete = {
        let name = name.clone();
        move || store.delete_branch(&name)
    };
    let note = if current {
        "current".to_owned()
    } else if branch.remote {
        "remote".to_owned()
    } else {
        format::ago(format::now(), branch.time)
    };
    let label = if current {
        format!("{name}, current branch")
    } else {
        format!("Switch to {name}")
    };
    let into = store.status.with_untracked(|status| status.head.label());
    let merge_says = format!("Merge {name} into {into}");
    let copied = name.clone();

    let named = view()
        .h_full()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(LINE_PADDING)
        .px(LINE_PADDING)
        .child(text(name.clone()).flex_1().min_w(px(0.0)).truncate())
        .child(
            text(note)
                .flex_none()
                .tabular_nums()
                .text_size(NOTE_TEXT_SIZE)
                .text_color(theme::TEXT_FAINT),
        );
    // What is done to the branch, at the line's far edge: a branch is
    // merged into the current one, so the current one has no such cell,
    // and it is never the one deleted. A remote's is only switched to and
    // merged in.
    let merge_cell = (!current).then(|| {
        let says = merge_says.clone();
        cell(Icon::Merge, store)
            .label(merge_says.clone())
            .test_id(&format!("merge-{name}"))
            .tooltip(ui::hint(move || says.clone()))
            .on_press(merge.clone())
    });
    let rename_cell = local.then(|| {
        cell(Icon::Rename, store)
            .label(format!("Rename {name}"))
            .test_id(&format!("rename-{name}"))
            .tooltip(ui::hint(|| "Rename".to_owned()))
            .on_press(rename.clone())
    });
    let delete_cell = (local && !current).then(|| {
        ui::button("×", Tone::Quiet)
            .w(ui::LINE_HEIGHT)
            .flex_none()
            .justify_center()
            .border_l_1()
            .border_color(theme::BORDER)
            .label(format!("Delete {name}"))
            .test_id(&format!("delete-{name}"))
            .disabled(move || store.waiting())
            .tooltip(ui::hint(|| "Delete".to_owned()))
            .on_press(delete.clone())
    });
    let face = view()
        .h(ui::LINE_HEIGHT)
        .w_full()
        .flex_none()
        .flex_row()
        .border_color(theme::BORDER)
        .style_when(move || at.index() > 0, |style| style.border_t_1())
        .text_color(if current { theme::ACCENT } else { theme::TEXT })
        .when(current, |line| line.bg(theme::SURFACE))
        .role(AccessibilityRole::Button)
        .label(label)
        .test_id(&format!("branch-{name}"))
        .accessibility_state(AccessibilityState {
            selected: current,
            ..Default::default()
        })
        .disabled(move || store.waiting())
        .hover(|style| style.bg(theme::SURFACE))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .disabled_style(|style| style.opacity(0.5))
        .tooltip(ui::hint({
            let name = name.clone();
            move || name.clone()
        }))
        .on_press(switch.clone())
        .child(named)
        .children(merge_cell)
        .children(rename_cell)
        .children(delete_cell);

    // The menu's rows are made when it opens: each line would hold its
    // rows closed.
    ui::subject_menu(face).child(dynamic(move || {
        let mut rows = vec![ui::menu_row("Switch", switch.clone())];
        if !current {
            rows.push(ui::group_start(ui::menu_row(
                merge_says.clone(),
                merge.clone(),
            )));
        }
        let copy = ui::menu_row("Copy name", {
            let copied = copied.clone();
            move || drop(set_clipboard_text(copied.clone()))
        });
        match (local, current) {
            (true, false) => rows.extend([ui::menu_row("Rename…", rename.clone()), copy]),
            (true, true) => rows.extend([
                ui::group_start(ui::menu_row("Rename…", rename.clone())),
                copy,
            ]),
            (false, _) => rows.push(copy),
        }
        if local && !current {
            rows.push(
                ui::group_start(ui::menu_row("Delete…", delete.clone())).text_color(theme::DANGER),
            );
        }
        rows
    }))
}
