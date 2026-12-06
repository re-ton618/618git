//! The History tab: the commits behind what is checked out, the newest
//! first, a line each. More are read as the list nears its end.

use nsh_core::prelude::*;

use crate::{
    format,
    git::Commit,
    store::Store,
    theme,
    ui::{self, MenuRow, RowMenu, RowScroll, Voice},
};

/// A commit's line: its summary over who made it and when, and its line.
const LINE: Points = px(41.0);
const LINE_PADDING: Points = px(10.0);
/// The room between the two lines of text, and between a line's text and
/// the note at its far edge.
const TEXT_GAP: Points = px(2.0);
const NOTE_GAP: Points = px(8.0);
const SUMMARY_TEXT_SIZE: Points = px(12.0);
const NOTE_TEXT_SIZE: Points = px(10.0);
/// The most room the branches and tags on a commit take before they are
/// cut.
const REFS_MAX_WIDTH: Points = px(150.0);

pub(super) fn body(store: Store) -> View {
    let count = computed(move || store.commits.with(|commits| commits.len()));
    let rows = element_ref();
    let scroll = RowScroll::new(rows, LINE, move || count.get());
    let menu = RowMenu::new();
    let list = scroll
        .drive(virtual_list(
            move || count.get(),
            move |at| line(store, menu, at),
        ))
        .element_ref(&rows)
        .estimated_item_size(LINE)
        .keys(move || {
            store.commits.with(|commits| {
                commits
                    .iter()
                    .map(|commit| ui::row_key(&commit.id))
                    .collect::<Vec<_>>()
            })
        })
        .empty(ui::strip("No commits yet.", Voice::Plain))
        // The engine asks for the next page as the rows near their end,
        // wherever the offset came from: the app's scroll commands too.
        .on_load_more(move || store.load_more_history());
    let list = scroll
        .frame(view().flex_1().min_h(px(0.0)), list, "Scroll the history")
        .test_id("history-list");
    let list = menu.around(list, scroll, move |row| commit_menu(store, row));

    view()
        .test_id("history")
        .flex_1()
        .min_h(px(0.0))
        .flex_col()
        .child(list)
}

/// A cell of the list: it shows whichever commit it is given. A line with
/// its bottom edge, the opened one on the surface with its summary in the
/// accent. A press opens it; the secondary button opens the list's menu
/// about it ([`commit_menu`]).
fn line(store: Store, menu: RowMenu, at: Position) -> impl IntoElement {
    let commit = computed(move || {
        store
            .commits
            .with(|commits| commits.get(at.index()).cloned())
    });
    let of = move |field: fn(&Commit) -> String| {
        move || commit.with(|commit| commit.as_ref().map(field).unwrap_or_default())
    };
    let opened = move || {
        let id = commit.with(|commit| commit.as_ref().map(|commit| commit.id.clone()));
        id.is_some() && id == store.commit.get()
    };
    // The commit the cell shows when it is asked about, not when it was
    // made.
    let ask = move |about: &dyn Fn(&Commit)| {
        if let Some(commit) = commit.get_untracked() {
            about(&commit);
        }
    };

    let summary = of(|commit| commit.summary.clone());
    let first = view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(NOTE_GAP)
        .child(
            text(summary)
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(SUMMARY_TEXT_SIZE)
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if opened() {
                        theme::ACCENT.get()
                    } else {
                        theme::TEXT.get()
                    }
                }),
        )
        .child(
            text(of(|commit| commit.short_id().to_owned()))
                .flex_none()
                .tabular_nums()
                .text_size(NOTE_TEXT_SIZE)
                .text_color(theme::TEXT_FAINT),
        );
    let second = view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(NOTE_GAP)
        .child(
            text(of(|commit| {
                format!(
                    "{} · {}",
                    commit.author,
                    format::ago(format::now(), commit.time)
                )
            }))
            .flex_1()
            .min_w(px(0.0))
            .truncate()
            .text_size(NOTE_TEXT_SIZE)
            .text_color(theme::TEXT_MUTED),
        )
        .child(
            text(of(|commit| commit.refs.join(", ")))
                .flex_none()
                .max_w(REFS_MAX_WIDTH)
                .number_of_lines(1)
                .text_size(NOTE_TEXT_SIZE)
                .text_color(theme::TEXT_FAINT),
        );

    let face = view()
        .h(LINE)
        .w_full()
        .flex_col()
        .justify_center()
        .gap(TEXT_GAP)
        .px(LINE_PADDING)
        .border_b_1()
        .border_color(theme::BORDER)
        .role(AccessibilityRole::Button)
        .label(move || format!("Commit {}", summary()))
        .accessibility_state(move || AccessibilityState {
            selected: opened(),
            ..Default::default()
        })
        .transition_colors()
        .style_when(opened, |style| style.bg(theme::SURFACE))
        .hover(|style| style.bg(theme::SURFACE))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .tooltip(ui::hint(summary))
        .on_press(move || ask(&|commit| store.open_commit(&commit.id)))
        .child(first)
        .child(second);

    menu.row(face, at)
}

/// The rows of the menu about the commit at `row` of the list: that commit
/// from then on, whatever the list goes on to hold there.
fn commit_menu(store: Store, row: usize) -> Vec<MenuRow> {
    let commit = store.commits.with_untracked(|commits| {
        let commit = commits.get(row)?;
        Some((commit.id.clone(), commit.summary.clone()))
    });
    let Some((id, summary)) = commit else {
        return Vec::new();
    };
    let copied = id.clone();
    vec![
        ui::menu_row("Open", move || store.open_commit(&id)),
        ui::group_start(ui::menu_row("Copy commit ID", move || {
            drop(set_clipboard(copied.clone()));
        })),
        ui::menu_row("Copy summary", move || {
            drop(set_clipboard(summary.clone()));
        }),
    ]
}
