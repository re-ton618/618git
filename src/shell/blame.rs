//! The blame of a file: each of its lines beside the commit that last
//! changed it, who made that commit and how long ago, written once at the
//! top of each run of lines of one commit. A press on that column opens the
//! commit.

use std::{rc::Rc, sync::Arc};

use nsh_core::{LineHeight, element::AnimatedValue, prelude::*};

use super::code::{
    CHARACTER_ASPECT, CODE_PADDING, CODE_TEXT_SIZE, NUMBER_PADDING, NUMBER_TEXT_SIZE, ROW, clipped,
    columns, number_width,
};
use crate::{
    format,
    git::{Blame, BlameCommit, BlameLine},
    store::{BlameState, Store},
    theme,
    ui::{self, MenuRow, RowMenu, RowScroll, Voice},
};

/// The column of who changed a line: its commit's short id, its author and
/// its age, each in this many characters, a space between them.
const ID_COLUMNS: usize = 7;
const AUTHOR_COLUMNS: usize = 16;
const AGE_COLUMNS: usize = 8;
const WHO_COLUMNS: usize = ID_COLUMNS + 1 + AUTHOR_COLUMNS + 1 + AGE_COLUMNS;

pub(super) fn pane(store: Store) -> View {
    let blame = computed(move || match store.blame.get() {
        BlameState::Ready(blame) => Some(blame),
        BlameState::Nothing | BlameState::New | BlameState::Loading | BlameState::Failed(_) => None,
    });
    let said = dynamic(move || {
        let line = |strip: View| strip.border_b_1().border_color(theme::BORDER);
        match store.blame.get() {
            BlameState::Nothing => vec![ui::strip(
                "Select a file to see who last changed each line.",
                Voice::Plain,
            )],
            BlameState::New => vec![ui::strip(
                "This file is new: none of its lines is committed yet.",
                Voice::Plain,
            )],
            BlameState::Loading => vec![ui::strip("Reading the blame…", Voice::Plain)],
            BlameState::Failed(why) => vec![line(ui::strip(why, Voice::Failed))],
            BlameState::Ready(blame) => {
                let mut strips = Vec::new();
                if blame.binary {
                    strips.push(ui::strip(
                        "This file is not text, so it has no lines to blame.",
                        Voice::Plain,
                    ));
                }
                if blame.truncated {
                    strips.push(line(ui::strip(
                        "This file is long: only its start is shown.",
                        Voice::Waiting,
                    )));
                }
                strips
            }
        }
    });
    let lines = dynamic(move || {
        // Read so that another blame gets a list of its own, from its top.
        blame.with(|_| ());
        untracked(|| list(store, blame))
    });
    view()
        .test_id("blame")
        .flex_1()
        .min_h(px(0.0))
        .min_w(px(0.0))
        .flex_col()
        .child(said)
        .child(lines)
}

/// What a row and its cells share.
#[derive(Clone, Copy)]
struct Sheet {
    blame: Memo<Option<Rc<Blame>>>,
    /// How far the rows are scrolled sideways: what keeps the gutter at the
    /// pane's left edge, natively.
    scrolled: AnimatedValue,
    number_width: Memo<f32>,
    menu: RowMenu,
}

/// How wide the column of who changed a line is.
fn who_width() -> f32 {
    WHO_COLUMNS as f32 * NUMBER_TEXT_SIZE * CHARACTER_ASPECT + 2.0 * NUMBER_PADDING
}

/// The blame's rows: a list the app scrolls up and down, inside an area
/// the platform scrolls sideways when a line is longer than the pane.
fn list(store: Store, blame: Memo<Option<Rc<Blame>>>) -> impl IntoElement {
    let count = move || blame.with(|blame| blame.as_ref().map_or(0, |blame| blame.lines.len()));
    let number_width = computed(move || {
        number_width(blame.with(|blame| {
            blame
                .as_ref()
                .and_then(|blame| blame.lines.last())
                .map_or(0, |line| line.number)
        }))
    });
    let widest = computed(move || {
        blame.with(|blame| {
            blame.as_ref().map_or(0, |blame| {
                let widths = blame.lines.iter().map(|line| columns(&line.text));
                widths.max().unwrap_or(0)
            })
        })
    });
    let content_width = computed(move || {
        who_width()
            + number_width.get()
            + widest.get() as f32 * CODE_TEXT_SIZE * CHARACTER_ASPECT
            + 2.0 * CODE_PADDING
    });
    let sheet = Sheet {
        blame,
        scrolled: animated_value(0.0),
        number_width,
        menu: RowMenu::new(),
    };
    let rows = element_ref();
    let scroll = RowScroll::new(rows, ROW, count);
    let list = scroll
        .drive(nsh_core::prelude::list(count, move |at| {
            row(store, sheet, at)
        }))
        .element_ref(&rows)
        .estimated_item_size(ROW)
        .label("Blame");
    let area = scroll
        .sideways(
            list,
            move || content_width.get(),
            &sheet.scrolled,
            "Scroll the blame",
        )
        .test_id("blame-lines");
    sheet
        .menu
        .around(area, scroll, move |row| line_menu(store, blame, row))
}

/// The line at `row` of the blame, and its commit.
fn line_at(blame: &Blame, row: usize) -> Option<(&BlameLine, &Arc<BlameCommit>)> {
    let line = blame.lines.get(row)?;
    Some((line, blame.commits.get(line.commit as usize)?))
}

/// The rows of the menu about the line at `row`: its commit opened or its
/// id copied (a line committed), and the line copied.
fn line_menu(store: Store, blame: Memo<Option<Rc<Blame>>>, row: usize) -> Vec<MenuRow> {
    let found = blame.with_untracked(|blame| {
        let (line, commit) = line_at(blame.as_ref()?, row)?;
        Some((
            commit.id.clone(),
            commit.uncommitted(),
            line.text.to_string(),
        ))
    });
    let Some((id, uncommitted, text)) = found else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    if !uncommitted {
        let shown = id.clone();
        rows.push(ui::menu_row("Show commit", move || {
            store.show_commit(&shown);
        }));
        rows.push(ui::group_start(ui::menu_row("Copy commit ID", move || {
            drop(set_clipboard_text(id.clone()));
        })));
    }
    rows.push(ui::menu_row("Copy line", move || {
        drop(set_clipboard_text(text.clone()));
    }));
    rows
}

/// A cell of the list: it shows whichever line it is given. The column of
/// who changed it, and its number, stay at the pane's left edge while the
/// code scrolls sideways under them; pressed, they open its commit.
fn row(store: Store, sheet: Sheet, at: Position) -> View {
    // The line and its commit as the blame holds them, not copies of
    // them: a row is given another line at every step of a scroll.
    let shown = computed(move || {
        sheet.blame.with(|blame| {
            let blame = blame.as_ref()?;
            let (line, commit) = line_at(blame, at.index())?;
            // The first line of a run of one commit's lines says whose.
            let starts = at.index() == 0
                || blame
                    .lines
                    .get(at.index() - 1)
                    .is_none_or(|before| before.commit != line.commit);
            Some((line.clone(), Arc::clone(commit), starts))
        })
    });
    let starts = move || shown.with(|shown| shown.as_ref().is_some_and(|(_, _, starts)| *starts));
    let uncommitted = move || {
        shown.with(|shown| {
            shown
                .as_ref()
                .is_some_and(|(_, commit, _)| commit.uncommitted())
        })
    };
    let who = text(move || {
        shown.with(|shown| {
            let Some((_, commit, true)) = shown else {
                return String::new();
            };
            if commit.uncommitted() {
                return "Not committed yet".to_owned();
            }
            format!(
                "{:ID_COLUMNS$} {:<AUTHOR_COLUMNS$.AUTHOR_COLUMNS$} {:>AGE_COLUMNS$}",
                commit.short_id(),
                commit.author,
                format::age(format::now(), commit.time)
            )
        })
    })
    .w(px(who_width()))
    .h_full()
    .flex_none()
    .px(px(NUMBER_PADDING))
    .border_r_1()
    .border_color(theme::BORDER)
    .number_of_lines(1)
    .text_size(px(NUMBER_TEXT_SIZE))
    .line_height(LineHeight::Points(ROW))
    .text_color(theme::TEXT_MUTED);
    let number = text(move || {
        shown.with(|shown| {
            shown
                .as_ref()
                .map(|(line, _, _)| line.number.to_string())
                .unwrap_or_default()
        })
    })
    .w(move || px(sheet.number_width.get()))
    .h_full()
    .flex_none()
    .px(px(NUMBER_PADDING))
    .border_r_1()
    .border_color(theme::BORDER)
    .text_right()
    .tabular_nums()
    .number_of_lines(1)
    .text_size(px(NUMBER_TEXT_SIZE))
    .line_height(LineHeight::Points(ROW))
    .text_color(theme::TEXT_FAINT);
    let gutter = view()
        .h_full()
        .flex_none()
        .flex_row()
        .bind_translate_x(&sheet.scrolled)
        .z_index(1)
        .bg(theme::BACKGROUND)
        .role(AccessibilityRole::Button)
        .label(move || {
            shown.with(|shown| {
                shown
                    .as_ref()
                    .map(|(line, commit, _)| format!("Line {}, {}", line.number, commit.summary))
                    .unwrap_or_default()
            })
        })
        .disabled(uncommitted)
        .transition_colors()
        .hover(|style| style.bg(theme::SURFACE))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .on_press(move || {
            let id = shown.with_untracked(|shown| {
                shown
                    .as_ref()
                    .filter(|(_, commit, _)| !commit.uncommitted())
                    .map(|(_, commit, _)| commit.id.clone())
            });
            if let Some(id) = id {
                store.show_commit(&id);
            }
        })
        .child(who)
        .child(number);
    let gutter = sheet.menu.focus(gutter, at);
    let code = text(move || {
        shown.with(|shown| {
            shown
                .as_ref()
                .map(|(line, _, _)| clipped(&line.text))
                .unwrap_or_default()
        })
    })
    .flex_none()
    .px(px(CODE_PADDING))
    .number_of_lines(1)
    .text_size(px(CODE_TEXT_SIZE))
    .line_height(LineHeight::Points(ROW))
    .text_color(theme::TEXT);
    let row = view()
        .h(ROW)
        .w_full()
        .flex_row()
        .items_center()
        .overflow_hidden()
        .border_color(theme::BORDER)
        // A run of another commit's lines begins under a line.
        .style_when(
            move || starts() && at.index() > 0,
            |style| style.border_t_1(),
        )
        .child(gutter)
        .child(code);
    sheet.menu.touch(row, at)
}
