//! The app's menus: a `PANEL` box with one line around it, of 30pt rows
//! that fill on hover as every cell does. NSH's own menu parts, styled
//! once here, bring the keyboard, type-ahead and the pointer placement of
//! a thing's own menu.

use nsh_base::{ContextMenuElement, MenuElement, MenuItemElement, context_menu, menu, menu_item};
use nsh_core::{element::StyleRefinement, prelude::*};

use super::{CELL_PADDING, EDGE, TEXT_SIZE};
use crate::theme;

/// A menu row, and the menu's inset above and below its rows.
const ROW_HEIGHT: Points = px(30.0);
const MENU_PADDING_Y: Points = px(4.0);
const MENU_WIDTH: Points = px(180.0);
/// Clears the line under a bar's cell.
const MENU_OFFSET: Points = px(1.0);

fn panel(style: StyleRefinement) -> StyleRefinement {
    style
        .min_w(MENU_WIDTH)
        .py(MENU_PADDING_Y)
        .bg(theme::PANEL)
        .border_1()
        .border_color(theme::BORDER)
}

/// A menu hanging from `trigger`, a cell of a bar; the caller gives it its
/// rows ([`menu_row`]).
pub(crate) fn bar_menu(trigger: impl IntoElement) -> MenuElement {
    menu()
        .offset(MENU_OFFSET)
        .popup_style(panel)
        .trigger(trigger)
}

/// The menu about `subject`, which the secondary button opens where the
/// pointer is; the caller gives it its rows ([`menu_row`]). Its first row
/// is what a plain press does.
pub(crate) fn subject_menu(subject: impl IntoElement) -> ContextMenuElement {
    context_menu().popup_style(panel).trigger(subject)
}

/// A row of a menu, which closes it and runs `on_select`.
pub(crate) fn menu_row(
    says: impl IntoReactive<SharedString>,
    on_select: impl Fn() + 'static,
) -> MenuItemElement {
    menu_item()
        .on_select(on_select)
        .h(ROW_HEIGHT)
        .flex_row()
        .items_center()
        .px(CELL_PADDING)
        .text_size(TEXT_SIZE)
        .text_color(theme::TEXT)
        .hover(|style| style.bg(theme::SURFACE))
        .focus_visible(|style| style.bg(theme::SURFACE))
        .active(|style| style.bg(theme::BORDER))
        .child(text(says).number_of_lines(1))
}

/// `row` as the first of a new group of a menu's rows: the line between
/// the groups is its top edge, as wide as the menu.
pub(crate) fn group_start(row: MenuItemElement) -> MenuItemElement {
    row.h(ROW_HEIGHT + EDGE)
        .border_t_1()
        .border_color(theme::BORDER)
}
