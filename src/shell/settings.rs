//! The Settings panel, which the app bar's gear opens: the user's
//! preferences, which so far is the theme.

use nsh_base::SelectItem;
use nsh_core::prelude::*;

use crate::{
    theme::{self, ActiveTheme},
    ui::{self, Side, Tone},
};

const PANEL_WIDTH: Points = px(300.0);

/// The Settings panel, below the right end of `anchor`.
pub(super) fn panel(
    active: ActiveTheme,
    anchor: &ElementRef,
    on_close: impl Fn() + Clone + 'static,
) -> Overlay {
    let body = view()
        .test_id("settings")
        .flex_col()
        .child(theme_row(active));
    ui::floating_panel(anchor, Side::Right, PANEL_WIDTH, "Settings", on_close, body)
}

/// "Theme", then the previous theme button, a dropdown of every theme
/// showing the current one, and the next theme button. The buttons wrap
/// around at either end of the list.
fn theme_row(active: ActiveTheme) -> View {
    let items: Vec<SelectItem> = theme::all()
        .iter()
        .map(|theme| SelectItem::new(theme.id, theme.name.clone()))
        .collect();
    let picker = ui::dropdown(
        move || items.clone(),
        move || SharedString::from(active.get().id),
        move || active.get().name.clone(),
        move |id| active.select(id),
        "Theme",
    );
    ui::label_column_row("Theme")
        .child(step(active, -1, "‹", "Previous theme"))
        .child(picker)
        .child(step(active, 1, "›", "Next theme"))
}

/// A square button that switches `by` themes along the list.
fn step(active: ActiveTheme, by: isize, glyph: &'static str, label: &'static str) -> View {
    ui::button(glyph, Tone::Normal)
        .w(ui::ROW_HEIGHT)
        .flex_none()
        .justify_center()
        .border_l_1()
        .border_color(theme::BORDER)
        .label(label)
        .test_id(if by < 0 {
            "theme-previous"
        } else {
            "theme-next"
        })
        .on_press(move || active.step(by))
}
