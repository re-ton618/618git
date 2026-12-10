//! The History tab: the commits behind what is checked out, the newest
//! first, a line each, under the field that searches them. More are read
//! as the list nears its end.

use std::time::Duration;

use nsh_core::prelude::*;

use crate::{
    format,
    git::{self, Commit, GraphRow, MOST_LANES},
    store::Store,
    theme,
    ui::{self, MenuRow, RowMenu, RowScroll, Tone, Voice},
};

/// How long a search runs before the field says it is searching: one that
/// answers sooner shows its commits and nothing else.
const SLOW_SEARCH: Duration = Duration::from_millis(250);
/// A commit's line: its summary over who made it and when, and its line.
const LINE: Points = px(41.0);
const LINE_PADDING: Points = px(10.0);
/// The room between the two lines of text, and between a line's text and
/// the note at its far edge.
const TEXT_GAP: Points = px(2.0);
const NOTE_GAP: Points = px(8.0);
const SUMMARY_TEXT_SIZE: Points = px(12.0);
const NOTE_TEXT_SIZE: Points = px(10.0);
/// The most room the branches and tags on a commit take before they are
/// cut.
const REFS_MAX_WIDTH: Points = px(150.0);
/// The cell that makes the tag named in the entry row.
const ACTION_WIDTH: Points = px(60.0);
/// The graph's lanes: each this wide, its line this thick and this far in
/// (a whole point, so that the line is sharp).
const LANE: f32 = 12.0;
const LANE_STROKE: f32 = 1.0;
const LANE_INSET: f32 = 5.0;
/// A node is a square around its lane's line: it reaches this far past the
/// line on every side.
const NODE_REACH: f32 = 3.0;
const NODE: f32 = LANE_STROKE + 2.0 * NODE_REACH;
/// Where the line across the middle of a commit's line is, from its top.
const MIDDLE: f32 = (LINE.0 - LANE_STROKE) / 2.0;
/// The colors of the lanes, the first lane's first, over again past the
/// last.
const LANE_ROLES: [theme::Role; 5] = [
    theme::ACCENT,
    theme::SUCCESS,
    theme::WARNING,
    theme::DANGER,
    theme::TEXT_MUTED,
];

pub(super) fn body(store: Store) -> View {
    let count = computed(move || store.commits.with(|commits| commits.len()));
    let lanes_wide = computed(move || store.graph.with(|graph| graph.width));
    let rows = element_ref();
    let scroll = RowScroll::new(rows, LINE, move || count.get());
    let menu = RowMenu::new();
    // Another search's commits are seen from the first.
    effect(move || {
        if store.history_fresh.get() > 0 {
            untracked(|| scroll.to(0.0));
        }
    });
    let list = scroll
        .drive(list(
            move || count.get(),
            move |at| line(store, menu, lanes_wide, at),
        ))
        .element_ref(&rows)
        .estimated_item_size(LINE)
        .keys(move || {
            store.commits.with(|commits| {
                commits
                    .iter()
                    .map(|commit| ui::row_key(&commit.id))
                    .collect::<Vec<_>>()
            })
        })
        .empty(ui::strip(
            move || {
                if store.searching.get() {
                    "Searching…"
                } else if store.history_filter.with(|filter| filter.is_empty()) {
                    "No commits yet."
                } else {
                    "No commit matches."
                }
                .to_owned()
            },
            Voice::Plain,
        ))
        // The engine asks for the next page as the rows near their end,
        // wherever the offset came from: the app's scroll commands too.
        .on_load_more(move || store.load_more_history());
    let list = scroll
        .frame(view().flex_1().min_h(px(0.0)), list, "Scroll the history")
        .test_id("history-list");
    let list = menu.around(list, scroll, move |row| commit_menu(store, row));

    view()
        .test_id("history")
        .flex_1()
        .min_h(px(0.0))
        .flex_col()
        .child(search(store))
        .child(list)
        .child(dynamic(move || {
            store.tagging.get().map(|id| tag_entry(store, &id))
        }))
}

/// The row under the list that names a tag on the commit `id`, with the
/// cell that makes it and the `×` that does not.
fn tag_entry(store: Store, id: &str) -> View {
    let name = signal(String::new());
    let blank = move || name.with(|name| name.trim().is_empty());
    let create = move || {
        if untracked(|| store.waiting() || blank()) {
            return;
        }
        store.create_tag(&name.get_untracked());
    };
    view()
        .h(ui::ROW_HEIGHT + ui::EDGE)
        .w_full()
        .flex_none()
        .flex_row()
        .border_t_1()
        .border_color(theme::BORDER)
        .test_id("tag-entry")
        .child(
            ui::text_field(name)
                .flex_1()
                .placeholder(format!("Tag name for {}", git::short_id(id)))
                .label("Tag name")
                .test_id("tag-name")
                .auto_focus(true)
                .on_submit(move |_: &str| create()),
        )
        .child(
            ui::button("Create", Tone::Accent)
                .w(ACTION_WIDTH)
                .flex_none()
                .justify_center()
                .border_l_1()
                .border_color(theme::BORDER)
                .label("Create the tag")
                .test_id("tag-create")
                .disabled(move || store.waiting() || blank())
                .on_press(create),
        )
        .child(
            ui::button("×", Tone::Quiet)
                .w(ui::ROW_HEIGHT)
                .flex_none()
                .justify_center()
                .border_l_1()
                .border_color(theme::BORDER)
                .label("Do not tag")
                .test_id("tag-cancel")
                .on_press(move || store.cancel_tag()),
        )
}

/// The field that searches the history: text in the messages, and terms
/// that narrow it (`author:`, `after:`, `before:`, `path:`) or list
/// another branch's (`branch:`). It applies as it is typed, once the typing
/// pauses, and at once on Return.
fn search(store: Store) -> View {
    let idle = move || {
        store.history_query.with(String::is_empty)
            && store.history_filter.with(|filter| filter.is_empty())
    };
    // Said only once the search takes a while; the wait is the effect's,
    // so it ends with the search.
    let slow = signal(false);
    effect(move || {
        if store.searching.get() {
            set_timeout(SLOW_SEARCH, move || {
                if store.searching.get_untracked() {
                    slow.set(true);
                }
            });
        } else {
            slow.set(false);
        }
    });
    view()
        .h(ui::ROW_HEIGHT + ui::EDGE)
        .w_full()
        .flex_none()
        .flex_row()
        .border_b_1()
        .border_color(theme::BORDER)
        .child(
            ui::text_field(store.history_query)
                .flex_1()
                .placeholder("Search: text author: after: before: path: branch:")
                .label("Search the history")
                .test_id("history-search")
                .on_change(move |_: &str| store.search_history_soon())
                .on_submit(move |_: &str| store.search_history()),
        )
        .child(dynamic(move || {
            slow.get().then(|| {
                view()
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .px(LINE_PADDING)
                    .test_id("history-searching")
                    .child(
                        text("Searching…")
                            .text_size(NOTE_TEXT_SIZE)
                            .text_color(theme::TEXT_MUTED),
                    )
            })
        }))
        .child(
            ui::button("×", Tone::Quiet)
                .w(ui::ROW_HEIGHT)
                .flex_none()
                .justify_center()
                .border_l_1()
                .border_color(theme::BORDER)
                .label("Clear the search")
                .test_id("history-search-clear")
                .style_when(idle, |style| style.hidden())
                .on_press(move || store.clear_history_search()),
        )
}

/// A cell of the list: it shows whichever commit it is given. A line with
/// its bottom edge, the opened one on the surface with its summary in the
/// accent. A press opens it; the secondary button opens the list's menu
/// about it ([`commit_menu`]).
fn line(store: Store, menu: RowMenu, lanes_wide: Memo<u8>, at: Position) -> impl IntoElement {
    let commit = computed(move || {
        store
            .commits
            .with(|commits| commits.get(at.index()).cloned())
    });
    let of = move |field: fn(&Commit) -> String| {
        move || commit.with(|commit| commit.as_ref().map(field).unwrap_or_default())
    };
    let opened = move || {
        let id = commit.with(|commit| commit.as_ref().map(|commit| commit.id.clone()));
        id.is_some() && id == store.commit.get()
    };
    // The commit the cell shows when it is asked about, not when it was
    // made.
    let ask = move |about: &dyn Fn(&Commit)| {
        if let Some(commit) = commit.get_untracked() {
            about(&commit);
        }
    };

    let summary = of(|commit| commit.summary.clone());
    let first = view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(NOTE_GAP)
        .child(
            text(summary)
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(SUMMARY_TEXT_SIZE)
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if opened() {
                        theme::ACCENT.get()
                    } else {
                        theme::TEXT.get()
                    }
                }),
        )
        .child(
            text(of(|commit| commit.short_id().to_owned()))
                .flex_none()
                .tabular_nums()
                .text_size(NOTE_TEXT_SIZE)
                .text_color(theme::TEXT_FAINT),
        );
    let second = view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(NOTE_GAP)
        .child(
            text(of(|commit| {
                format!(
                    "{} · {}",
                    commit.author,
                    format::ago(format::now(), commit.time)
                )
            }))
            .flex_1()
            .min_w(px(0.0))
            .truncate()
            .text_size(NOTE_TEXT_SIZE)
            .text_color(theme::TEXT_MUTED),
        )
        .child(
            text(of(|commit| commit.refs.join(", ")))
                .flex_none()
                .max_w(REFS_MAX_WIDTH)
                .number_of_lines(1)
                .text_size(NOTE_TEXT_SIZE)
                .text_color(theme::TEXT_FAINT),
        );

    let row = computed(move || {
        store
            .graph
            .with(|graph| graph.rows.get(at.index()).copied())
    });
    let lanes = canvas(move || paint(row.get()))
        .h(LINE)
        .w(move || px(f32::from(lanes_wide.get()) * LANE))
        .flex_none();
    // The line under the text starts after the lanes: they run unbroken
    // from one line to the next.
    let words = view()
        .h_full()
        .flex_1()
        .min_w(px(0.0))
        .flex_col()
        .justify_center()
        .gap(TEXT_GAP)
        .px(LINE_PADDING)
        .border_b_1()
        .border_color(theme::BORDER)
        .child(first)
        .child(second);

    let face = view()
        .h(LINE)
        .w_full()
        .flex_row()
        .role(AccessibilityRole::Button)
        .label(move || format!("Commit {}", summary()))
        .accessibility_state(move || AccessibilityState {
            selected: opened(),
            ..Default::default()
        })
        .transition_colors()
        .style_when(opened, |style| style.bg(theme::SURFACE))
        .hover(|style| style.bg(theme::SURFACE))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .tooltip(ui::hint(summary))
        .on_press(move || ask(&|commit| store.open_commit(&commit.id)))
        .child(lanes)
        .child(words);

    menu.row(face, at)
}

/// The lanes of a line of the graph: square nodes on lines of one point,
/// which fork and join at right angles, each lane in its own color. A node
/// in a lane past the last one drawn is not drawn: what joins it runs off
/// the lanes' far edge.
fn paint(row: Option<GraphRow>) -> Painter {
    let mut painter = Painter::new();
    let Some(row) = row else { return painter };
    let x = |lane: usize| lane as f32 * LANE + LANE_INSET;
    let color = |lane: usize| nsh_core::element::color(LANE_ROLES[lane % LANE_ROLES.len()].get());
    let node = row.lane.map(usize::from);
    let node_x = node.map_or(MOST_LANES as f32 * LANE, x);
    for lane in 0..MOST_LANES {
        let bit = 1 << lane;
        if row.above & bit != 0 {
            painter = painter.fill_style(color(lane)).fill_rect(
                x(lane),
                0.0,
                LANE_STROKE,
                MIDDLE + LANE_STROKE,
            );
        }
        if row.below & bit != 0 {
            painter = painter.fill_style(color(lane)).fill_rect(
                x(lane),
                MIDDLE,
                LANE_STROKE,
                LINE.0 - MIDDLE,
            );
        }
        if row.joins & bit != 0 {
            painter = painter.fill_style(color(lane)).fill_rect(
                x(lane).min(node_x),
                MIDDLE,
                (x(lane) - node_x).abs() + LANE_STROKE,
                LANE_STROKE,
            );
        }
    }
    match node {
        Some(node) => painter.fill_style(color(node)).fill_rect(
            x(node) - NODE_REACH,
            MIDDLE - NODE_REACH,
            NODE,
            NODE,
        ),
        None => painter,
    }
}

/// The rows of the menu about the commit at `row` of the list: that commit
/// from then on, whatever the list goes on to hold there. Another branch's
/// commit (a `branch:` search) is cherry-picked onto what is checked out;
/// one of its own history is reverted; neither while an operation is in
/// progress, which is moved on or given up first. Any is tagged, and its
/// tags pushed.
fn commit_menu(store: Store, row: usize) -> Vec<MenuRow> {
    let commit = store.commits.with_untracked(|commits| {
        let commit = commits.get(row)?;
        Some((
            commit.id.clone(),
            commit.summary.clone(),
            commit.tags.clone(),
        ))
    });
    let Some((id, summary, tags)) = commit else {
        return Vec::new();
    };
    let (opened, copied, applied, tagged) = (id.clone(), id.clone(), id.clone(), id);
    let mut rows = vec![
        ui::menu_row("Open", move || store.open_commit(&opened)),
        ui::group_start(ui::menu_row("Copy commit ID", move || {
            drop(set_clipboard_text(copied.clone()));
        })),
        ui::menu_row("Copy summary", move || {
            drop(set_clipboard_text(summary.clone()));
        }),
    ];
    let (head, has_commits) = store
        .status
        .with_untracked(|status| (status.head.label(), status.head.has_commits()));
    if has_commits && store.operation.with_untracked(Option::is_none) {
        let elsewhere = store
            .history_filter
            .with_untracked(|filter| !filter.branches.is_empty());
        rows.push(ui::group_start(if elsewhere {
            ui::menu_row(format!("Cherry-pick onto {head}"), move || {
                store.cherry_pick(&applied);
            })
        } else {
            ui::menu_row(format!("Revert on {head}"), move || store.revert(&applied))
        }));
    }
    rows.push(ui::group_start(ui::menu_row("Tag…", move || {
        store.ask_tag(&tagged);
    })));
    if let Some(remote) = untracked(|| store.sync_remote()) {
        rows.extend(tags.into_iter().map(|tag| {
            ui::menu_row(format!("Push tag {tag} to {remote}"), move || {
                store.push_tag(&tag);
            })
        }));
    }
    rows
}
