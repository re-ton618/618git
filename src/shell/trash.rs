//! What moving a remembered repository's folder to the Trash asks first,
//! below the repository's cell: the folder goes with everything in it,
//! uncommitted work and what was never pushed too.

use nsh_core::prelude::*;

use crate::{
    git::name_of,
    store::Store,
    theme,
    ui::{self, Side, Tone, Voice},
};

const PANEL_WIDTH: Points = px(320.0);

/// The question, below the left end of `anchor`.
pub(super) fn panel(
    store: Store,
    anchor: &ElementRef,
    on_close: impl Fn() + Clone + 'static,
) -> Overlay {
    let path = store.trashing.get_untracked().unwrap_or_default();
    let name = name_of(&path.replace('\\', "/")).to_owned();
    let said = format!(
        "Move {name} ({path}) to the Trash and remove it from 618git? Uncommitted changes and unpushed commits go with it."
    );
    let body = view()
        .test_id("confirm-trash")
        .w_full()
        .flex_col()
        .child(ui::strip(said, Voice::Waiting))
        .child(
            view()
                .h(ui::ROW_HEIGHT + ui::EDGE)
                .w_full()
                .flex_row()
                .border_t_1()
                .border_color(theme::BORDER)
                .child(
                    ui::button("Cancel", Tone::Normal)
                        .flex_1()
                        .justify_center()
                        .test_id("trash-cancel")
                        .on_press(move || store.answer_trash(false)),
                )
                .child(
                    ui::button("Move to Trash", Tone::Danger)
                        .flex_1()
                        .justify_center()
                        .border_l_1()
                        .border_color(theme::DANGER)
                        .label(format!("Move {name} to the Trash"))
                        .test_id("trash-confirm")
                        .on_press(move || store.answer_trash(true)),
                ),
        );
    ui::floating_panel(
        anchor,
        Side::Left,
        PANEL_WIDTH,
        "Move to Trash",
        on_close,
        body,
    )
}
