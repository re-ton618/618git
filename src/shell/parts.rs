//! The pieces the shell's views share: a region and its header, a file's
//! name cell and the tag that says how it changed.

use nsh_core::prelude::*;

use crate::{
    git::ChangeKind,
    theme::{self, Role},
    ui,
};

/// A header's title: inset 12.
const TITLE_PADDING: Points = px(12.0);
/// A line's inset, and the room between a file's name and its folder.
const LINE_PADDING: Points = px(10.0);
const NAME_GAP: Points = px(8.0);
/// A file's folder beside its name: a note.
const FOLDER_TEXT_SIZE: Points = px(10.0);

/// A top-level region: a box on the background with one line around it,
/// which holds a [`header`] over its body.
pub(super) fn region() -> View {
    view()
        .h_full()
        .flex_col()
        .bg(theme::BACKGROUND)
        .border_1()
        .border_color(theme::BORDER)
}

/// A region's header: a 32pt row of cells on the surface, and its bottom
/// line.
pub(super) fn header() -> View {
    view()
        .h(ui::HEADER_HEIGHT + ui::EDGE)
        .w_full()
        .flex_none()
        .flex_row()
        .bg(theme::SURFACE)
        .border_b_1()
        .border_color(theme::BORDER)
}

/// The title of a region without tabs: the header's first cell, which
/// takes the room its trailing cells leave and is cut to fit, the whole of
/// it in its tooltip.
pub(super) fn header_title(says: impl Fn() -> String + Copy + 'static) -> View {
    view()
        .h_full()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .px(TITLE_PADDING)
        .text_color(theme::TEXT_MUTED)
        .tooltip(ui::hint(says))
        .child(text(says).flex_1().min_w(px(0.0)).truncate())
}

/// A fitted trailing cell of a header that shows a figure in `role`, with
/// its left edge.
pub(super) fn header_figure(says: impl Fn() -> String + 'static, role: Role) -> View {
    view()
        .h_full()
        .flex_none()
        .flex()
        .items_center()
        .px(LINE_PADDING)
        .border_l_1()
        .border_color(theme::BORDER)
        .text_color(role)
        .child(text(says).tabular_nums().number_of_lines(1))
}

/// The color that says how a file changed.
pub(super) fn kind_role(kind: ChangeKind) -> Role {
    match kind {
        ChangeKind::Added | ChangeKind::Untracked => theme::ADDED,
        ChangeKind::Modified | ChangeKind::Renamed => theme::MODIFIED,
        ChangeKind::Deleted => theme::REMOVED,
        ChangeKind::Conflicted => theme::DANGER,
    }
}

/// The tag cell of a file's line: a square cell with its left edge, the
/// letter of how the file changed in the color of it.
pub(super) fn kind_cell(kind: impl Fn() -> Option<ChangeKind> + Copy + 'static) -> View {
    view()
        .h_full()
        .w(ui::LINE_HEIGHT)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .border_l_1()
        .border_color(theme::BORDER)
        .text_color(move || kind().map_or(AdaptiveColor::TRANSPARENT, |kind| kind_role(kind).get()))
        .child(ui::tag(move || {
            kind().map_or("", ChangeKind::letter).to_owned()
        }))
}

/// The flexible cell of a file's line: its name, then the folders it is
/// in as a muted note that is cut first. `chosen` puts the name in the
/// accent. The whole path is its tooltip.
pub(super) fn path_cell(
    path: impl Fn() -> String + Copy + 'static,
    chosen: impl Fn() -> bool + Copy + 'static,
) -> View {
    let name = move || crate::git::name_of(&path()).to_owned();
    let folder = move || crate::git::folder_of(&path()).to_owned();
    view()
        .h_full()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(NAME_GAP)
        .px(LINE_PADDING)
        .overflow_hidden()
        .tooltip(ui::hint(path))
        .child(
            text(name)
                .flex_none()
                .number_of_lines(1)
                .text_color(move || {
                    if chosen() {
                        theme::ACCENT.get()
                    } else {
                        theme::TEXT.get()
                    }
                }),
        )
        .child(
            text(folder)
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(FOLDER_TEXT_SIZE)
                .text_color(theme::TEXT_MUTED),
        )
}
