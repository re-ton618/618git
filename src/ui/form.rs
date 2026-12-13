//! Settings rows and their controls: a row with a name column, the
//! dropdown that fills the rest of one, and the check mark of a check line.

use nsh_base::{SelectItem, select};
use nsh_core::{Checked, prelude::*};

use super::{CELL_PADDING, ROW_HEIGHT, TEXT_SIZE};
use crate::theme;

/// The name column of a [`label_column_row`].
const LABEL_COLUMN_WIDTH: Points = px(78.0);
/// A row of a dropdown's list, the list's inset, and its most height.
const ITEM_HEIGHT: Points = px(30.0);
const LIST_PADDING_Y: Points = px(4.0);
const LIST_MAX_HEIGHT: Points = px(320.0);
/// The mark of a check line, its `✓`, and the square in a partly checked
/// one.
const MARK_SIZE: Points = px(12.0);
const MARK_TEXT_SIZE: Points = px(9.0);
const MARK_PART_SIZE: Points = px(6.0);
/// The fill of the chosen cell of a choice: a tint of the accent.
const CHOSEN_TINT: f32 = 0.10;
/// The room between a dropdown's value and its `▾`.
const TRIGGER_GAP: Points = px(6.0);

/// A settings row with its name in a fixed 78pt column, muted, and the
/// cells the caller adds right after it, each with its left edge, filling
/// the rest.
pub(crate) fn label_column_row(name: &'static str) -> View {
    view()
        .h(ROW_HEIGHT)
        .w_full()
        .flex_row()
        .items_center()
        .text_size(TEXT_SIZE)
        .child(
            view()
                .w(LABEL_COLUMN_WIDTH)
                .flex_none()
                .px(CELL_PADDING)
                .text_color(theme::TEXT_MUTED)
                .child(text(name).number_of_lines(1)),
        )
}

/// A dropdown filling the rest of a [`label_column_row`]: it shows `shown`,
/// lists `items` (as they are while it is open), marks the one whose id is
/// `value`, and calls `on_pick` with a picked id.
pub(crate) fn dropdown(
    items: impl Fn() -> Vec<SelectItem> + 'static,
    value: impl Fn() -> SharedString + 'static,
    shown: impl Fn() -> String + 'static,
    on_pick: impl Fn(&str) + 'static,
    label: &'static str,
) -> impl IntoElement {
    let trigger = view()
        .size_full()
        .flex()
        .items_center()
        .gap(TRIGGER_GAP)
        .px(CELL_PADDING)
        .text_color(theme::TEXT)
        .hover(|style| style.bg(theme::SURFACE))
        .active(|style| style.bg(theme::BORDER))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(text(shown).number_of_lines(1)),
        )
        .child(text("▾").text_color(theme::TEXT_FAINT));
    select_from(items, value, on_pick, label, trigger)
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .border_l_1()
        .border_color(theme::BORDER)
}

/// The select every dropdown is: `trigger` opens the list of `items`, the
/// one whose id is `value` marked, and a pick calls `on_pick`. Styled once
/// here, so every list in the app looks alike.
pub(crate) fn select_from(
    items: impl Fn() -> Vec<SelectItem> + 'static,
    value: impl Fn() -> SharedString + 'static,
    on_pick: impl Fn(&str) + 'static,
    label: &'static str,
    trigger: View,
) -> impl Styled + IntoElement {
    select()
        .items(items)
        .value(value)
        .on_change(move |id: &Option<SharedString>| {
            if let Some(id) = id {
                on_pick(id);
            }
        })
        .accessibility_label(label)
        .trigger(trigger)
        .popup_style(|style| {
            style
                .py(LIST_PADDING_Y)
                .max_h(LIST_MAX_HEIGHT)
                .bg(theme::PANEL)
                .border_1()
                .border_color(theme::BORDER)
                .text_color(theme::TEXT)
                .text_size(TEXT_SIZE)
        })
        .item_style(|style| style.h(ITEM_HEIGHT).px(CELL_PADDING).flex().items_center())
        // The rows' states are classes; every role is a Tailwind color.
        .item_class("focus:bg-surface selected:text-accent")
}

/// One cell of a choice of two or three, which is a row of them side by
/// side, each as wide as the others: the chosen one in the accent on a tint
/// of it. The caller gives it its width (or `flex_1`), its edge, the hover
/// fill of the bar it is in, its `test_id` and its `on_press`.
pub(crate) fn segment(says: &'static str, chosen: impl Fn() -> bool + Copy + 'static) -> View {
    view()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .px(CELL_PADDING)
        .text_size(TEXT_SIZE)
        .text_color(move || {
            if chosen() {
                theme::ACCENT.get()
            } else {
                theme::TEXT_MUTED.get()
            }
        })
        .style_when(chosen, |style| style.bg(theme::ACCENT.opacity(CHOSEN_TINT)))
        .role(AccessibilityRole::Button)
        .label(says)
        .accessibility_state(move || AccessibilityState {
            selected: chosen(),
            ..Default::default()
        })
        .transition_colors()
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(super::EDGE).outline_color(theme::ACCENT))
        .disabled_style(|style| style.opacity(0.5))
        .child(text(says).number_of_lines(1))
}

/// How much of what a check line stands for is checked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mark {
    Unchecked,
    /// Some of it.
    Partly,
    Checked,
}

impl Mark {
    /// What assistive tech is told.
    pub(crate) fn checked(self) -> Checked {
        match self {
            Self::Unchecked => Checked::False,
            Self::Partly => Checked::Mixed,
            Self::Checked => Checked::True,
        }
    }
}

/// The 12pt mark of a check line: filled with the accent around a `✓`
/// while checked, outlined in it around a small square while partly so,
/// and a faint outline on the background otherwise.
pub(crate) fn check_mark(mark: impl Fn() -> Mark + Copy + 'static) -> View {
    view()
        .size(MARK_SIZE)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(move || match mark() {
            Mark::Unchecked => theme::TEXT_FAINT.get(),
            Mark::Partly | Mark::Checked => theme::ACCENT.get(),
        })
        .bg(move || match mark() {
            Mark::Unchecked | Mark::Partly => theme::BACKGROUND.get(),
            Mark::Checked => theme::ACCENT.get(),
        })
        .text_size(MARK_TEXT_SIZE)
        .font_weight(FontWeight::BOLD)
        .text_color(theme::BACKGROUND)
        .child(text(move || {
            if mark() == Mark::Checked { "✓" } else { "" }.to_owned()
        }))
        .child(
            view()
                .size(MARK_PART_SIZE)
                .bg(theme::ACCENT)
                .style_when(move || mark() != Mark::Partly, |style| style.hidden()),
        )
}
