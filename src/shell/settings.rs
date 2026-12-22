//! The Settings panel, which the app bar's gear opens (and "Change
//! default…" on the buttons that open the repository's folder): the
//! theme, the editor and the terminal a folder opens in, and the app's
//! version and its updates. "Other…" at the end of the editors opens the
//! rows that add one of the user's own, by its name and where its program
//! is.

use nsh_base::SelectItem;
use nsh_core::{file_dialog::OpenDialog, prelude::*};

use super::{folder, update_prompt};
use crate::{
    apps::{self, App, Apps},
    storage::CustomEditor,
    store::Store,
    theme::{self, ActiveTheme},
    ui::{self, Icon, Side, Tone, Voice},
    updates::{Interval, Origin, State, Step, Then, Updates},
};

const PANEL_WIDTH: Points = px(340.0);
/// The cell that browses for the program.
const ACTION_WIDTH: Points = px(64.0);
/// A picker's inset.
const CELL_PADDING: Points = px(10.0);
/// An app's mark in a picker, and the room between it and its name.
const MARK_SIZE: Points = px(14.0);
const MARK_GAP: Points = px(8.0);
/// The editor picker's item that adds one of the user's own.
const OTHER: &str = "other";

/// The Settings panel, below the right end of `anchor`.
pub(super) fn panel(
    store: Store,
    anchor: &ElementRef,
    on_close: impl Fn() + Clone + 'static,
) -> Overlay {
    // What is installed may have changed since the app started.
    store.apps.look();
    let apps = store.apps;
    let adding = signal(false);
    let body = view()
        .test_id("settings")
        .flex_col()
        .child(theme_row(store.theme))
        .child(app_row(apps, Kind::Editor, adding))
        .child(dynamic(move || {
            adding.get().then(|| untracked(|| other_rows(apps, adding)))
        }))
        .child(app_row(apps, Kind::Terminal, adding))
        .child(version_row(store.updates))
        .child(update_strip(store.updates))
        .child(check_row(store.updates))
        .child(install_row(store.updates));
    ui::floating_panel(anchor, Side::Right, PANEL_WIDTH, "Settings", on_close, body)
}

/// The version that runs: as `nsh package` built it, else this crate's (a
/// development build).
fn version() -> String {
    nsh_core::element::app_info()
        .and_then(|info| info.version)
        .unwrap_or_else(|| format!("{} (development)", env!("CARGO_PKG_VERSION")))
}

/// What the cell of the version's row does, as the update has it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum VersionAction {
    Check {
        waits: bool,
    },
    /// Opens the prompt.
    View,
}

impl VersionAction {
    fn of(state: &State) -> Self {
        match state.step {
            Step::Checking | Step::Installing => Self::Check { waits: true },
            _ if state.release.is_some() => Self::View,
            _ => Self::Check { waits: false },
        }
    }
}

/// "Version", the one that runs, and the cell that checks for a newer one,
/// or opens the prompt of the one found.
fn version_row(updates: Updates) -> View {
    let action = computed(move || updates.state.with(VersionAction::of));
    let cell = |says: &'static str, tone: Tone| {
        ui::button(says, tone)
            .flex_none()
            .border_l_1()
            .border_color(theme::BORDER)
    };
    lined(ui::label_column_row("Version"))
        .child(
            view()
                .h_full()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .px(CELL_PADDING)
                .border_l_1()
                .border_color(theme::BORDER)
                .child(text(version()).number_of_lines(1)),
        )
        .child(dynamic(move || match action.get() {
            VersionAction::Check { waits } => cell("Check now", Tone::Normal)
                .label("Check for updates")
                .test_id("update-check")
                .disabled(waits)
                .on_press(move || updates.check(Origin::User)),
            VersionAction::View => cell("View update", Tone::Accent)
                .test_id("update-view")
                .on_press(move || updates.show()),
        }))
}

/// What the last check, or the update it found, has to say.
fn update_strip(updates: Updates) -> impl IntoElement {
    let state = updates.state;
    let downloading =
        computed(move || state.with(|state| matches!(state.step, Step::Downloading { .. })));
    let said = computed(move || state.with(update_said));
    dynamic(move || {
        let strip = if downloading.get() {
            let version = move || {
                state.with(|state| {
                    let version = state.release.as_ref().map(|release| &*release.version);
                    format!("Downloading {}", version.unwrap_or_default())
                })
            };
            let of =
                move |figure: fn(&Step) -> String| move || state.with(|state| figure(&state.step));
            ui::progress(
                [
                    ui::progress_line(version, String::new, of(update_prompt::share)),
                    ui::progress_line("Received", of(update_prompt::figures), String::new),
                ],
                move || state.with(|state| update_prompt::fraction(&state.step)),
            )
        } else {
            let (voice, says) = said.get()?;
            ui::strip(says, voice)
        };
        Some(
            strip
                .test_id("update-status")
                .border_t_1()
                .border_color(theme::BORDER),
        )
    })
}

/// The strip of an update that is not downloading.
fn update_said(state: &State) -> Option<(Voice, String)> {
    let version = state
        .release
        .as_ref()
        .map(|release| release.version.as_str())
        .unwrap_or_default();
    Some(match (&state.step, state.then) {
        (Step::Idle | Step::Downloading { .. }, _) => return None,
        (Step::Checking, _) => (Voice::Waiting, "Checking for updates…".to_owned()),
        (Step::Newest, _) => (Voice::Passed, "618git is up to date.".to_owned()),
        (Step::Unavailable, _) => (
            Voice::Plain,
            "A development build does not update itself.".to_owned(),
        ),
        (Step::Failed(error), _) if state.release.is_none() => (
            Voice::Failed,
            format!("Could not check for updates: {error}"),
        ),
        (Step::Failed(error), _) => (Voice::Failed, format!("The update failed: {error}")),
        (Step::Found, _) => (Voice::Waiting, format!("{version} is available.")),
        (Step::Ready, Then::OnQuit) => (
            Voice::Passed,
            format!("{version} installs when you quit 618git."),
        ),
        (Step::Ready, Then::Relaunch) => (
            Voice::Waiting,
            format!("{version} installs once Git is done."),
        ),
        (Step::Installing, _) => (Voice::Waiting, format!("Installing {version}…")),
    })
}

/// "Check", then how often the app checks for a newer version by itself.
fn check_row(updates: Updates) -> View {
    let choices = Interval::ALL.map(|every| {
        let (says, label) = match every {
            Interval::Off => ("Off", "Do not check for updates automatically"),
            Interval::Hourly => ("1 h", "Check for updates every hour"),
            Interval::SixHours => ("6 h", "Check for updates every 6 hours"),
            Interval::TwelveHours => ("12 h", "Check for updates every 12 hours"),
            Interval::Daily => ("24 h", "Check for updates every 24 hours"),
        };
        choice(says, label, move || updates.interval.get() == every)
            .label(label)
            .on_press(move || updates.choose_interval(every))
    });
    lined(ui::label_column_row("Check")).children(choices)
}

/// "Install", then whether a version found waits for the user's word or
/// installs as the app quits.
fn install_row(updates: Updates) -> View {
    let choices = [
        (
            false,
            "When asked",
            "Nothing downloads until you say so in the update's prompt",
        ),
        (
            true,
            "On quit",
            "Updates download in the background and install when you quit; the prompt still shows what changed",
        ),
    ]
    .map(|(on_quit, says, hint)| {
        choice(says, hint, move || updates.on_quit.get() == on_quit)
            .on_press(move || updates.choose_on_quit(on_quit))
    });
    lined(ui::label_column_row("Install")).children(choices)
}

/// A cell of a row of choices, what it does in its tooltip.
fn choice(
    says: &'static str,
    hint: &'static str,
    chosen: impl Fn() -> bool + Copy + 'static,
) -> View {
    ui::segment(says, chosen)
        .flex_1()
        .border_l_1()
        .border_color(theme::BORDER)
        .hover(|style| style.bg(theme::SURFACE))
        .tooltip(ui::hint(move || hint.to_owned()))
}

/// A row after the first: with its top line.
fn lined(row: View) -> View {
    row.h(ui::ROW_HEIGHT + ui::EDGE)
        .border_t_1()
        .border_color(theme::BORDER)
}

/// Which of the apps a picker chooses.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Editor,
    Terminal,
}

impl Kind {
    fn found(self, apps: Apps) -> Vec<App> {
        match self {
            Self::Editor => apps.editors(),
            Self::Terminal => apps.terminals(),
        }
    }

    fn chosen(self, apps: Apps) -> Option<App> {
        match self {
            Self::Editor => apps.editor(),
            Self::Terminal => apps.terminal(),
        }
    }

    fn choose(self, apps: Apps, id: &str) {
        match self {
            Self::Editor => apps.choose_editor(id),
            Self::Terminal => apps.choose_terminal(id),
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Editor => "Editor",
            Self::Terminal => "Terminal",
        }
    }

    const fn glyph(self) -> Icon {
        match self {
            Self::Editor => Icon::Code,
            Self::Terminal => Icon::Terminal,
        }
    }
}

/// "Editor" or "Terminal", then the dropdown of the ones found, showing
/// the chosen one's mark and name. The editors' ends with "Other…", which
/// opens the rows that add one of the user's own (`adding`).
fn app_row(apps: Apps, kind: Kind, adding: Signal<bool>) -> View {
    let chosen = computed(move || kind.chosen(apps));
    let shown = move || match chosen.get() {
        Some(app) => app.name,
        None if apps.looking.get() => "Looking…".to_owned(),
        None => "None found".to_owned(),
    };
    let trigger = view()
        .size_full()
        .flex()
        .items_center()
        .gap(MARK_GAP)
        .px(CELL_PADDING)
        .text_color(theme::TEXT)
        .transition_colors()
        .hover(|style| style.bg(theme::SURFACE))
        .active(|style| style.bg(theme::BORDER))
        .child(dynamic(move || {
            chosen
                .get()
                .map(|app| folder::mark(app.look, MARK_SIZE, kind.glyph()))
        }))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(text(shown).number_of_lines(1)),
        )
        .child(text("▾").text_color(theme::TEXT_FAINT));
    let items = move || {
        let mut items: Vec<SelectItem> = kind
            .found(apps)
            .into_iter()
            .map(|app| SelectItem::new(app.id, app.name))
            .collect();
        if kind == Kind::Editor {
            items.push(SelectItem::new(OTHER, "Other…"));
        }
        items
    };
    let value = move || {
        chosen
            .get()
            .map(|app| SharedString::from(app.id))
            .unwrap_or_default()
    };
    lined(ui::label_column_row(kind.name())).child(
        ui::select_from(
            items,
            value,
            move |id| {
                if id == OTHER {
                    adding.set(true);
                } else {
                    kind.choose(apps, id);
                }
            },
            kind.name(),
            trigger,
        )
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .border_l_1()
        .border_color(theme::BORDER),
    )
}

/// The rows "Other…" opens under the editors: the editor's name, where
/// its program is with the cell that browses for it, and the cells that
/// add it (or forget the one added before) and close them. They start
/// with the editor added before, where there is one.
fn other_rows(apps: Apps, adding: Signal<bool>) -> View {
    let saved = apps.custom.get_untracked();
    let had = saved.is_some();
    let saved = saved.unwrap_or_default();
    let name = signal(saved.name);
    let location = signal(saved.command);
    let missing = move || location.with(|location| location.trim().is_empty());
    let add = move || {
        if untracked(missing) {
            return;
        }
        apps.save_custom(Some(CustomEditor {
            name: name.get_untracked().trim().to_owned(),
            command: location.get_untracked().trim().to_owned(),
        }));
        adding.set(false);
    };
    let browse = move || {
        let dialog = OpenDialog::files()
            .title("Choose the editor")
            .button_label("Choose");
        spawn(async move {
            if let Ok(picked) = pick_paths(dialog).await
                && let Some(path) = picked.into_iter().flatten().next()
            {
                if name.with_untracked(|name| name.trim().is_empty())
                    && let Some(stem) = path.file_stem()
                {
                    name.set(stem.to_string_lossy().into_owned());
                }
                location.set(apps::quoted(&path));
            }
        });
    };
    let field = |value: Signal<String>| {
        ui::text_field(value)
            .flex_1()
            .border_l_1()
            .border_color(theme::BORDER)
    };
    // Each after the first with its left line.
    let action = |says: &'static str, tone: Tone, first: bool| {
        let cell = ui::button(says, tone).flex_1().justify_center();
        if first {
            cell
        } else {
            cell.border_l_1().border_color(theme::BORDER)
        }
    };
    view()
        .test_id("other-editor")
        .w_full()
        .flex_col()
        .child(
            lined(ui::label_column_row("Name")).child(
                field(name)
                    .placeholder("Editor name")
                    .label("Editor name")
                    .test_id("other-editor-name")
                    .auto_focus(true)
                    .on_submit(move |_: &str| add()),
            ),
        )
        .child(
            lined(ui::label_column_row("Location"))
                .child(
                    field(location)
                        .placeholder("Path to its program")
                        .label("Where the editor's program is")
                        .test_id("other-editor-location")
                        .on_submit(move |_: &str| add()),
                )
                .child(
                    ui::button("Browse", Tone::Normal)
                        .w(ACTION_WIDTH)
                        .flex_none()
                        .justify_center()
                        .border_l_1()
                        .border_color(theme::BORDER)
                        .label("Choose the editor's program")
                        .test_id("other-editor-browse")
                        .on_press(browse),
                ),
        )
        .child(
            lined(view().h(ui::ROW_HEIGHT).w_full().flex_row())
                .children(had.then(|| {
                    action("Remove", Tone::Quiet, true)
                        .label("Forget the editor added before")
                        .test_id("other-editor-remove")
                        .on_press(move || {
                            apps.save_custom(None);
                            adding.set(false);
                        })
                }))
                .child(
                    action("Cancel", Tone::Normal, !had)
                        .test_id("other-editor-cancel")
                        .on_press(move || adding.set(false)),
                )
                .child(
                    action(if had { "Save" } else { "Add" }, Tone::Accent, false)
                        .label("Add the editor, and open folders in it")
                        .test_id("other-editor-add")
                        .disabled(missing)
                        .on_press(add),
                ),
        )
}

/// "Theme", then the previous theme button, a dropdown of every theme
/// showing the current one, and the next theme button. The buttons wrap
/// around at either end of the list.
fn theme_row(active: ActiveTheme) -> View {
    let items: Vec<SelectItem> = theme::all()
        .iter()
        .map(|theme| SelectItem::new(theme.id, theme.name.clone()))
        .collect();
    let picker = ui::dropdown(
        move || items.clone(),
        move || SharedString::from(active.get().id),
        move || active.get().name.clone(),
        move |id| active.select(id),
        "Theme",
    );
    ui::label_column_row("Theme")
        .child(step(active, -1, "‹", "Previous theme"))
        .child(picker)
        .child(step(active, 1, "›", "Next theme"))
}

/// A square button that switches `by` themes along the list.
fn step(active: ActiveTheme, by: isize, glyph: &'static str, label: &'static str) -> View {
    ui::button(glyph, Tone::Normal)
        .w(ui::ROW_HEIGHT)
        .flex_none()
        .justify_center()
        .border_l_1()
        .border_color(theme::BORDER)
        .label(label)
        .test_id(if by < 0 {
            "theme-previous"
        } else {
            "theme-next"
        })
        .on_press(move || active.step(by))
}
