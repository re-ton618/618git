//! The content: the region beside the sidebar, which shows what is picked
//! there. For the Changes tab, the diff of the selected file. For the
//! History tab, the opened commit: what it says, the files it changed, and
//! the diff of the one picked among them.

use std::rc::Rc;

use nsh_core::prelude::*;

use super::{diff, parts};
use crate::{
    format,
    git::{CommitDetail, CommitFile},
    store::{DiffState, Store, Tab},
    theme,
    ui::{self, Voice},
};

/// A commit's header: 132 and its line, padded 16 across and 14 down.
const COMMIT_HEADER_HEIGHT: Points = px(133.0);
const COMMIT_HEADER_PADDING_X: Points = px(16.0);
const COMMIT_HEADER_PADDING_Y: Points = px(14.0);
/// The commit's summary, and who made it.
const COMMIT_NAME_TEXT_SIZE: Points = px(20.0);
const COMMIT_OWNER_TEXT_SIZE: Points = px(12.0);
/// A stat: a tag over its figure, the stats this far apart.
const STAT_TEXT_SIZE: Points = px(12.0);
const STAT_GAP: Points = px(28.0);
const STAT_INNER_GAP: Points = px(2.0);
/// The most of a commit's message that shows before it scrolls.
const MESSAGE_MAX_HEIGHT: Points = px(112.0);
/// The column of a commit's files, its right line included.
const FILES_WIDTH: Points = px(260.0);
/// In a window narrower than this the files go above the diff instead of
/// beside it: five lines of them, and their bottom line.
const NARROW_BELOW: f32 = 1000.0;
const FILES_HEIGHT_NARROW: Points = px(146.0);
/// A file's line: 28 and its line.
const LINE: Points = px(29.0);

pub(super) fn content(store: Store) -> View {
    let hidden_unless = move |tab: Tab| move || store.tab.get() != tab;
    parts::region()
        .test_id("content")
        .flex_1()
        .min_w(px(0.0))
        .child(changes(store).style_when(hidden_unless(Tab::Changes), |style| style.hidden()))
        .child(history(store).style_when(hidden_unless(Tab::History), |style| style.hidden()))
}

/// The lines a diff adds and takes out, as the header's trailing figures.
fn figures(state: impl Fn() -> DiffState + Copy + 'static) -> [View; 2] {
    let counted = move |of: fn(&crate::git::Diff) -> u32| {
        move || match state() {
            DiffState::Ready(diff) if !diff.binary => Some(of(&diff)),
            _ => None,
        }
    };
    let (added, removed) = (counted(|diff| diff.added), counted(|diff| diff.removed));
    [
        parts::header_figure(
            move || added().map(|count| format!("+{count}")).unwrap_or_default(),
            theme::ADDED,
        )
        .label(move || format!("{} lines added", added().unwrap_or(0)))
        .style_when(move || added().is_none(), |style| style.hidden()),
        parts::header_figure(
            move || {
                removed()
                    .map(|count| format!("−{count}"))
                    .unwrap_or_default()
            },
            theme::REMOVED,
        )
        .label(move || format!("{} lines removed", removed().unwrap_or(0)))
        .style_when(move || removed().is_none(), |style| style.hidden()),
    ]
}

/// The Changes tab's content: the selected file's path over its diff.
fn changes(store: Store) -> View {
    let state = move || store.diff.get();
    let title = move || {
        let path = store.selected.get();
        let Some(path) = path else {
            return "Changes".to_owned();
        };
        // A renamed file says where it was.
        let from = store
            .status
            .with(|status| status.file(&path).and_then(|file| file.orig_path.clone()));
        match from {
            Some(from) => format!("{from} → {path}"),
            None => path,
        }
    };
    view()
        .flex_1()
        .min_h(px(0.0))
        .flex_col()
        .child(
            parts::header()
                .child(parts::header_title(title))
                .children(figures(state)),
        )
        .child(diff::pane(
            state,
            move || store.selected.get(),
            "Select a changed file to see what changed in it.",
        ))
}

/// The History tab's content: the opened commit.
fn history(store: Store) -> View {
    let state = move || store.commit_diff.get();
    let title = move || {
        store.commit_file.get().unwrap_or_else(|| {
            if store.detail.with(|detail| detail.is_some()) {
                "Commit".to_owned()
            } else {
                "History".to_owned()
            }
        })
    };
    let narrow = computed(|| window().width.0 < NARROW_BELOW);
    let opened = dynamic(move || {
        let Some(detail) = store.detail.get() else {
            return Vec::new();
        };
        let narrow = narrow.get();
        let message = (!detail.body.is_empty()).then(|| {
            scroll()
                .flex_none()
                .max_h(MESSAGE_MAX_HEIGHT)
                .border_b_1()
                .border_color(theme::BORDER)
                .child(ui::strip(detail.body.clone(), Voice::Plain))
        });
        [commit_header(&detail, narrow).into_element()]
            .into_iter()
            .chain(message.map(IntoElement::into_element))
            .collect::<Vec<_>>()
    });
    let nothing = dynamic(move || {
        store
            .detail
            .with(|detail| detail.is_none())
            .then(|| ui::strip("Select a commit to see what it changed.", Voice::Plain))
    });
    view()
        .flex_1()
        .min_h(px(0.0))
        .flex_col()
        .child(
            parts::header()
                .child(parts::header_title(title))
                .children(figures(state)),
        )
        .child(opened)
        .child(nothing)
        .child(dynamic(move || {
            let narrow = narrow.get();
            untracked(|| {
                let split = view()
                    .flex_1()
                    .min_h(px(0.0))
                    .style_when(
                        move || store.detail.with(|detail| detail.is_none()),
                        |style| style.hidden(),
                    )
                    .child(commit_files(store, narrow))
                    .child(diff::pane(
                        state,
                        move || store.commit_file.get(),
                        "This commit changed no files.",
                    ));
                if narrow {
                    split.flex_col()
                } else {
                    split.flex_row()
                }
            })
        }))
}

/// What a commit is: a tag naming it, its summary, who made it, and its
/// figures, each a tag over its value. A `narrow` one keeps the figures
/// that fit.
fn commit_header(detail: &Rc<CommitDetail>, narrow: bool) -> View {
    let commit = &detail.commit;
    let stat = |name: &'static str, value: String| {
        view()
            .flex_none()
            .flex_col()
            .gap(STAT_INNER_GAP)
            .child(ui::tag(name).text_color(theme::TEXT_MUTED))
            .child(
                text(value)
                    .tabular_nums()
                    .number_of_lines(1)
                    .text_size(STAT_TEXT_SIZE)
                    .font_weight(FontWeight::MEDIUM),
            )
    };
    let summary = commit.summary.clone();
    let mut stats = view()
        .w_full()
        .flex_row()
        .gap(STAT_GAP)
        .overflow_hidden()
        .child(stat("FILES", detail.files.len().to_string()))
        .child(stat("DATE", commit.date.clone()))
        .child(stat("ID", commit.short_id().to_owned()));
    if !narrow {
        stats = stats.child(stat(
            "AGE",
            format::ago(format::now(), commit.time)
                .trim_end_matches(" ago")
                .to_owned(),
        ));
        if !commit.refs.is_empty() {
            stats = stats.child(
                stat("ON", commit.refs.join(", "))
                    .flex_shrink(1.0)
                    .min_w(px(0.0)),
            );
        }
    }
    view()
        .test_id("commit-header")
        .h(COMMIT_HEADER_HEIGHT)
        .w_full()
        .flex_none()
        .flex_col()
        .justify_between()
        .px(COMMIT_HEADER_PADDING_X)
        .py(COMMIT_HEADER_PADDING_Y)
        .bg(theme::SURFACE)
        .border_b_1()
        .border_color(theme::BORDER)
        .child(
            ui::tag(if commit.parents.len() > 1 {
                "MERGE COMMIT"
            } else {
                "COMMIT"
            })
            .text_color(theme::TEXT_MUTED),
        )
        .child(
            view()
                .w_full()
                .min_w(px(0.0))
                .tooltip(ui::hint(move || summary.clone()))
                .child(
                    text(commit.summary.clone())
                        .truncate()
                        .text_size(COMMIT_NAME_TEXT_SIZE)
                        .font_weight(FontWeight::SEMIBOLD),
                ),
        )
        .child(
            text(format!("{} <{}>", commit.author, commit.email))
                .truncate()
                .text_size(COMMIT_OWNER_TEXT_SIZE)
                .text_color(theme::TEXT_MUTED),
        )
        .child(stats)
}

/// The files of the opened commit: a column of lines with its right edge
/// beside the diff, or `narrow`, a few lines with their bottom edge above
/// it. The one whose diff shows is on the surface in the accent.
fn commit_files(store: Store, narrow: bool) -> View {
    let files = computed(move || {
        store
            .detail
            .with(|detail| detail.as_ref().map(|detail| detail.files.clone()))
            .unwrap_or_default()
    });
    let count = move || files.with(|files| files.len());
    let list = virtual_list(count, move |at| commit_file(store, files, at))
        .estimated_item_size(LINE)
        .flex_1()
        .min_h(px(0.0));
    let files = view()
        .test_id("commit-files")
        .flex_none()
        .flex_col()
        .border_color(theme::BORDER)
        .child(list);
    if narrow {
        files.w_full().h(FILES_HEIGHT_NARROW).border_b_1()
    } else {
        files.w(FILES_WIDTH).h_full().border_r_1()
    }
}

/// A cell of the commit's files: it shows whichever file it is given.
fn commit_file(store: Store, files: Memo<Vec<CommitFile>>, at: Position) -> impl IntoElement {
    let file = computed(move || files.with(|files| files.get(at.index()).cloned()));
    let path = move || {
        file.with(|file| {
            file.as_ref()
                .map(|file| file.path.clone())
                .unwrap_or_default()
        })
    };
    let kind = move || file.with(|file| file.as_ref().map(|file| file.kind));
    let selected = move || {
        let path = path();
        !path.is_empty()
            && store
                .commit_file
                .with(|selected| selected.as_deref() == Some(&path))
    };
    let ask = move |about: &dyn Fn(&CommitFile)| {
        if let Some(file) = file.get_untracked() {
            about(&file);
        }
    };
    let face = view()
        .h(LINE)
        .w_full()
        .flex_row()
        .border_b_1()
        .border_color(theme::BORDER)
        .role(AccessibilityRole::Button)
        .label(path)
        .accessibility_state(move || AccessibilityState {
            selected: selected(),
            ..Default::default()
        })
        .transition_colors()
        .style_when(selected, |style| style.bg(theme::SURFACE))
        .hover(|style| style.bg(theme::SURFACE))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .on_press(move || ask(&|file| store.select_commit_file(&file.path)))
        .child(parts::path_cell(path, selected))
        .child(parts::kind_cell(kind));

    ui::subject_menu(face)
        .child(ui::menu_row("Open", move || {
            ask(&|file| store.select_commit_file(&file.path))
        }))
        .child(ui::group_start(ui::menu_row("Copy path", move || {
            ask(&|file| drop(set_clipboard(file.path.clone())))
        })))
}
