//! The Settings panel, which the app bar's gear opens (and "Change
//! default…" on the buttons that open the repository's folder): the
//! theme, and the editor and the terminal a folder opens in. "Other…" at
//! the end of the editors opens the rows that add one of the user's own,
//! by its name and where its program is.

use nsh_base::SelectItem;
use nsh_core::{file_dialog::OpenDialog, prelude::*};

use super::folder;
use crate::{
    apps::{self, App, Apps},
    storage::CustomEditor,
    store::Store,
    theme::{self, ActiveTheme},
    ui::{self, Icon, Side, Tone},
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
        .child(app_row(apps, Kind::Terminal, adding));
    ui::floating_panel(anchor, Side::Right, PANEL_WIDTH, "Settings", on_close, body)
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
