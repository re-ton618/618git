//! The sidebar: what there is to look at, the working tree's changes, the
//! history or the stashes, a tab each. Three tiles, the window's background
//! between them: the tabs, the list of the one shown, and on the Changes
//! tab the commit form. Atop the list it says what the app has to say: a
//! merge, rebase, cherry-pick or revert that is in progress, what is
//! running, and how the last thing done went.

use nsh_core::prelude::*;

use std::time::Duration;

use super::{changes, history, parts, stashes};
use crate::{
    git::{Operation, OperationKind},
    store::{Store, Tab},
    theme,
    ui::{self, Icon, Tone, Voice},
};

/// The sidebar is this wide, its lines included; the content takes the
/// rest.
const WIDTH: Points = px(340.0);
/// A tab's inset, and the room between its name and its count.
const TAB_PADDING: Points = px(12.0);
const TAB_GAP: Points = px(6.0);
/// The `×` that takes a strip away.
const DISMISS_WIDTH: Points = px(28.0);
/// How long the question of a cell that asks again before it acts stays.
const ASKS_FOR: Duration = Duration::from_secs(4);

pub(super) fn sidebar(store: Store) -> View {
    let changed = move || {
        let count = store.status.with(|status| status.files.len());
        if count == 0 {
            String::new()
        } else {
            crate::format::grouped(count)
        }
    };
    let stashed = move || {
        let count = store.stashes.with(|stashes| stashes.len());
        if count == 0 {
            String::new()
        } else {
            crate::format::grouped(count)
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
    // A tile of its own: lined all round.
    let header = parts::header()
        .h(ui::HEADER_HEIGHT + ui::EDGE + ui::EDGE)
        .border_1()
        .border_color(theme::BORDER)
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
    let list = parts::region()
        .flex_1()
        .min_h(px(0.0))
        .child(strips(store))
        .child(changes::body(store).style_when(shown(Tab::Changes), |style| style.hidden()))
        .child(history::body(store).style_when(shown(Tab::History), |style| style.hidden()))
        .child(stashes::body(store).style_when(shown(Tab::Stashes), |style| style.hidden()));
    view()
        .test_id("sidebar")
        .w(WIDTH)
        .h_full()
        .flex_none()
        .flex_col()
        .gap(ui::REGION_GAP)
        .child(header)
        .child(list)
        .child(changes::commit_form(store).style_when(shown(Tab::Changes), |style| style.hidden()))
}

/// A tab of the header, with its right edge: the shown one is on the
/// background in the text color, the others stay on the surface, muted.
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

/// What a cell of the operation's strip asks about again before it does
/// it: both lose what was settled.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Skip,
    Abort,
}

impl Ask {
    const fn says(self) -> &'static str {
        match self {
            Self::Skip => "Skip",
            Self::Abort => "Abort",
        }
    }

    const fn asks(self) -> &'static str {
        match self {
            Self::Skip => "Skip?",
            Self::Abort => "Abort?",
        }
    }

    const fn test_id(self) -> &'static str {
        match self {
            Self::Skip => "operation-skip",
            Self::Abort => "operation-abort",
        }
    }
}

/// What the operation in progress is doing, as its strip begins.
fn doing(op: &Operation) -> String {
    let at = |step: &Option<(u32, u32)>, one: &str| {
        step.map(|(at, of)| format!(", {one} {at} of {of}"))
            .unwrap_or_default()
    };
    match op {
        Operation::Merge { theirs, .. } => format!("Merging {theirs}"),
        Operation::Rebase { branch, step } => format!("Rebasing {branch}{}", at(step, "commit")),
        Operation::Am { step } => format!("Applying patches{}", at(step, "patch")),
        Operation::CherryPick { commit } => format!("Cherry-picking {commit}"),
        Operation::Revert { commit } => format!("Reverting {commit}"),
    }
}

/// A cell of the operation's strip whose press loses what was settled: it
/// asks again in place, for [`ASKS_FOR`], before it does it (`does`).
fn asking_cell(
    store: Store,
    asking: Signal<Option<Ask>>,
    ask: Ask,
    label: String,
    hint: String,
    does: impl Fn() + 'static,
) -> View {
    let asked = move || asking.get() == Some(ask);
    view()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .text_color(move || {
            if asked() {
                theme::DANGER.get()
            } else {
                theme::TEXT.get()
            }
        })
        .style_when(asked, |style| style.bg(theme::DANGER.opacity(0.1)))
        .role(AccessibilityRole::Button)
        .label(label)
        .test_id(ask.test_id())
        .disabled(move || store.waiting())
        .transition_colors()
        .hover(|style| style.bg(theme::SURFACE))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .disabled_style(|style| style.opacity(0.5))
        .tooltip(ui::hint(move || hint.clone()))
        .on_press(move || {
            if asking.get_untracked() == Some(ask) {
                asking.set(None);
                does();
            } else {
                asking.set(Some(ask));
                set_timeout(ASKS_FOR, move || {
                    if asking.get_untracked() == Some(ask) {
                        asking.set(None);
                    }
                });
            }
        })
        .child(
            text(move || if asked() { ask.asks() } else { ask.says() }.to_owned())
                .number_of_lines(1),
        )
}

/// The strip that stays while an operation is in progress: what it is
/// doing, how many files are still in conflict and what to do about them,
/// and the cells that move it on (a merge is concluded by its commit
/// instead), leave the commit out, and give it up. The last two lose what
/// was settled, so each asks again in place before it does it.
fn operation(store: Store, asking: Signal<Option<Ask>>) -> Option<View> {
    let op = store.operation.get()?;
    let noun = op.kind().noun();
    let merge = op.kind() == OperationKind::Merge;
    let head = doing(&op);
    let said = match store.conflicts() {
        0 if merge => {
            format!("{head}: nothing is in conflict any more. Commit to conclude the merge.")
        }
        0 => format!("{head}: nothing is in conflict any more. Continue the {noun}."),
        conflicts => format!(
            "{head}: {} in conflict. Settle each in its file, stage it, then {}.",
            crate::format::counted(conflicts, "file"),
            if merge { "commit" } else { "continue" }
        ),
    };
    let abort = asking_cell(
        store,
        asking,
        Ask::Abort,
        format!("Abort the {noun}"),
        format!(
            "Gives the {noun} up: everything is as it was before it. What was settled is lost."
        ),
        move || store.abort_operation(),
    );
    let cells = view()
        .h(ui::ROW_HEIGHT + ui::EDGE)
        .w_full()
        .flex_row()
        .border_t_1()
        .border_color(theme::BORDER);
    let cells = if merge {
        cells.child(abort)
    } else {
        let edge = |cell: View| cell.border_l_1().border_color(theme::BORDER);
        cells
            .child(
                ui::button("Continue", Tone::Accent)
                    .flex_1()
                    .justify_center()
                    .label(format!("Continue the {noun}"))
                    .test_id("operation-continue")
                    .disabled(move || store.waiting() || store.conflicts() > 0)
                    .on_press(move || store.continue_operation()),
            )
            .child(edge(asking_cell(
                store,
                asking,
                Ask::Skip,
                "Skip this commit".to_owned(),
                "Leaves this commit out and goes on. What was settled in it is lost.".to_owned(),
                move || store.skip_operation(),
            )))
            .child(edge(abort))
    };
    Some(
        view()
            .w_full()
            .flex_none()
            .flex_col()
            .border_b_1()
            .border_color(theme::BORDER)
            .test_id("operation")
            .child(ui::strip(said, Voice::Waiting))
            .child(cells),
    )
}

/// What the app has to say, as strips under the header: an operation that
/// is in progress, what is running, and how the last thing done went. The
/// last stays until the next thing is done or its `×` is pressed (what went
/// well goes by itself).
fn strips(store: Store) -> impl IntoElement {
    // Outside what is drawn again, so the question outlives a redraw.
    let asking = signal(None);
    dynamic(move || {
        let operation = operation(store, asking);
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
        operation
            .into_iter()
            .chain(running)
            .chain(said)
            .collect::<Vec<View>>()
    })
}
