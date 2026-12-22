//! 618git: a Git client in the 618 style. One Rust UI, which `nsh run`,
//! `nsh package` and `cargo run` mount: `nsh.json`'s `"root"` names
//! [`App`].

pub mod app;
mod apps;
mod assets;
mod format;
mod git;
mod shell;
mod storage;
mod store;
mod theme;
mod ui;
mod updates;

use nsh_core::prelude::*;

/// The window's size the first time it opens; later it opens as it was
/// left.
const DEFAULT_SIZE: (f32, f32) = (1280.0, 800.0);

#[native_module("618git/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>().assets(assets!());
}

/// The app's root: the main window, which shows the shell.
#[component]
pub fn App() -> impl IntoElement {
    nsh_core::element::desktop::window()
        .id("main")
        .title(shell::TITLE)
        .default_size(size(px(DEFAULT_SIZE.0), px(DEFAULT_SIZE.1)))
        .restore_bounds(true)
        .content(shell::shell)
}
