//! What the Changes content shows while nothing has changed: one box of
//! cells, as the app bar is, that opens the repository's folder outside
//! the app. A title cell across the top, then a row each for the editor,
//! the file manager and a terminal: what it does at the left, and the
//! button that does it at the right, which names the app it opens. The
//! secondary button on the editor's and the terminal's opens Settings,
//! where the default is changed.
//!
//! ```text
//! ┌──────────────────────────────────────────────────────────┐
//! │ No local changes                                         │
//! │ Nothing in 618git differs from its last commit.          │
//! ├─────────────────────────────────────┬────────────────────┤
//! │ Open the repository in your editor  │ ◆ Zed              │
//! ├─────────────────────────────────────┼────────────────────┤
//! │ View the repository's files         │ ▢ Open folder      │
//! ├─────────────────────────────────────┼────────────────────┤
//! │ Open a terminal in the repository   │ ▸ Ghostty          │
//! └─────────────────────────────────────┴────────────────────┘
//! ```

use nsh_core::{element::ImageSrc, prelude::*};

use crate::{
    apps::{App, Look},
    store::Store,
    theme,
    ui::{self, Icon, Voice},
};

/// The box: at most this wide, with this much around it.
const MAX_WIDTH: Points = px(620.0);
const MARGIN: Points = px(24.0);
/// The title cell: its inset, its title, and the room under that.
const TITLE_PADDING_X: Points = px(16.0);
const TITLE_PADDING_Y: Points = px(14.0);
const TITLE_TEXT_SIZE: Points = px(16.0);
const TITLE_GAP: Points = px(6.0);
/// A row, its inset, and the column of its button.
const ROW_HEIGHT: Points = px(40.0);
const CELL_PADDING: Points = px(14.0);
const BUTTON_WIDTH: Points = px(200.0);
/// An app's mark, and the room between it and its name.
const MARK_SIZE: Points = px(14.0);
const MARK_GAP: Points = px(8.0);
const INITIAL_TEXT_SIZE: Points = px(9.0);

/// An app's mark, `size` square: its logo in the cell's text color, its
/// own icon, its initial in a faint square, or `plain`, the glyph of what
/// it is.
pub(super) fn mark(look: Look, size: Points, plain: Icon) -> View {
    let cell = view()
        .size(size)
        .flex_none()
        .flex()
        .items_center()
        .justify_center();
    match look {
        Look::Logo(markup) => cell.child(
            svg(ImageSrc::svg_markup(&markup.replacen(
                "<svg ",
                r#"<svg fill="currentColor" "#,
                1,
            )))
            .size_full(),
        ),
        Look::File(path) => {
            let source = path.display().to_string();
            if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
            {
                cell.child(svg(ImageSrc::from(source)).size_full())
            } else {
                cell.child(image(source).size_full())
            }
        }
        Look::Initial(letter) => cell
            .border_1()
            .border_color(theme::TEXT_FAINT)
            .text_size(INITIAL_TEXT_SIZE)
            .font_weight(FontWeight::SEMIBOLD)
            .child(text(letter.to_string())),
        Look::Plain => cell.child(plain.view(size)),
    }
}

/// What the Changes content shows while nothing has changed.
pub(super) fn body(store: Store) -> View {
    let apps = store.apps;
    let folder = move || {
        store
            .repo
            .get_untracked()
            .map(|repo| repo.root().to_owned())
    };
    let name = move || {
        store
            .repo
            .with(|repo| repo.as_ref().map(|repo| repo.name()).unwrap_or_default())
    };
    let place = move || {
        store.repo.with(|repo| {
            repo.as_ref()
                .map(|repo| repo.root().display().to_string())
                .unwrap_or_default()
        })
    };
    let editor = computed(move || apps.editor());
    let terminal = computed(move || apps.terminal());
    // With none found, a press goes where one is chosen.
    let open_settings = move || store.settings_open.set(true);

    let open_editor = move || match (editor.get_untracked(), folder()) {
        (Some(_), Some(folder)) => apps.open_in_editor(&folder),
        (None, _) => open_settings(),
        _ => {}
    };
    let open_terminal = move || match (terminal.get_untracked(), folder()) {
        (Some(_), Some(folder)) => apps.open_in_terminal(&folder),
        (None, _) => open_settings(),
        _ => {}
    };
    let open_folder = move || {
        if let Some(folder) = folder() {
            apps.show_in_file_manager(folder);
        }
    };

    let editor_button = app_button(
        editor,
        Icon::Code,
        "No editor found",
        move |app| format!("Open the repository in {}", app.name),
        open_editor,
    )
    .text_color(theme::ACCENT)
    .test_id("open-in-editor");
    let terminal_button = app_button(
        terminal,
        Icon::Terminal,
        "No terminal found",
        move |app| format!("Open {} in the repository", app.name),
        open_terminal,
    )
    .test_id("open-in-terminal");
    let folder_button = button(Icon::Repository.view(MARK_SIZE), "Open folder")
        .label("Open the repository's folder")
        .test_id("open-folder")
        .tooltip(ui::hint(place))
        .on_press(open_folder);

    let editor_cell = ui::subject_menu(editor_button)
        .child(ui::menu_row(
            move || match editor.get() {
                Some(app) => format!("Open in {}", app.name),
                None => "Choose an editor…".to_owned(),
            },
            open_editor,
        ))
        .child(ui::group_start(ui::menu_row(
            "Change default…",
            open_settings,
        )));
    let terminal_cell = ui::subject_menu(terminal_button)
        .child(ui::menu_row(
            move || match terminal.get() {
                Some(app) => format!("Open {}", app.name),
                None => "Choose a terminal…".to_owned(),
            },
            open_terminal,
        ))
        .child(ui::group_start(ui::menu_row(
            "Change default…",
            open_settings,
        )));

    let title = view()
        .w_full()
        .flex_none()
        .flex_col()
        .gap(TITLE_GAP)
        .px(TITLE_PADDING_X)
        .py(TITLE_PADDING_Y)
        .child(
            text("No local changes")
                .text_size(TITLE_TEXT_SIZE)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::TEXT),
        )
        .child(
            text(move || format!("Nothing in {} differs from its last commit.", name()))
                .text_color(theme::TEXT_MUTED),
        );

    view()
        .test_id("no-changes")
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .items_center()
        .justify_center()
        .p(MARGIN)
        .child(
            view()
                .w_full()
                .max_w(MAX_WIDTH)
                .flex_col()
                .border_1()
                .border_color(theme::BORDER)
                .bg(theme::SURFACE)
                .child(title)
                .child(row("Open the repository in your editor", editor_cell))
                .child(row("View the repository's files", folder_button))
                .child(row("Open a terminal in the repository", terminal_cell))
                .child(dynamic(move || {
                    apps.failed.get().map(|said| {
                        ui::strip(said, Voice::Failed)
                            .border_t_1()
                            .border_color(theme::BORDER)
                    })
                })),
        )
}

/// A row of the box under its line: what it does, then its `button`.
fn row(does: &'static str, button: impl IntoElement) -> View {
    view()
        .h(ROW_HEIGHT + ui::EDGE)
        .w_full()
        .flex_none()
        .flex_row()
        .border_t_1()
        .border_color(theme::BORDER)
        .child(
            view()
                .h_full()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .px(CELL_PADDING)
                .text_color(theme::TEXT_MUTED)
                .child(text(does).number_of_lines(1)),
        )
        .child(button)
}

/// A button naming the app `chosen` holds, with its mark (`plain` where it
/// has none of its own), or `none` while there is none; its tooltip says
/// what it does.
fn app_button(
    chosen: Memo<Option<App>>,
    plain: Icon,
    none: &'static str,
    does: impl Fn(&App) -> String + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let mark = dynamic(move || {
        let look = chosen.get().map_or(Look::Plain, |app| app.look);
        mark(look, MARK_SIZE, plain)
    });
    let says = move || chosen.get().map_or_else(|| none.to_owned(), |app| app.name);
    let hint = move || match chosen.get() {
        Some(app) => format!("{}. Right-click to change the default.", does(&app)),
        None => "Choose one in Settings".to_owned(),
    };
    button(mark, says)
        .label(move || {
            chosen
                .get()
                .map_or_else(|| none.to_owned(), |app| does(&app))
        })
        .tooltip(ui::hint(hint))
        .on_press(on_press)
}

/// A row's button, its column at the row's right with its left line:
/// `mark`, then what it says.
fn button(mark: impl IntoElement, says: impl IntoReactive<SharedString>) -> View {
    view()
        .h_full()
        .w(BUTTON_WIDTH)
        .flex_none()
        .flex()
        .items_center()
        .gap(MARK_GAP)
        .px(CELL_PADDING)
        .border_l_1()
        .border_color(theme::BORDER)
        .text_color(theme::TEXT)
        .role(AccessibilityRole::Button)
        .transition_colors()
        .hover(|style| style.bg(theme::BACKGROUND))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .child(mark)
        .child(text(says).flex_1().min_w(px(0.0)).number_of_lines(1))
}
