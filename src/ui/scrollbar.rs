//! The app's scroll bar on every scroll view the platform scrolls, in place
//! of its indicator: a block along the view's edge with its line, on the
//! surface, and in it a square thumb the color of muted text. It comes in
//! while the view scrolls or the pointer is on it and fades soon after it
//! rests, so it never sits over what it scrolls. The long lists' bar, which
//! the app drives, is its twin ([`super::row_scroll`]) and gives it its
//! sizes and its times.

use nsh_base::{ScrollbarLook, ScrollbarMode, ScrollbarTheme, set_scrollbar_theme};
use nsh_core::prelude::*;

use super::row_scroll::{BAR_WIDTH, ENTER_MS, EXIT_MS, IDLE, MIN_THUMB};

/// The bar itself: a column (or a row, sideways) of the surface with the
/// line that sets it off from what it scrolls; the roles are Tailwind
/// colors.
const BAR_CLASS: &str = "bg-surface border-border";
/// The thumb, at rest and while the pointer is on it; the roles are
/// Tailwind colors.
const THUMB_CLASS: &str = "bg-text-muted/35 group-hover:bg-text-muted/70 transition-colors";

/// Draws every scroll view's bar as the app's: a block along its right
/// edge (vertical) or its bottom edge (sideways), over what it scrolls,
/// shown also while the pointer is on it. Once, before the views are
/// drawn.
pub(crate) fn use_app_scrollbars() {
    set_scrollbar_theme(Some(app_scrollbar()));
}

fn app_scrollbar() -> ScrollbarTheme {
    // Where the bar is, how thick, and the side its line is on.
    let width = BAR_WIDTH.0;
    let look = |place: String| {
        let mut look = ScrollbarLook::default();
        look.class = Some(SharedString::from(format!("{place} {BAR_CLASS}")));
        look.thumb_class = Some(SharedString::from(THUMB_CLASS));
        look
    };

    let mut theme = ScrollbarTheme::default();
    theme.mode = ScrollbarMode::Hover;
    theme.motion.idle = IDLE.as_secs_f64() * 1000.0;
    theme.motion.enter = f64::from(ENTER_MS);
    theme.motion.exit = f64::from(EXIT_MS);
    theme.min_thumb_length = px(MIN_THUMB);
    theme.vertical = Some(look(format!(
        "absolute inset-y-0 right-0 w-[{width}px] border-l"
    )));
    theme.horizontal = Some(look(format!(
        "absolute inset-x-0 bottom-0 h-[{width}px] border-t"
    )));
    theme
}
