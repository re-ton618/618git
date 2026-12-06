//! Movable floating panels: a title bar that drags the panel and closes
//! it, over flush rows, hanging below the cell that opened it.

use nsh_core::prelude::*;

use super::EDGE;
use crate::theme;

/// The title bar, and its × cell.
const TITLE_BAR_HEIGHT: Points = px(40.0);
const CLOSE_WIDTH: Points = px(40.0);
const TITLE_TEXT_SIZE: Points = px(12.0);
const TITLE_INSET: Points = px(10.0);
/// How far in from its anchor's side edge a panel opens, and the least it
/// keeps from the window's.
const INSET: f32 = 8.0;

/// Where a floating panel is in the window and the drag moving it.
///
/// Made when the panel is shown, so every opening starts back at its anchor.
/// The overlay itself is moved (its `left`/`top`), not transformed: NSH
/// hit-tests an overlay where it is laid out, so a translated panel would
/// stop taking presses, and further drags, once it left its first spot.
#[derive(Clone, Copy)]
struct PanelDrag {
    /// The panel's top left corner in the window; `None` until the anchor
    /// has been measured.
    origin: Signal<Option<Point<Points>>>,
    /// The origin and pointer position when the current drag began.
    start: Signal<Option<(Point<Points>, Point<Points>)>>,
}

impl PanelDrag {
    fn new() -> Self {
        Self {
            origin: signal(None),
            start: signal(None),
        }
    }

    /// Places the panel below `anchor`, lined up with its `side` edge, once
    /// the anchor is laid out.
    fn open(self, anchor: ElementRef, side: Side, width: Points) {
        spawn(async move {
            let window = window();
            let origin = anchor.measure().await.map(|at| {
                let x = match side {
                    Side::Left => at.page.x.0 + INSET,
                    Side::Right => at.page.x.0 + at.frame.size.width.0 - INSET - width.0,
                };
                // Kept inside the window: an anchor near its right edge
                // would push a left-aligned panel past it.
                let x = x.min(window.width.0 - width.0 - INSET).max(INSET);
                point(px(x), px(at.page.y.0 + at.frame.size.height.0))
            });
            self.origin
                .set(Some(origin.unwrap_or(point(px(INSET), px(INSET)))));
        });
    }

    /// Makes `handle` move the panel. The pointer is kept inside the window,
    /// so the part of the panel being held never leaves it and the panel can
    /// always be dragged back.
    fn handle(self, handle: View) -> View {
        handle
            .cursor(Cursor::Move)
            .claim_touches(TouchClaim::on_start())
            .keep_touches(true)
            .on_responder_grant(move |event: &ResponderEvent| {
                if let Some(origin) = self.origin.get_untracked() {
                    self.start.set(Some((origin, event.page)));
                }
            })
            .on_responder_move(move |event: &ResponderEvent| {
                let Some((origin, from)) = self.start.get_untracked() else {
                    return;
                };
                let window = window();
                let to = point(
                    px(event.page.x.0.clamp(0.0, window.width.0)),
                    px(event.page.y.0.clamp(0.0, window.height.0)),
                );
                self.origin.set(Some(point(
                    px(origin.x.0 + to.x.0 - from.x.0),
                    px(origin.y.0 + to.y.0 - from.y.0),
                )));
            })
            .on_responder_release(move |_: &ResponderEvent| self.start.set(None))
            .on_responder_terminate(move |_: &ResponderEvent| self.start.set(None))
    }

    fn x(self) -> Points {
        self.origin.get().map_or(px(0.0), |origin| origin.x)
    }

    fn y(self) -> Points {
        self.origin.get().map_or(px(0.0), |origin| origin.y)
    }

    /// Hidden until it is placed, so it never flashes at the corner.
    fn placed(self) -> bool {
        self.origin.get().is_some()
    }
}

/// Which edge of its anchor a [`floating_panel`] opens against.
#[derive(Clone, Copy)]
pub(crate) enum Side {
    Left,
    Right,
}

/// A movable floating panel (Settings, the branches): a title bar that
/// drags it and closes it, above `body`, `width` wide. It opens below
/// `anchor`, lined up with its `side` edge.
///
/// It is an [`overlay`], which is what makes its controls take presses: an
/// absolutely positioned child that hangs outside its parent is drawn and
/// hit-tested in its parent's slot, so whatever comes later in the tree
/// takes its clicks. The overlay lifts it into the window's top layer.
/// Escape and its × call `on_close`; leaving the overlay out of the view is
/// the caller's job. A press outside leaves it open: the dropdowns in it
/// open outside its box.
pub(crate) fn floating_panel(
    anchor: &ElementRef,
    side: Side,
    width: Points,
    title: &'static str,
    on_close: impl Fn() + Clone + 'static,
    body: impl IntoElement,
) -> Overlay {
    let drag = PanelDrag::new();

    // Everything left of the × grabs the panel.
    let grab = view()
        .h_full()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .pl(TITLE_INSET)
        .label(format!("Move {title}"))
        .child(text(title).pointer_events(PointerEvents::None));

    let close = view()
        .h_full()
        .w(CLOSE_WIDTH)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .border_l_1()
        .border_color(theme::BORDER)
        .text_color(theme::TEXT_FAINT)
        .role(AccessibilityRole::Button)
        .label(format!("Close {title}"))
        .test_id("panel-close")
        .hover(|style| style.bg(theme::SURFACE).text_color(theme::TEXT))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(EDGE).outline_color(theme::ACCENT))
        .on_press({
            let on_close = on_close.clone();
            move || on_close()
        })
        .child(text("×"));

    let header = view()
        .h(TITLE_BAR_HEIGHT)
        .flex_none()
        .flex()
        .items_center()
        .bg(theme::BACKGROUND)
        .border_b_1()
        .border_color(theme::BORDER)
        .font_weight(FontWeight::BOLD)
        .text_size(TITLE_TEXT_SIZE)
        .child(drag.handle(grab))
        .child(close);

    let panel = view()
        .label(title)
        .w(width)
        .flex_col()
        .border_1()
        .border_color(theme::BORDER)
        .bg(theme::PANEL)
        .text_color(theme::TEXT)
        .child(header)
        .child(body);

    drag.open(*anchor, side, width);
    // Without an anchor an overlay is a `position: fixed` box of the window.
    overlay()
        .left(move || drag.x())
        .top(move || drag.y())
        .opacity(move || if drag.placed() { 1.0_f32 } else { 0.0 })
        .on_cancel(on_close)
        .child(panel)
}
