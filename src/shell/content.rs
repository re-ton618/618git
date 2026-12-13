//! The content: the region beside the sidebar, which shows what is picked
//! there. For the Changes tab, the diff of the selected file. For the
//! History tab, the opened commit: what it says, the files it changed, and
//! the diff of the one picked among them. For the Stashes tab, the opened
//! stash, which is a commit and shows as one. A file's diff can give way to
//! its blame: who last changed each of its lines.

use std::rc::Rc;

use nsh_core::prelude::*;

use super::{blame, diff, folder, parts};
use crate::{
    format,
    git::{CommitDetail, CommitFile, Side},
    store::{DiffState, Store, Tab},
    theme,
    ui::{self, RowMenu, RowScroll, Tone, Voice},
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
/// A cell of the choice between a file's two changes: both as wide as the
/// longer name written out.
const SIDE_WIDTH: Points = px(76.0);
/// A cell of the choice between a file's diff and its blame.
const VIEW_WIDTH: Points = px(60.0);

pub(super) fn content(store: Store) -> View {
    let hidden_unless = move |tab: Tab| move || store.tab.get() != tab;
    parts::region()
        .test_id("content")
        .flex_1()
        .min_w(px(0.0))
        .child(changes(store).style_when(hidden_unless(Tab::Changes), |style| style.hidden()))
        .child(
            opened(store, Shown::commit(store))
                .style_when(hidden_unless(Tab::History), |style| style.hidden()),
        )
        .child(
            opened(store, Shown::stash(store))
                .style_when(hidden_unless(Tab::Stashes), |style| style.hidden()),
        )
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
            move || {
                added()
                    .map(|count| format!("+{}", format::grouped(count)))
                    .unwrap_or_default()
            },
            theme::ADDED,
        )
        .label(move || {
            format!(
                "{} added",
                format::counted(added().unwrap_or(0) as usize, "line")
            )
        })
        .style_when(move || added().is_none(), |style| style.hidden()),
        parts::header_figure(
            move || {
                removed()
                    .map(|count| format!("−{}", format::grouped(count)))
                    .unwrap_or_default()
            },
            theme::REMOVED,
        )
        .label(move || {
            format!(
                "{} removed",
                format::counted(removed().unwrap_or(0) as usize, "line")
            )
        })
        .style_when(move || removed().is_none(), |style| style.hidden()),
    ]
}

/// The Changes tab's content: the selected file's path over its diff.
fn changes(store: Store) -> View {
    let state = move || store.diff.get();
    // Nothing changed: the folder's ways out of the app take the diff's
    // place.
    let none = computed(move || store.status.with(|status| status.files.is_empty()));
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
                .child(view_cells(store, move || {
                    store.selected.with(Option::is_some)
                }))
                // What is about the diff goes while the blame shows.
                .child(
                    view()
                        .h_full()
                        .flex_none()
                        .flex_row()
                        .style_when(move || store.blaming.get(), |style| style.hidden())
                        .child(picked_cells(store))
                        .child(side_cells(store))
                        // The picked lines' cells take the figures' room.
                        .child(
                            view()
                                .h_full()
                                .flex_none()
                                .flex_row()
                                .style_when(
                                    move || store.picked.with(|picked| !picked.is_empty()),
                                    |style| style.hidden(),
                                )
                                .children(figures(state)),
                        ),
                ),
        )
        .child(
            diff::pane(
                state,
                // A file's two changes are two diffs: each starts at its top.
                move || {
                    store
                        .selected
                        .get()
                        .map(|path| format!("{:?} {path}", store.shown_side()))
                },
                "Select a changed file to see what changed in it.",
                Some(store),
            )
            .style_when(
                move || store.blaming.get() || none.get(),
                |style| style.hidden(),
            ),
        )
        .child(folder::body(store).style_when(move || !none.get(), |style| style.hidden()))
        .child(dynamic(move || {
            (store.blaming.get() && store.tab.get() == Tab::Changes).then(|| blame::pane(store))
        }))
}

/// The choice between the diff of the file shown and its blame, which
/// shows while there is a file (`has_file`).
fn view_cells(store: Store, has_file: impl Fn() -> bool + Copy + 'static) -> View {
    let cell = |blaming: bool, says: &'static str, id: &'static str, hint: &'static str| {
        ui::segment(says, move || store.blaming.get() == blaming)
            .w(VIEW_WIDTH)
            .flex_none()
            .border_l_1()
            .border_color(theme::BORDER)
            .hover(|style| style.bg(theme::BACKGROUND))
            .test_id(id)
            .tooltip(ui::hint(move || hint.to_owned()))
            .on_press(move || store.set_blaming(blaming))
    };
    view()
        .h_full()
        .flex_none()
        .flex_row()
        .style_when(move || !has_file(), |style| style.hidden())
        .child(cell(false, "Diff", "view-diff", "What changed in the file"))
        .child(cell(
            true,
            "Blame",
            "view-blame",
            "Who last changed each line of the file",
        ))
}

/// The cells that show while lines of the diff are picked: the one that
/// stages them (or unstages them, where the staged change shows), and the
/// `×` that lets go of them.
fn picked_cells(store: Store) -> View {
    let count = computed(move || store.picked.with(|picked| picked.len()));
    let says = move || {
        let does = match store.diff.get() {
            DiffState::Ready(diff) if diff.side == Some(Side::Staged) => "Unstage",
            _ => "Stage",
        };
        format!("{does} {}", format::counted(count.get(), "line"))
    };
    view()
        .h_full()
        .flex_none()
        .flex_row()
        .style_when(move || count.get() == 0, |style| style.hidden())
        .child(
            ui::button(says, Tone::Accent)
                .flex_none()
                .border_l_1()
                .border_color(theme::BORDER)
                .hover(|style| style.bg(theme::BACKGROUND))
                .test_id("apply-picked")
                .on_press(move || store.apply_picked()),
        )
        .child(
            view()
                .h_full()
                .w(ui::HEADER_HEIGHT)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .border_l_1()
                .border_color(theme::BORDER)
                .text_color(theme::TEXT_FAINT)
                .role(AccessibilityRole::Button)
                .label("Let go of the picked lines")
                .test_id("unpick")
                .transition_colors()
                .hover(|style| style.bg(theme::BACKGROUND).text_color(theme::TEXT))
                .active(|style| style.bg(theme::BORDER))
                .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
                .tooltip(ui::hint(|| "Let go of the picked lines".to_owned()))
                .on_press(move || store.unpick())
                .child(text("×")),
        )
}

/// The choice between a file's two changes, which shows while it has both:
/// what is not staged yet, and what is.
fn side_cells(store: Store) -> View {
    let cell = |side: Side, says: &'static str, id: &'static str, hint: &'static str| {
        ui::segment(says, move || store.shown_side() == side)
            .w(SIDE_WIDTH)
            .flex_none()
            .border_l_1()
            .border_color(theme::BORDER)
            .hover(|style| style.bg(theme::BACKGROUND))
            .test_id(id)
            .tooltip(ui::hint(move || hint.to_owned()))
            .on_press(move || store.show_side(side))
    };
    view()
        .h_full()
        .flex_none()
        .flex_row()
        .style_when(move || !store.has_both_sides(), |style| style.hidden())
        .child(cell(
            Side::Unstaged,
            "Unstaged",
            "side-unstaged",
            "What the file has that is not staged yet",
        ))
        .child(cell(
            Side::Staged,
            "Staged",
            "side-staged",
            "What of the file is staged for the next commit",
        ))
}

/// What an opened commit's view shows, and where it keeps it: the History
/// tab's commit, or the Stashes tab's stash.
#[derive(Clone, Copy)]
struct Shown {
    detail: Signal<Option<Rc<CommitDetail>>>,
    /// The file of it whose diff shows, and what picks another.
    file: Signal<Option<String>>,
    select: fn(Store, &str),
    diff: Signal<DiffState>,
    /// It is a stash: named so, and said so where there is none.
    stash: bool,
}

impl Shown {
    fn commit(store: Store) -> Self {
        Self {
            detail: store.detail,
            file: store.commit_file,
            select: |store, path| store.select_commit_file(path),
            diff: store.commit_diff,
            stash: false,
        }
    }

    fn stash(store: Store) -> Self {
        Self {
            detail: store.stash_detail,
            file: store.stash_file,
            select: |store, path| store.select_stash_file(path),
            diff: store.stash_diff,
            stash: true,
        }
    }
}

/// The History tab's content, and the Stashes tab's: the opened commit.
fn opened(store: Store, shown: Shown) -> View {
    let state = move || shown.diff.get();
    // A stash's files have no blame of their own.
    let blaming = move || !shown.stash && store.blaming.get();
    let title = move || {
        shown.file.get().unwrap_or_else(|| {
            match (shown.stash, shown.detail.with(|detail| detail.is_some())) {
                (false, true) => "Commit",
                (false, false) => "History",
                (true, true) => "Stash",
                (true, false) => "Stashes",
            }
            .to_owned()
        })
    };
    let narrow = computed(|| window().width.0 < NARROW_BELOW);
    let header = dynamic(move || {
        let Some(detail) = shown.detail.get() else {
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
        [commit_header(&detail, narrow, shown.stash).into_element()]
            .into_iter()
            .chain(message.map(IntoElement::into_element))
            .collect::<Vec<_>>()
    });
    let nothing = dynamic(move || {
        shown.detail.with(|detail| detail.is_none()).then(|| {
            let said = if shown.stash {
                "Select a stash to see what it holds."
            } else {
                "Select a commit to see what it changed."
            };
            ui::strip(said, Voice::Plain)
        })
    });
    view()
        .flex_1()
        .min_h(px(0.0))
        .flex_col()
        .child({
            let bar = parts::header().child(parts::header_title(title));
            // A stash's files have no blame of their own.
            let bar = if shown.stash {
                bar
            } else {
                bar.child(view_cells(store, move || shown.file.with(Option::is_some)))
            };
            bar.child(
                view()
                    .h_full()
                    .flex_none()
                    .flex_row()
                    .style_when(blaming, |style| style.hidden())
                    .children(figures(state)),
            )
        })
        .child(header)
        .child(nothing)
        .child(dynamic(move || {
            let narrow = narrow.get();
            untracked(|| {
                let split = view()
                    .flex_1()
                    .min_h(px(0.0))
                    .style_when(
                        move || shown.detail.with(|detail| detail.is_none()),
                        |style| style.hidden(),
                    )
                    .child(commit_files(store, shown, narrow))
                    .child(
                        diff::pane(
                            state,
                            move || shown.file.get(),
                            if shown.stash {
                                "This stash holds no files."
                            } else {
                                "This commit changed no files."
                            },
                            None,
                        )
                        .style_when(blaming, |style| style.hidden()),
                    )
                    .child(dynamic(move || {
                        (blaming() && store.tab.get() == Tab::History).then(|| blame::pane(store))
                    }));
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
fn commit_header(detail: &Rc<CommitDetail>, narrow: bool, stash: bool) -> View {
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
        .child(stat("FILES", format::grouped(detail.files.len())))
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
            // A stash is a commit of several parents too, but no merge.
            ui::tag(if stash {
                "STASH"
            } else if commit.parents.len() > 1 {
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
fn commit_files(store: Store, shown: Shown, narrow: bool) -> impl IntoElement {
    let files = computed(move || {
        shown
            .detail
            .with(|detail| detail.as_ref().map(|detail| detail.files.clone()))
            .unwrap_or_default()
    });
    let count = move || files.with(|files| files.len());
    let rows = element_ref();
    let scroll = RowScroll::new(rows, LINE, count);
    let menu = RowMenu::new();
    let list = scroll
        .drive(list(count, move |at| {
            commit_file(store, shown, menu, files, at)
        }))
        .element_ref(&rows)
        .estimated_item_size(LINE);
    let frame = scroll
        .frame(view().flex_none(), list, "Scroll the commit's files")
        .test_id("commit-files")
        .border_color(theme::BORDER);
    let frame = if narrow {
        frame.w_full().h(FILES_HEIGHT_NARROW).border_b_1()
    } else {
        frame.w(FILES_WIDTH).h_full().border_r_1()
    };
    menu.around(frame, scroll, move |row| {
        let path = files.with_untracked(|files| files.get(row).map(|file| file.path.clone()));
        let Some(path) = path else {
            return Vec::new();
        };
        let (copied, traced) = (path.clone(), path.clone());
        vec![
            ui::menu_row("Open", move || (shown.select)(store, &path)),
            ui::group_start(ui::menu_row("Copy path", move || {
                drop(set_clipboard_text(copied.clone()));
            })),
            ui::menu_row("File history", move || store.show_file_history(&traced)),
        ]
    })
}

/// A cell of the commit's files: it shows whichever file it is given.
fn commit_file(
    store: Store,
    shown: Shown,
    menu: RowMenu,
    files: Memo<Vec<CommitFile>>,
    at: Position,
) -> impl IntoElement {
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
            && shown
                .file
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
        .on_press(move || ask(&|file| (shown.select)(store, &file.path)))
        .child(parts::path_cell(path, selected))
        .child(parts::kind_cell(kind));

    menu.row(face, at)
}
