//! The app's menus: a `PANEL` box with one line around it, of 30pt rows
//! that fill on hover as every cell does. NSH's own menu parts, styled
//! once here, bring the keyboard, type-ahead and the pointer placement of
//! a thing's own menu.

use nsh_base::{
    ContextMenuElement, ContextMenuEvents, MenuElement, MenuItemElement, OpenChangeReason,
    context_menu, menu, menu_item,
};
use nsh_core::{TouchEvent, TouchPhase, element::StyleRefinement, prelude::*};

use super::{CELL_PADDING, EDGE, RowScroll, TEXT_SIZE};
use crate::theme;

/// A menu row, and the menu's inset above and below its rows.
const ROW_HEIGHT: Points = px(30.0);
const MENU_PADDING_Y: Points = px(4.0);
const MENU_WIDTH: Points = px(180.0);
/// Clears the line under a bar's cell.
const MENU_OFFSET: Points = px(1.0);

/// A row of a menu, as [`menu_row`] makes it.
pub(crate) type MenuRow = MenuItemElement;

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

/// The menu about the rows of a long list ([`RowScroll`]'s): one for the
/// whole list, not one a row. A menu that is closed still holds everything
/// that opens and shows it, and a list keeps three viewports of rows made:
/// a menu each weighed more than the row it was about.
///
/// The list's area is the menu's subject, and the row it is about is the
/// one under the pointer (by where the rows are scrolled to), the one a
/// finger is held on, or, asked for without a pointer (the keyboard, a
/// screen reader), the one with the keyboard focus: that one opens at the
/// list's corner, where the pointer's opens at the pointer. Its rows are
/// made when it opens, for that row.
#[derive(Clone, Copy)]
pub(crate) struct RowMenu {
    /// The row the menu is about, and whether it shows.
    about: Signal<Option<usize>>,
    open: Signal<bool>,
    /// The row a finger last went down on, and the one that last took the
    /// keyboard focus, with what of it took it.
    held: Stored<Option<usize>>,
    focused: Stored<Option<(usize, ElementRef)>>,
}

impl RowMenu {
    pub(crate) fn new() -> Self {
        Self {
            about: signal(None),
            open: signal(false),
            held: stored(None),
            focused: stored(None),
        }
    }

    /// `face`, the whole of the row at `at`, which also takes its presses
    /// and the keyboard focus, as one the menu can be asked about.
    pub(crate) fn row<E: Interactive>(self, face: E, at: Position) -> E {
        self.focus(self.touch(face, at), at)
    }

    /// `face`, the whole of the row at `at`: a finger held anywhere on it
    /// asks about that row.
    pub(crate) fn touch<E: Interactive>(self, face: E, at: Position) -> E {
        face.on_touch(move |event: &TouchEvent| {
            // A held mouse button opens no menu: only a finger's hold does.
            let finger = event
                .points
                .first()
                .is_some_and(|point| point.pointer_type != PointerType::Mouse);
            if finger && event.phase == TouchPhase::Start {
                self.held.replace(Some(at.index()));
            }
        })
    }

    /// `stop`, the part of the row at `at` that takes the keyboard focus:
    /// a menu asked for without a pointer is about the row that has it,
    /// and gives the focus back to it.
    pub(crate) fn focus<E: Interactive>(self, stop: E, at: Position) -> E {
        let me = element_ref();
        stop.element_ref(&me).on_focus(move || {
            self.focused.replace(Some((at.index(), me)));
        })
    }

    /// The menu around `area`, which holds the rows `scroll` scrolls from
    /// its top edge down; `rows` makes the menu's rows for the row it is
    /// about. Asked for where there is no row, it does not open.
    pub(crate) fn around(
        self,
        area: View,
        scroll: RowScroll,
        rows: impl Fn(usize) -> Vec<MenuRow> + 'static,
    ) -> ContextMenuElement {
        let Self {
            about,
            open,
            held,
            focused,
        } = self;
        // The row the secondary button (or the keyboard) asked about: the
        // area hears where, then the menu asks to open.
        let asked = stored(None::<Option<usize>>);
        // What had the keyboard focus when the menu was asked for without
        // a pointer: the focus goes back there as the menu closes, not to
        // the list, which is no stop of it.
        let back = stored(None::<ElementRef>);
        let show = move |row: Option<usize>| {
            if let Some(row) = row {
                batch(|| {
                    about.set(Some(row));
                    open.set(true);
                });
            }
        };
        let area = area.on_context_menu(move |event: &ContextMenuEvent| {
            let stop = focused.get().filter(|_| event.pointer_type.is_none());
            let row = match event.pointer_type {
                Some(_) => scroll.row_at(event.position.y.0),
                None => stop.map(|(row, _)| row),
            };
            back.replace(stop.map(|(_, stop)| stop));
            asked.replace(Some(row));
            // Asked again while it shows, it moves without asking to open.
            if open.get_untracked() {
                match row {
                    Some(row) => about.set(Some(row)),
                    None => open.set(false),
                }
            }
        });
        context_menu()
            .open(move || Some(open.get()))
            .on_open_change(move |event: &ContextMenuEvents| {
                let ContextMenuEvents::OpenChange(next, reason) = event else {
                    return;
                };
                if !*next {
                    open.set(false);
                    // A press outside put the focus where it pressed, and
                    // Tab moves it on.
                    let stays = matches!(
                        reason,
                        OpenChangeReason::PressOutside | OpenChangeReason::Focus
                    );
                    if let Some(stop) = back.replace(None).filter(|_| !stays) {
                        stop.focus();
                    }
                } else if *reason == OpenChangeReason::LongPress {
                    show(held.get());
                } else {
                    show(asked.replace(None).flatten());
                }
            })
            .popup_style(panel)
            .trigger(area)
            .child(dynamic(move || about.get().map(&rows).unwrap_or_default()))
    }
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
