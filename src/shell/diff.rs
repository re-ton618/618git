//! A diff, drawn: its lines in a virtual list, each with its number in the
//! old and in the new file, added lines on a tint of their color and
//! removed ones on theirs. A hunk's header is a strip across the list.
//! Long lines wrap, so nothing is out of sight sideways.

use std::rc::Rc;

use nsh_core::{LineHeight, prelude::*};

use crate::{
    git::{Diff, DiffLine, LineKind},
    store::DiffState,
    theme,
    ui::{self, Voice},
};

/// A line of code: its text, and the height of a line of it.
const CODE_TEXT_SIZE: Points = px(11.0);
const CODE_LINE_HEIGHT: Points = px(18.0);
/// A line number, and the inset of its column.
const NUMBER_TEXT_SIZE: f32 = 10.0;
const NUMBER_PADDING: f32 = 6.0;
/// The fewest digits a number column has room for.
const NUMBER_MIN_DIGITS: usize = 3;
/// The column of `+` and `−`.
const MARK_WIDTH: Points = px(18.0);
/// The code's inset at its far edge.
const CODE_PADDING: Points = px(10.0);
/// A hunk's header: a strip.
const HUNK_HEIGHT: Points = px(26.0);
const HUNK_TEXT_SIZE: Points = px(10.0);
/// The fill of a changed line: 10% of its color.
const CHANGE_TINT: f32 = 0.10;
/// A character is 0.6 of its text size wide.
const CHARACTER_ASPECT: f32 = 0.6;

/// The diff `state` holds, or what there is to say instead of it
/// (`nothing` while nothing is selected). `key` names what the diff is of:
/// when it changes, the list starts again at its top.
pub(super) fn pane(
    state: impl Fn() -> DiffState + Copy + 'static,
    key: impl Fn() -> Option<String> + 'static,
    nothing: &'static str,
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
        untracked(|| list(diff))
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

fn list(diff: Memo<Option<Rc<Diff>>>) -> VirtualList {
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
        px(digits as f32 * NUMBER_TEXT_SIZE * CHARACTER_ASPECT + 2.0 * NUMBER_PADDING)
    });
    virtual_list(count, move |at| line(diff, number_width, at))
        .estimated_item_size(CODE_LINE_HEIGHT)
        .flex_1()
        .min_h(px(0.0))
}

/// A cell of the list: it shows whichever line it is given, of whatever
/// kind, so every part of it follows the line.
fn line(diff: Memo<Option<Rc<Diff>>>, number_width: Memo<Points>, at: Position) -> View {
    let shown = computed(move || {
        diff.with(|diff| {
            diff.as_ref()
                .and_then(|diff| diff.lines.get(at.index()).cloned())
        })
    });
    let kind = move || shown.with(|line| line.as_ref().map(|line| line.kind));
    let is_hunk = move || kind() == Some(LineKind::Hunk);
    let number = move |of: fn(&DiffLine) -> Option<u32>| {
        let written = move || {
            shown.with(|line| {
                line.as_ref()
                    .and_then(of)
                    .map(|number| number.to_string())
                    .unwrap_or_default()
            })
        };
        view()
            .w(move || number_width.get())
            .flex_none()
            .flex_row()
            .justify_end()
            .px(px(NUMBER_PADDING))
            .border_r_1()
            .border_color(theme::BORDER)
            .child(
                text(written)
                    .tabular_nums()
                    .number_of_lines(1)
                    .text_size(px(NUMBER_TEXT_SIZE))
                    .line_height(LineHeight::Points(CODE_LINE_HEIGHT))
                    .text_color(theme::TEXT_FAINT),
            )
    };
    let mark = view()
        .w(MARK_WIDTH)
        .flex_none()
        .flex_row()
        .justify_center()
        .child(
            text(move || {
                match kind() {
                    Some(LineKind::Added) => "+",
                    Some(LineKind::Removed) => "−",
                    _ => "",
                }
                .to_owned()
            })
            .text_size(CODE_TEXT_SIZE)
            .line_height(LineHeight::Points(CODE_LINE_HEIGHT))
            .text_color(move || match kind() {
                Some(LineKind::Removed) => theme::REMOVED.get(),
                _ => theme::ADDED.get(),
            }),
        );
    let code = view().flex_1().min_w(px(0.0)).pr(CODE_PADDING).child(
        text(move || {
            shown.with(|line| {
                line.as_ref()
                    .map(|line| line.text.clone())
                    .unwrap_or_default()
            })
        })
        .text_size(move || {
            if is_hunk() {
                HUNK_TEXT_SIZE
            } else {
                CODE_TEXT_SIZE
            }
        })
        .line_height(LineHeight::Points(CODE_LINE_HEIGHT))
        .text_color(move || match kind() {
            Some(LineKind::Hunk) => theme::TEXT_MUTED.get(),
            Some(LineKind::Note) => theme::TEXT_FAINT.get(),
            _ => theme::TEXT.get(),
        }),
    );

    view()
        .w_full()
        .min_h(CODE_LINE_HEIGHT)
        .flex_row()
        .border_color(theme::BORDER)
        .bg(move || match kind() {
            Some(LineKind::Added) => theme::ADDED.opacity(CHANGE_TINT).get(),
            Some(LineKind::Removed) => theme::REMOVED.opacity(CHANGE_TINT).get(),
            Some(LineKind::Hunk) => theme::SURFACE.get(),
            _ => AdaptiveColor::TRANSPARENT,
        })
        // A hunk's header is a strip between the lines: its own bottom
        // line, and a top one where lines come before it.
        .style_when(is_hunk, |style| {
            style.min_h(HUNK_HEIGHT).items_center().border_b_1()
        })
        .style_when(
            move || is_hunk() && at.index() > 0,
            |style| style.border_t_1(),
        )
        .child(number(|line| line.old))
        .child(number(|line| line.new))
        .child(mark)
        .child(code)
}
