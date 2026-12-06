//! The Remote panel, which the app bar's sync cell opens while the
//! repository has no remote: its name and its URL, and the cell that adds
//! it.

use nsh_core::prelude::*;

use crate::{
    store::Store,
    theme,
    ui::{self, Side, Tone},
};

const PANEL_WIDTH: Points = px(400.0);
/// The trailing `Add` cell.
const ACTION_WIDTH: Points = px(60.0);
/// What a first remote is called.
const DEFAULT_NAME: &str = "origin";

/// The Remote panel, below the left end of `anchor`.
pub(super) fn panel(
    store: Store,
    anchor: &ElementRef,
    on_close: impl Fn() + Clone + 'static,
) -> Overlay {
    let name = signal(DEFAULT_NAME.to_owned());
    let url = signal(String::new());
    let missing = move || {
        store.waiting()
            || name.with(|name| name.trim().is_empty())
            || url.with(|url| url.trim().is_empty())
    };
    let add = {
        let on_close = on_close.clone();
        move || {
            if untracked(missing) {
                return;
            }
            store.add_remote(
                &name.get_untracked(),
                &url.get_untracked(),
                on_close.clone(),
            );
        }
    };
    let field = |value: Signal<String>| {
        ui::text_field(value)
            .flex_1()
            .border_l_1()
            .border_color(theme::BORDER)
    };
    let body = view()
        .test_id("remote")
        .flex_col()
        .child(
            ui::label_column_row("Name").child(
                field(name)
                    .placeholder("origin")
                    .label("Remote name")
                    .test_id("remote-name"),
            ),
        )
        .child(
            ui::label_column_row("URL")
                .h(ui::ROW_HEIGHT + ui::EDGE)
                .border_t_1()
                .border_color(theme::BORDER)
                .child(
                    field(url)
                        .placeholder("https://… or git@…")
                        .label("Remote URL")
                        .test_id("remote-url")
                        .auto_focus(true)
                        .on_submit({
                            let add = add.clone();
                            move |_: &str| add()
                        }),
                )
                .child(
                    ui::button("Add", Tone::Accent)
                        .w(ACTION_WIDTH)
                        .flex_none()
                        .justify_center()
                        .border_l_1()
                        .border_color(theme::BORDER)
                        .label("Add the remote")
                        .test_id("remote-add")
                        .disabled(missing)
                        .on_press(add),
                ),
        );
    ui::floating_panel(anchor, Side::Left, PANEL_WIDTH, "Remote", on_close, body)
}
