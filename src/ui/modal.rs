//! The modal: a panel in the middle of the window, over all of it. Only
//! what the app has to say at large takes it (a new version); what a cell
//! asks opens under the cell ([`super::panel`]).

use nsh_base::dialog;
use nsh_core::prelude::*;

use super::{EDGE, TEXT_SIZE};
use crate::theme;

/// The least the panel leaves of the window around it.
const INSET: Points = px(16.0);

/// `body` on a panel at most `width` wide, named `label`, over the window
/// dimmed. Escape and a press outside call `on_cancel`; leaving the modal
/// out of the view is the caller's job.
pub(crate) fn modal(
    label: &'static str,
    width: Points,
    on_cancel: impl Fn() + Clone + 'static,
    body: impl IntoElement,
) -> impl IntoElement {
    let backdrop = view()
        .absolute()
        .top(px(0.0))
        .bottom(px(0.0))
        .left(px(0.0))
        .right(px(0.0))
        .bg(theme::BACKDROP)
        .role(AccessibilityRole::Button)
        .label("Close")
        .test_id("modal-backdrop")
        .focus_visible(|style| style.outline(EDGE).outline_color(theme::ACCENT))
        .on_press({
            let on_cancel = on_cancel.clone();
            move || on_cancel()
        });
    let panel = view()
        .w_full()
        .max_w(width)
        .flex_col()
        .bg(theme::PANEL)
        .border_1()
        .border_color(theme::BORDER)
        .text_size(TEXT_SIZE)
        .text_color(theme::TEXT)
        .child(body);
    dialog()
        .animation(ModalAnimation::Fade)
        .label(label)
        .on_cancel(on_cancel)
        .child(
            view()
                .size_full()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p(INSET)
                .child(backdrop)
                .child(panel),
        )
}
