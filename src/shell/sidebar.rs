//! The sidebar: the region that lists what there is to look at, the
//! working tree's changes, the history or the stashes, a tab each. Under
//! its header it says what the app has to say: a merge that is in
//! progress, what is running, and how the last thing done went.

use nsh_core::prelude::*;

use std::time::Duration;

use super::{changes, history, parts, stashes};
use crate::{
    store::{Store, Tab},
    theme,
    ui::{self, Icon, Voice},
};

/// The sidebar is this wide, its lines included; the content takes the
/// rest.
const WIDTH: Points = px(340.0);
/// A tab's inset, and the room between its name and its count.
const TAB_PADDING: Points = px(12.0);
const TAB_GAP: Points = px(6.0);
/// The `×` that takes a strip away.
const DISMISS_WIDTH: Points = px(28.0);
/// The cell that gives a merge up, and how long its question stays.
const ABORT_WIDTH: Points = px(60.0);
const ASKS_FOR: Duration = Duration::from_secs(4);

pub(super) fn sidebar(store: Store) -> View {
    let changed = move || {
        let count = store.status.with(|status| status.files.len());
        if count == 0 {
            String::new()
        } else {
            count.to_string()
        }
    };
    let stashed = move || {
        let count = store.stashes.with(|stashes| stashes.len());
        if count == 0 {
            String::new()
        } else {
            count.to_string()
        }
    };
    let refresh = ui::icon_cell(Icon::Refresh, ui::HEADER_HEIGHT)
        .border_l_1()
        .border_color(theme::BORDER)
        .hover(|style| style.bg(theme::BACKGROUND).text_color(theme::TEXT))
        .label("Read the repository again")
        .test_id("refresh")
        .tooltip(ui::hint(|| "Refresh (F5)".to_owned()))
        .on_press(move || store.refresh());
    let header = parts::header()
        .role(AccessibilityRole::Tablist)
        .label("Sidebar")
        .child(tab(store, Tab::Changes, "Changes", changed))
        .child(tab(store, Tab::History, "History", String::new))
        .child(tab(store, Tab::Stashes, "Stashes", stashed))
        .child(view().flex_1())
        .child(refresh);

    // Both bodies stay made, the one not shown hidden, so each keeps where
    // it was scrolled to.
    let shown = move |tab: Tab| move || store.tab.get() != tab;
    parts::region()
        .test_id("sidebar")
        .w(WIDTH)
        .flex_none()
        .child(header)
        .child(strips(store))
        .child(changes::body(store).style_when(shown(Tab::Changes), |style| style.hidden()))
        .child(history::body(store).style_when(shown(Tab::History), |style| style.hidden()))
        .child(stashes::body(store).style_when(shown(Tab::Stashes), |style| style.hidden()))
}

/// A tab of the header, with its right edge: the shown one joins the body
/// in the background and the text color, the other stays on the surface,
/// muted.
fn tab(
    store: Store,
    tab: Tab,
    name: &'static str,
    count: impl Fn() -> String + Copy + 'static,
) -> View {
    let shown = move || store.tab.get() == tab;
    view()
        .h_full()
        .flex_none()
        .flex()
        .items_center()
        .gap(TAB_GAP)
        .px(TAB_PADDING)
        .border_r_1()
        .border_color(theme::BORDER)
        .bg(move || {
            if shown() {
                theme::BACKGROUND.get()
            } else {
                theme::SURFACE.get()
            }
        })
        .text_color(move || {
            if shown() {
                theme::TEXT.get()
            } else {
                theme::TEXT_MUTED.get()
            }
        })
        .role(AccessibilityRole::Tab)
        .label(name)
        .test_id(&format!("tab-{}", name.to_lowercase()))
        .accessibility_state(move || AccessibilityState {
            selected: shown(),
            ..Default::default()
        })
        .transition_colors()
        .hover(|style| style.bg(theme::BACKGROUND))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .on_press(move || store.show(tab))
        .child(text(name).number_of_lines(1))
        .child(
            text(count)
                .tabular_nums()
                .text_color(theme::TEXT_FAINT)
                .style_when(move || count().is_empty(), |style| style.hidden()),
        )
}

/// The strip that stays while a merge is in progress: what is being merged
/// in, how many files are still in conflict and what to do about them, and
/// the cell that gives the merge up. Giving it up loses what was settled,
/// so the cell asks again in place before it does.
fn merging(store: Store, asking: Signal<bool>) -> Option<View> {
    let merging = store.merging.get()?;
    let said = match store.conflicts() {
        0 => format!(
            "Merging {}: nothing is in conflict any more. Commit to conclude the merge.",
            merging.theirs
        ),
        conflicts => format!(
            "Merging {}: {} in conflict. Settle each in its file, stage it, then commit.",
            merging.theirs,
            crate::format::counted(conflicts, "file")
        ),
    };
    let abort = view()
        .w(ABORT_WIDTH)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .border_l_1()
        .border_color(theme::BORDER)
        .text_color(move || {
            if asking.get() {
                theme::DANGER.get()
            } else {
                theme::TEXT.get()
            }
        })
        .style_when(
            move || asking.get(),
            |style| style.bg(theme::DANGER.opacity(0.1)),
        )
        .role(AccessibilityRole::Button)
        .label("Abort the merge")
        .test_id("merge-abort")
        .disabled(move || store.waiting())
        .transition_colors()
        .hover(|style| style.bg(theme::SURFACE))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .disabled_style(|style| style.opacity(0.5))
        .tooltip(ui::hint(|| {
            "Gives the merge up: everything is as it was before it. What was settled is lost."
                .to_owned()
        }))
        .on_press(move || {
            if asking.get_untracked() {
                asking.set(false);
                store.abort_merge();
            } else {
                asking.set(true);
                set_timeout(ASKS_FOR, move || asking.set(false));
            }
        })
        .child(
            text(move || if asking.get() { "Abort?" } else { "Abort" }.to_owned())
                .number_of_lines(1),
        );
    Some(
        view()
            .w_full()
            .flex_none()
            .flex_row()
            .border_b_1()
            .border_color(theme::BORDER)
            .test_id("merging")
            .child(ui::strip(said, Voice::Waiting).flex_1().min_w(px(0.0)))
            .child(abort),
    )
}

/// What the app has to say, as strips under the header: a merge that is in
/// progress, what is running, and how the last thing done went. The last
/// stays until the next thing is done or its `×` is pressed (what went well
/// goes by itself).
fn strips(store: Store) -> impl IntoElement {
    // Outside what is drawn again, so the question outlives a redraw.
    let asking = signal(false);
    dynamic(move || {
        let merge = merging(store, asking);
        let running = store.busy.get().map(|busy| {
            ui::strip(busy.says(), Voice::Waiting)
                .border_b_1()
                .border_color(theme::BORDER)
        });
        let said = store.said.get().map(|said| {
            view()
                .w_full()
                .flex_none()
                .flex_row()
                .border_b_1()
                .border_color(theme::BORDER)
                .test_id("said")
                .child(ui::strip(said.text, said.voice).flex_1().min_w(px(0.0)))
                .child(
                    ui::button("×", ui::Tone::Quiet)
                        .w(DISMISS_WIDTH)
                        .flex_none()
                        .justify_center()
                        .border_l_1()
                        .border_color(theme::BORDER)
                        .label("Dismiss")
                        .test_id("said-dismiss")
                        .on_press(move || store.said.set(None)),
                )
        });
        merge
            .into_iter()
            .chain(running)
            .chain(said)
            .collect::<Vec<View>>()
    })
}
