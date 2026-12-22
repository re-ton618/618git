//! The app's window: the app bar over the workspace of the open
//! repository, or over the entry form while none is open.
//!
//! ```text
//! ┌─────────┬──────────────┬──────────┬────────────┬─────────────┬───┬───┬───┬───┐
//! │ 618GIT  │ ▢ repository │ ⑂ branch │ ↓ Pull  2  │  (spacer)   │ ⚙ │ ─ │ □ │ × │  40, SURFACE
//! └─────────┴──────────────┴──────────┴────────────┴─────────────┴───┴───┴───┴───┘
//!   8
//! ┌─────────┬─────────┬─────────┬───┐  ┌────────────────────────────┬─────┬─────┐
//! │ Changes │ History │ Stashes │ ↻ │  │ src/main.rs                │ +12 │ −3  │  32, SURFACE
//! ├─────────┴─────────┴─────────┴───┤  ├────────────────────────────┴─────┴─────┤
//! │ the changed files               │8 │ the diff of the selected file          │
//! │ … the commit form               │  │                                        │
//! └─────────────────────────────────┘  └────────────────────────────────────────┘
//! ```

mod app_bar;
mod blame;
mod branches;
mod changes;
mod code;
mod content;
mod diff;
mod folder;
mod history;
mod parts;
mod remote;
mod settings;
mod sidebar;
mod stashes;
#[cfg(test)]
mod tests;
mod trash;
mod welcome;
mod window_frame;

use app_bar::Chrome;
use nsh_core::{
    desktop::{TitleBarOptions, WindowAttributes, WindowFrameStyle},
    element::desktop::current_window,
    prelude::*,
};

use crate::{
    store::{Store, Tab},
    theme, ui,
};

/// What the window is called.
pub(crate) const TITLE: &str = "618git";
/// The least the window gets: the sidebar, and room for a diff beside it.
const MIN_WINDOW_SIZE: (f32, f32) = (720.0, 480.0);
/// The default text of the app.
const TEXT_SIZE: Points = px(11.0);

/// The app's root view.
pub(crate) fn shell() -> impl IntoElement {
    // Before any scroll view is drawn.
    ui::use_app_scrollbars();
    // Before anything that renders: making it draws the app in its saved
    // theme. Every view is handed it.
    let store = Store::new();

    // On Windows the app bar is the title bar: the window drops the
    // system's frame and the bar draws minimize, maximize and close. On
    // macOS it is too, drawn around the system's traffic lights over a
    // hidden title bar; the system resizes the window. Linux keeps the
    // system's title bar.
    let chrome = Chrome::of(os());
    let main_window = current_window();
    let mut attributes = WindowAttributes::default();
    attributes.title = Some(TITLE.to_owned());
    attributes.min_size = Some(Some(size(px(MIN_WINDOW_SIZE.0), px(MIN_WINDOW_SIZE.1))));
    match chrome {
        Chrome::Drawn => attributes.frame = Some(WindowFrameStyle::None),
        Chrome::TrafficLights => attributes.title_bar = Some(app_bar::traffic_lights_title_bar()),
        Chrome::System => attributes.title_bar = Some(TitleBarOptions::default()),
    }
    main_window.set(attributes);

    // Coming back to the window is when the files have changed under it
    // (an editor saved, a terminal committed): read the repository again.
    let focused = computed(move || main_window.state().is_some_and(|state| state.focused));
    effect(move || {
        if focused.get() {
            untracked(|| store.look_again());
        }
    });

    on_key("f5", move |_| store.refresh());
    on_key("mod+o", move |_| store.choose_folder());
    on_key("mod+1", move |_| store.show(Tab::Changes));
    on_key("mod+2", move |_| store.show(Tab::History));
    on_key("mod+3", move |_| store.show(Tab::Stashes));
    on_key("mod+enter", move |_| store.commit());

    // Each repository gets a workspace of its own: opening another starts
    // its lists at their tops.
    let open = computed(move || {
        store
            .repo
            .with(|repo| repo.as_ref().map(|repo| repo.root().to_owned()))
    });
    let body = dynamic(move || {
        if store.restoring.get() {
            return view().flex_1().into_element();
        }
        match open.get() {
            Some(_) => workspace(store).into_element(),
            None => welcome::form(store).into_element(),
        }
    });

    view()
        .flex_1()
        .flex_col()
        .p(ui::REGION_GAP)
        .gap(ui::REGION_GAP)
        .bg(theme::BACKGROUND)
        .text_color(theme::TEXT)
        .font_family("IBM Plex Mono")
        .text_size(TEXT_SIZE)
        .child(app_bar::bar(store, chrome))
        .child(body)
        .children(
            (chrome == Chrome::Drawn)
                .then(window_frame::resize_edges)
                .into_iter()
                .flatten(),
        )
}

/// The two regions of an open repository: what there is to pick from, and
/// what the pick shows.
fn workspace(store: Store) -> View {
    view()
        .flex_1()
        .min_h(px(0.0))
        .flex_row()
        .gap(ui::REGION_GAP)
        .child(sidebar::sidebar(store))
        .child(content::content(store))
}
