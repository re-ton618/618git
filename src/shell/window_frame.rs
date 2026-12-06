//! What a frameless window is resized by: its own edges.

use nsh_core::{desktop::ResizeEdge, prelude::*};

/// How far in from the window's edge a press resizes it.
const RESIZE_EDGE: Points = px(6.0);

/// Invisible strips along the window's sides and corners that resize it,
/// laid over the root.
pub(super) fn resize_edges() -> [View; 8] {
    use ResizeEdge::*;
    [
        Top,
        Bottom,
        Left,
        Right,
        TopLeft,
        TopRight,
        BottomLeft,
        BottomRight,
    ]
    .map(edge)
}

fn edge(edge: ResizeEdge) -> View {
    let zero = px(0.0);
    let strip = view().absolute().window_resize(edge);
    match edge {
        ResizeEdge::Top => strip.top(zero).left(zero).right(zero).h(RESIZE_EDGE),
        ResizeEdge::Bottom => strip.bottom(zero).left(zero).right(zero).h(RESIZE_EDGE),
        ResizeEdge::Left => strip.left(zero).top(zero).bottom(zero).w(RESIZE_EDGE),
        ResizeEdge::Right => strip.right(zero).top(zero).bottom(zero).w(RESIZE_EDGE),
        ResizeEdge::TopLeft => strip.top(zero).left(zero).w(RESIZE_EDGE).h(RESIZE_EDGE),
        ResizeEdge::TopRight => strip.top(zero).right(zero).w(RESIZE_EDGE).h(RESIZE_EDGE),
        ResizeEdge::BottomLeft => strip.bottom(zero).left(zero).w(RESIZE_EDGE).h(RESIZE_EDGE),
        ResizeEdge::BottomRight => strip.bottom(zero).right(zero).w(RESIZE_EDGE).h(RESIZE_EDGE),
    }
}
