//! A diff, drawn: its lines in a virtual list, each with its number in the
//! old and in the new file, added lines on a tint of their color and
//! removed ones on theirs. A hunk's header is a strip across the list.
//!
//! Every row is one height, so the app can drive the list's scrolling
//! ([`RowScroll`]). A line is never wrapped: a diff wider than its pane
//! scrolls sideways, natively, and the line numbers stay at the pane's left
//! edge, moved by the scroll's own offset.
//!
//! Where the diff's hunks and lines can be staged apart (the Changes tab's
//! diff of a tracked text file), that column of numbers is also what does
//! it: in a hunk's header it is the cell that stages (or unstages) the
//! hunk, and on a changed line it picks the line, for the content header's
//! cell to stage what is picked. A line's menu does both at once.

use std::rc::Rc;

use nsh_core::{LineHeight, element::AnimatedValue, prelude::*};

use crate::{
    git::{Diff, DiffLine, LineKind, Side},
    store::{DiffState, Store},
    theme,
    ui::{self, MenuRow, RowMenu, RowScroll, Voice},
};

/// A row of the diff: a line of code, or a hunk's header. All are one
/// height.
const ROW: Points = px(20.0);
/// A line of code's text.
const CODE_TEXT_SIZE: f32 = 11.0;
/// A line number, and the inset of its column.
const NUMBER_TEXT_SIZE: f32 = 10.0;
const NUMBER_PADDING: f32 = 6.0;
/// The fewest digits a number column has room for.
const NUMBER_MIN_DIGITS: usize = 3;
/// The column of `+` and `−`.
const MARK_WIDTH: f32 = 18.0;
/// The code's inset at its far edge.
const CODE_PADDING: f32 = 10.0;
/// A hunk's header is written smaller.
const HUNK_TEXT_SIZE: f32 = 10.0;
/// The fill of a changed line: 10% of its color.
const CHANGE_TINT: f32 = 0.10;
/// The fill of a picked line's numbers: the selected tint.
const PICKED_TINT: f32 = 0.10;
/// A character is 0.6 of its text size wide.
const CHARACTER_ASPECT: f32 = 0.6;
/// The most characters of a line that are drawn; a longer one (a minified
/// file's) ends in `…`.
const MOST_COLUMNS: usize = 2000;

/// The diff `state` holds, or what there is to say instead of it
/// (`nothing` while nothing is selected). `key` names what the diff is of:
/// when it changes, the list starts again at its top. `staging`: the store
/// whose picked lines the diff shows and whose hunks and lines it stages,
/// where the diff is one that can be (the Changes tab's).
pub(super) fn pane(
    state: impl Fn() -> DiffState + Copy + 'static,
    key: impl Fn() -> Option<String> + 'static,
    nothing: &'static str,
    staging: Option<Store>,
) -> View {
    let diff = computed(move || match state() {
        DiffState::Ready(diff) => Some(diff),
        DiffState::Nothing | DiffState::Loading | DiffState::Failed(_) => None,
    });
    // What there is to say about the diff, over its lines.
    let said = dynamic(move || {
        let line = |strip: View| strip.border_b_1().border_color(theme::BORDER);
        match state() {
            DiffState::Nothing => vec![ui::strip(nothing, Voice::Plain)],
            DiffState::Loading => vec![ui::strip("Reading the diff…", Voice::Plain)],
            DiffState::Failed(why) => vec![line(ui::strip(why, Voice::Failed))],
            DiffState::Ready(diff) => {
                let mut strips = Vec::new();
                if diff.binary {
                    strips.push(ui::strip(
                        "This file is not text, so its change has no lines to show.",
                        Voice::Plain,
                    ));
                } else if diff.is_empty() {
                    strips.push(ui::strip("No lines changed.", Voice::Plain));
                }
                if diff.truncated {
                    strips.push(line(ui::strip(
                        "This diff is long: only its start is shown.",
                        Voice::Waiting,
                    )));
                }
                strips
            }
        }
    });
    let lines = dynamic(move || {
        // Read so that another file's diff gets a list of its own.
        key();
        untracked(|| list(diff, staging))
    });
    view()
        .test_id("diff")
        .flex_1()
        .min_h(px(0.0))
        .min_w(px(0.0))
        .flex_col()
        .child(said)
        .child(lines)
}

/// How many columns `text` takes in a monospace face: one a character, two
/// for the wide ones (CJK, emoji), erring on the wide side.
fn columns(text: &str) -> usize {
    text.chars()
        .take(MOST_COLUMNS)
        .map(|letter| if (letter as u32) < 0x1100 { 1 } else { 2 })
        .sum()
}

/// What a row and its cells share: the diff, where it is scrolled to
/// sideways, and the width of a number column.
#[derive(Clone, Copy)]
struct Sheet {
    diff: Memo<Option<Rc<Diff>>>,
    /// How far the rows are scrolled sideways: what moves the gutter back
    /// to the pane's left edge, natively.
    scrolled: AnimatedValue,
    number_width: Memo<f32>,
    /// Where the diff's hunks and lines can be staged apart: the store
    /// that does it, and whether that stages them or unstages them.
    staging: Option<Store>,
    side: Memo<Option<Side>>,
    /// The menu about a line, where the diff has one: the rows tell it
    /// which of them it is asked about.
    menu: Option<RowMenu>,
}

/// The diff's rows: a list the app scrolls up and down, inside a scroll
/// view the platform scrolls sideways when a line is longer than the pane.
fn list(diff: Memo<Option<Rc<Diff>>>, staging: Option<Store>) -> AnyElement {
    let count = move || diff.with(|diff| diff.as_ref().map_or(0, |diff| diff.lines.len()));
    // Both number columns are as wide as the longest number written out.
    let number_width = computed(move || {
        let most = diff.with(|diff| {
            diff.as_ref().map_or(0, |diff| {
                let numbers = diff.lines.iter().rev().take(64);
                numbers
                    .filter_map(|line| line.old.max(line.new))
                    .max()
                    .unwrap_or(0)
            })
        });
        let digits = most.to_string().len().max(NUMBER_MIN_DIGITS);
        digits as f32 * NUMBER_TEXT_SIZE * CHARACTER_ASPECT + 2.0 * NUMBER_PADDING
    });
    // The rows are as wide as the longest line, and at least the pane.
    let widest = computed(move || {
        diff.with(|diff| {
            diff.as_ref().map_or(0, |diff| {
                diff.lines
                    .iter()
                    .map(|line| columns(&line.text))
                    .max()
                    .unwrap_or(0)
            })
        })
    });
    let content_width = computed(move || {
        2.0 * number_width.get()
            + MARK_WIDTH
            + widest.get() as f32 * CODE_TEXT_SIZE * CHARACTER_ASPECT
            + CODE_PADDING
    });
    let viewport = signal(Size::new(px(0.0), px(0.0)));
    let side = computed(move || {
        let side = diff.with(|diff| diff.as_ref().and_then(|diff| diff.side));
        side.filter(|_| staging.is_some())
    });
    let sheet = Sheet {
        diff,
        scrolled: animated_value(0.0),
        number_width,
        staging,
        side,
        menu: staging.map(|_| RowMenu::new()),
    };

    let rows = element_ref();
    let scroll = RowScroll::new(rows, ROW, count);
    let list = scroll
        .drive(virtual_list(count, move |at| row(sheet, at)))
        .element_ref(&rows)
        .estimated_item_size(ROW)
        .label("Diff")
        .flex_1()
        .min_h(px(0.0));
    let body = view()
        .w(move || px(viewport.get().width.0.max(content_width.get())))
        .h(move || px(viewport.get().height.0))
        .flex_col()
        .child(list);
    let area = scroll
        .watch(view().flex_1().min_h(px(0.0)).min_w(px(0.0)))
        .relative()
        .test_id("diff-lines")
        .on_layout(move |bounds: &Bounds<Points>| viewport.set(bounds.size))
        .child(
            nsh_core::prelude::scroll()
                .horizontal()
                .absolute()
                .inset_0()
                .scroll_value(&sheet.scrolled)
                .child(body),
        )
        // Beside the rows, at the pane's edge whatever the sideways scroll.
        .child(scroll.scrollbar("Scroll the diff"));
    match (staging, sheet.menu) {
        (Some(store), Some(menu)) => menu
            .around(area, scroll, move |row| line_menu(sheet, store, row))
            .into_element(),
        _ => area.into_element(),
    }
}

/// What a press of the numbers does to a line: `Stage`, or `Unstage` for
/// the staged side.
fn verb(side: Option<Side>) -> &'static str {
    match side {
        Some(Side::Staged) => "Unstage",
        Some(Side::Unstaged) | None => "Stage",
    }
}

/// The rows of the menu about the line at `row` of a diff whose hunks and
/// lines can be staged apart: the line picked or staged (a changed one),
/// its hunk staged, and the line copied.
fn line_menu(sheet: Sheet, store: Store, row: usize) -> Vec<MenuRow> {
    let side = sheet.side.get();
    let staged_apart = side.is_some();
    let is_change = staged_apart
        && sheet
            .diff
            .with(|diff| diff.as_ref().is_some_and(|diff| diff.is_change(row)));
    let mut rows = Vec::new();
    if is_change {
        rows.push(ui::menu_row("Pick", move || store.pick_line(row, false)));
        rows.push(ui::group_start(ui::menu_row(
            format!("{} line", verb(side)),
            move || store.apply_line(row),
        )));
    }
    if staged_apart {
        rows.push(ui::menu_row(format!("{} hunk", verb(side)), move || {
            store.apply_hunk(row);
        }));
    }
    let copy = ui::menu_row("Copy line", move || {
        let line = sheet.diff.with_untracked(|diff| {
            let line = diff.as_ref()?.lines.get(row)?;
            Some(line.text.to_string())
        });
        if let Some(line) = line {
            drop(set_clipboard(line));
        }
    });
    rows.push(if staged_apart {
        ui::group_start(copy)
    } else {
        copy
    });
    rows
}

/// A cell of the list: it shows whichever line it is given, of whatever
/// kind, so every part of it follows the line: the numbers and the mark,
/// then the code. In a diff whose lines can be staged apart, the secondary
/// button opens the diff's menu about the line ([`line_menu`]).
///
/// A diff keeps three viewports of these made, so a row is as few views as
/// draw it: each number, the mark and a hunk's `Stage` are a text that is
/// its own cell, not a cell around a text.
fn row(sheet: Sheet, at: Position) -> View {
    let shown = computed(move || {
        sheet.diff.with(|diff| {
            diff.as_ref()
                .and_then(|diff| diff.lines.get(at.index()).cloned())
        })
    });
    let kind = move || shown.with(|line| line.as_ref().map(|line| line.kind));
    let is_hunk = move || kind() == Some(LineKind::Hunk);
    // What a press of the numbers does here, where it does anything: a
    // hunk's header stages the hunk, a changed line is picked.
    let stages_hunk = move || is_hunk() && sheet.side.get().is_some();
    let picks = move || {
        sheet.side.get().is_some() && matches!(kind(), Some(LineKind::Added | LineKind::Removed))
    };
    let picked = move || {
        sheet
            .staging
            .is_some_and(|store| store.picked.with(|picked| picked.contains(&at.index())))
    };
    // A number's column: the number at its far edge, and the column's line.
    // A hunk's header that stages the hunk has that cell in their place.
    let number = move |of: fn(&DiffLine) -> Option<u32>| {
        text(move || {
            shown.with(|line| {
                line.as_ref()
                    .and_then(of)
                    .map(|number| number.to_string())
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
        .text_color(move || {
            if picked() {
                theme::ACCENT.get()
            } else {
                theme::TEXT_FAINT.get()
            }
        })
        .style_when(stages_hunk, |style| style.hidden())
    };
    let mark = text(move || {
        match kind() {
            Some(LineKind::Added) => "+",
            Some(LineKind::Removed) => "−",
            _ => "",
        }
        .to_owned()
    })
    .w(px(MARK_WIDTH))
    .h_full()
    .flex_none()
    .text_center()
    .text_size(px(CODE_TEXT_SIZE))
    .line_height(LineHeight::Points(ROW))
    .text_color(move || match kind() {
        Some(LineKind::Removed) => theme::REMOVED.get(),
        _ => theme::ADDED.get(),
    })
    .style_when(stages_hunk, |style| style.hidden());
    // In a hunk's header the numbers' place is the cell that stages it.
    let hunk_action = text(move || verb(sheet.side.get()).to_owned())
        .w(move || px(2.0 * sheet.number_width.get() + MARK_WIDTH))
        .h_full()
        .flex_none()
        .border_r_1()
        .border_color(theme::BORDER)
        .text_center()
        .number_of_lines(1)
        .text_size(px(HUNK_TEXT_SIZE))
        .line_height(LineHeight::Points(ROW))
        .text_color(theme::TEXT)
        .style_when(move || !stages_hunk(), |style| style.hidden());
    // The numbers and the mark stay at the pane's left edge while the code
    // scrolls sideways under them, so their fill is opaque: the row's tint
    // laid over the background. Where they do something they are a cell
    // like any other: they fill under the pointer and when pressed.
    let pressable = move || stages_hunk() || picks();
    let gutter = view()
        .h_full()
        .flex_none()
        .flex_row()
        .bind_translate_x(&sheet.scrolled)
        .z_index(1)
        .bg(move || {
            if picked() {
                return theme::ACCENT.opacity(PICKED_TINT).over(theme::BACKGROUND);
            }
            match kind() {
                Some(LineKind::Added) => theme::ADDED.opacity(CHANGE_TINT).over(theme::BACKGROUND),
                Some(LineKind::Removed) => {
                    theme::REMOVED.opacity(CHANGE_TINT).over(theme::BACKGROUND)
                }
                Some(LineKind::Hunk) => theme::SURFACE.get(),
                _ => theme::BACKGROUND.get(),
            }
        })
        .role(AccessibilityRole::Button)
        .label(move || {
            let does = verb(sheet.side.get());
            if stages_hunk() {
                format!("{does} hunk")
            } else if picks() {
                let number =
                    shown.with(|line| line.as_ref().and_then(|line| line.new.or(line.old)));
                let which = if kind() == Some(LineKind::Added) {
                    "added"
                } else {
                    "removed"
                };
                format!(
                    "Pick {which} line {} to {}",
                    number.unwrap_or(0),
                    does.to_lowercase()
                )
            } else {
                String::new()
            }
        })
        .accessibility_state(move || AccessibilityState {
            selected: picked(),
            ..Default::default()
        })
        .disabled(move || !pressable())
        .transition_colors()
        // A hunk's header is a strip on the surface, a line is on the
        // background: each has the hover fill of what it lies on.
        .hover(move |style| {
            style.bg(move || {
                if is_hunk() {
                    theme::PANEL.get()
                } else {
                    theme::SURFACE.get()
                }
            })
        })
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .on_press(move |event: &PressEvent| {
            let Some(store) = sheet.staging else { return };
            if untracked(stages_hunk) {
                store.apply_hunk(at.index());
            } else if untracked(picks) {
                store.pick_line(at.index(), event.modifiers.shift);
            }
        })
        .child(hunk_action)
        .child(number(|line| line.old))
        .child(number(|line| line.new))
        .child(mark);
    let gutter = match sheet.menu {
        Some(menu) => menu.focus(gutter, at),
        None => gutter,
    };
    // The line's own text, not a copy of it: a row is given another line
    // at every step of a scroll.
    let code = text(move || {
        shown.with(|line| {
            let Some(line) = line.as_ref() else {
                return SharedString::default();
            };
            let fits =
                line.text.len() <= MOST_COLUMNS || line.text.chars().nth(MOST_COLUMNS).is_none();
            if fits {
                SharedString::from(line.text.clone())
            } else {
                let mut cut: String = line.text.chars().take(MOST_COLUMNS).collect();
                cut.push('…');
                SharedString::from(cut)
            }
        })
    })
    .flex_none()
    .pr(px(CODE_PADDING))
    .number_of_lines(1)
    .text_size(move || {
        px(if is_hunk() {
            HUNK_TEXT_SIZE
        } else {
            CODE_TEXT_SIZE
        })
    })
    .line_height(LineHeight::Points(ROW))
    .text_color(move || match kind() {
        Some(LineKind::Hunk) => theme::TEXT_MUTED.get(),
        Some(LineKind::Note) => theme::TEXT_FAINT.get(),
        _ => theme::TEXT.get(),
    });

    let row = view()
        .h(ROW)
        .w_full()
        .flex_row()
        .items_center()
        .overflow_hidden()
        .border_color(theme::BORDER)
        .bg(move || match kind() {
            Some(LineKind::Added) => theme::ADDED.opacity(CHANGE_TINT).get(),
            Some(LineKind::Removed) => theme::REMOVED.opacity(CHANGE_TINT).get(),
            Some(LineKind::Hunk) => theme::SURFACE.get(),
            _ => AdaptiveColor::TRANSPARENT,
        })
        // A hunk's header is a strip between the lines: its own bottom
        // line, and a top one where lines come before it, both inside the
        // row's height.
        .style_when(is_hunk, |style| style.border_b_1())
        .style_when(
            move || is_hunk() && at.index() > 0,
            |style| style.border_t_1(),
        )
        .child(gutter)
        .child(code);
    match sheet.menu {
        Some(menu) => menu.touch(row, at),
        None => row,
    }
}

#[cfg(test)]
mod tests {
    use super::columns;

    #[test]
    fn wide_characters_take_two_columns() {
        assert_eq!(columns("let x = 1;"), 10);
        assert_eq!(columns("日本語"), 6);
        assert_eq!(columns(""), 0);
    }
}
