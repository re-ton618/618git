//! The Branches panel, which the app bar's branch cell opens: the branches
//! to switch between, over the row that filters them and makes a new one.

use nsh_core::prelude::*;

use crate::{
    format,
    git::Branch,
    store::Store,
    theme,
    ui::{self, Side, Tone, Voice},
};

const PANEL_WIDTH: Points = px(340.0);
/// The most of the list that shows before it scrolls.
const LIST_MAX_HEIGHT: Points = px(320.0);
/// The trailing `Create` cell.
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
    // the name of the branch `Create` makes.
    let draft = signal(String::new());
    let shown = computed(move || {
        let wanted = draft.get().trim().to_lowercase();
        store.branches.with(|branches| {
            branches
                .iter()
                .filter(|branch| wanted.is_empty() || branch.name.to_lowercase().contains(&wanted))
                .cloned()
                .collect::<Vec<Branch>>()
        })
    });
    let first =
        computed(move || shown.with(|shown| shown.first().map(|branch| branch.name.clone())));
    // A name is free to make while no local branch has it.
    let cannot_create = move || {
        let name = draft.get();
        let name = name.trim();
        name.is_empty()
            || store.busy.get().is_some()
            || store
                .branches
                .with(|branches| branches.iter().any(|b| !b.remote && b.name == name))
    };

    let lines = each(
        move || shown.get(),
        // A branch that becomes the current one is another line.
        |branch: &Branch| (branch.name.clone(), branch.current),
        {
            let on_close = on_close.clone();
            move |branch, _| line(store, branch.get_untracked(), first, on_close.clone())
        },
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

    let create = {
        let on_close = on_close.clone();
        move || {
            if untracked(cannot_create) {
                return;
            }
            store.create_branch(&draft.get_untracked(), on_close.clone());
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
                    let create = create.clone();
                    move |_: &str| create()
                }),
        )
        .child(
            ui::button("Create", Tone::Accent)
                .w(ACTION_WIDTH)
                .flex_none()
                .justify_center()
                .border_l_1()
                .border_color(theme::BORDER)
                .label("Create branch")
                .test_id("branch-create")
                .disabled(cannot_create)
                .on_press(create),
        );

    let body = view()
        .test_id("branches")
        .flex_col()
        .text_size(LINE_TEXT_SIZE)
        .child(
            scroll()
                .max_h(LIST_MAX_HEIGHT)
                .child(view().w_full().flex_col().child(lines)),
        )
        .child(nothing)
        .child(entry);
    ui::floating_panel(anchor, Side::Left, PANEL_WIDTH, "Branches", on_close, body)
}

/// A branch's line: its name, and at the far edge whose it is or when it
/// last moved. Lines stack as a panel's rows do: each after the first with
/// its top edge. The current one is on the surface in the accent; a press
/// on another switches to it, and the secondary button opens its menu.
fn line(
    store: Store,
    branch: Branch,
    first: Memo<Option<String>>,
    on_close: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    let name = branch.name.clone();
    let switch = {
        let branch = branch.clone();
        move || {
            store.checkout(&branch);
            on_close();
        }
    };
    let after_first = {
        let name = name.clone();
        move || first.with(|first| first.as_deref() != Some(name.as_str()))
    };
    let note = if branch.current {
        "current".to_owned()
    } else if branch.remote {
        "remote".to_owned()
    } else {
        format::ago(format::now(), branch.time)
    };
    let current = branch.current;
    let label = if branch.current {
        format!("{name}, current branch")
    } else {
        format!("Switch to {name}")
    };
    let copied = name.clone();
    let face = view()
        .h(ui::LINE_HEIGHT)
        .w_full()
        .flex_none()
        .flex_row()
        .items_center()
        .gap(LINE_PADDING)
        .px(LINE_PADDING)
        .border_color(theme::BORDER)
        .style_when(after_first, |style| style.border_t_1())
        .text_color(if current { theme::ACCENT } else { theme::TEXT })
        .when(current, |line| line.bg(theme::SURFACE))
        .role(AccessibilityRole::Button)
        .label(label)
        .test_id(&format!("branch-{name}"))
        .accessibility_state(AccessibilityState {
            selected: current,
            ..Default::default()
        })
        .disabled(move || store.busy.get().is_some())
        .hover(|style| style.bg(theme::SURFACE))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .disabled_style(|style| style.opacity(0.5))
        .tooltip(ui::hint({
            let name = name.clone();
            move || name.clone()
        }))
        .on_press(switch.clone())
        .child(text(name).flex_1().min_w(px(0.0)).truncate())
        .child(
            text(note)
                .flex_none()
                .tabular_nums()
                .text_size(NOTE_TEXT_SIZE)
                .text_color(theme::TEXT_FAINT),
        );

    ui::subject_menu(face)
        .child(ui::menu_row("Switch", switch))
        .child(ui::group_start(ui::menu_row("Copy name", move || {
            drop(set_clipboard(copied.clone()));
        })))
}
