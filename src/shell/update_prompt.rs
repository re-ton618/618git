//! The prompt that offers a new version of the app: which one, what
//! changed, and a row of cells that say what happens to it: Ignore, Restart
//! later, Install now. Its head fills as the version downloads. Escape and
//! a press outside close it and answer nothing; Settings opens it again.

use nsh_core::{LineHeight, prelude::*};

use crate::{
    theme,
    ui::{self, Tone},
    updates::{State, Step, Then, Updates},
};

const PANEL_WIDTH: Points = px(480.0);
const PADDING: Points = px(12.0);
const HEADLINE_TEXT_SIZE: Points = px(13.0);
/// The column of the download's percentage: room for `100%`.
const SHARE_WIDTH: Points = px(30.0);
const NOTES_MAX_HEIGHT: Points = px(280.0);
const NOTES_GAP: Points = px(6.0);

/// The prompt, while there is a version to offer.
pub(super) fn prompt(updates: Updates) -> impl IntoElement {
    let open = computed(move || {
        updates
            .state
            .with(|state| state.prompt && state.release.is_some())
    });
    when(open, move || panel(updates))
}

/// What the cells can do with the update: they are only made again when
/// this changes, not with every figure of a download.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// It can be put off, installed or ignored.
    Offered,
    Installing,
    Failed,
}

fn panel(updates: Updates) -> impl IntoElement {
    let state = updates.state;
    // What it offers stays while it is open.
    let release = state
        .with_untracked(|state| state.release.clone())
        .unwrap_or_default();
    let installable = release.installable;
    let phase = computed(move || {
        state.with(|state| match state.step {
            Step::Installing => Phase::Installing,
            Step::Failed(_) => Phase::Failed,
            _ => Phase::Offered,
        })
    });

    let figures_said = move || state.with(|state| figures(&state.step));
    let share_said = move || state.with(|state| share(&state.step));
    let head = view()
        .relative()
        .w_full()
        .flex_none()
        .role(AccessibilityRole::Progressbar)
        .child(ui::progress_fill(move || {
            state.with(|state| fraction(&state.step))
        }))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(PADDING)
                .p(PADDING)
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex_col()
                        .child(
                            text(format!("{} {} is available", release.name, release.version))
                                .text_size(HEADLINE_TEXT_SIZE)
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            text(format!("You have {}", release.current))
                                .line_height(LineHeight::Multiple(1.5))
                                .text_color(theme::TEXT_MUTED),
                        ),
                )
                .child(
                    text(figures_said)
                        .flex_none()
                        .number_of_lines(1)
                        .tabular_nums()
                        .text_color(theme::TEXT_MUTED)
                        .style_when(move || figures_said().is_empty(), |style| style.hidden()),
                )
                .child(
                    text(share_said)
                        .w(SHARE_WIDTH)
                        .flex_none()
                        .text_right()
                        .number_of_lines(1)
                        .tabular_nums()
                        .style_when(move || share_said().is_empty(), |style| style.hidden()),
                ),
        );

    let notes = scroll()
        .w_full()
        .max_h(NOTES_MAX_HEIGHT)
        .border_t_1()
        .border_color(theme::BORDER)
        .bg(theme::BACKGROUND)
        .child(notes_view(release.notes.as_deref()));

    // What becomes of the update, between the cells: a failure is whole in
    // its tooltip.
    let said = move || state.with(outcome);
    let status = view()
        .h_full()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .px(PADDING)
        .text_color(move || {
            if phase.get() == Phase::Failed {
                theme::DANGER.get()
            } else {
                theme::TEXT_MUTED.get()
            }
        })
        .tooltip(
            ui::hint(said).style_when(move || phase.get() != Phase::Failed, |style| style.hidden()),
        )
        .child(text(said).flex_1().min_w(px(0.0)).truncate());

    let ignore = dynamic(move || {
        (phase.get() != Phase::Installing).then(|| {
            ui::button("Ignore", Tone::Quiet)
                .flex_none()
                .border_r_1()
                .border_color(theme::BORDER)
                .label("Ignore this version")
                .test_id("update-ignore")
                .on_press(move || updates.ignore())
        })
    });
    let cell = |says: &'static str, tone: Tone, id: &'static str| {
        ui::button(says, tone)
            .flex_none()
            .border_l_1()
            .border_color(theme::BORDER)
            .test_id(id)
    };
    let actions = dynamic(move || match phase.get() {
        Phase::Offered if !installable => vec![
            cell("Later", Tone::Normal, "update-later").on_press(move || updates.close()),
            cell("Open download page", Tone::Accent, "update-open").on_press(move || {
                updates.download();
                updates.close();
            }),
        ],
        Phase::Offered => vec![
            cell("Restart later", Tone::Normal, "update-later")
                .label("Install the update when you quit 618git")
                .on_press(move || updates.later()),
            cell("Install now", Tone::Accent, "update-install")
                .label("Install the update and restart 618git")
                .on_press(move || updates.install_now()),
        ],
        Phase::Installing => Vec::new(),
        Phase::Failed => vec![
            cell("Close", Tone::Normal, "update-later").on_press(move || updates.close()),
            cell("Try again", Tone::Accent, "update-retry").on_press(move || updates.download()),
        ],
    });
    let cells = view()
        .h(ui::ROW_HEIGHT + ui::EDGE)
        .w_full()
        .flex_none()
        .flex_row()
        .border_t_1()
        .border_color(theme::BORDER)
        .child(ignore)
        .child(status)
        .child(actions);

    ui::modal(
        "Software update",
        PANEL_WIDTH,
        move || updates.close(),
        view()
            .test_id("update-prompt")
            .w_full()
            .flex_col()
            .child(head)
            .child(notes)
            .child(cells),
    )
}

/// What becomes of the update, where the cells do not say it.
fn outcome(state: &State) -> String {
    match (&state.step, state.then) {
        (Step::Downloading { .. }, Then::Relaunch) => "Restarts once downloaded".to_owned(),
        (Step::Ready, Then::Relaunch) => "Restarts once Git is done".to_owned(),
        (Step::Installing, _) => "Installing…".to_owned(),
        (Step::Failed(error), _) => format!("The update failed: {error}"),
        _ => String::new(),
    }
}

/// A download's figures: `3.2 MB of 18.4 MB  ·  2.1 MB/s`, what is not
/// known yet left out.
pub(super) fn figures(step: &Step) -> String {
    let Step::Downloading {
        received,
        total,
        rate,
    } = *step
    else {
        return String::new();
    };
    let megabytes = |bytes: u64| format!("{:.1} MB", bytes as f64 / 1_000_000.0);
    let mut said = megabytes(received);
    if let Some(total) = total {
        said = format!("{said} of {}", megabytes(total));
    }
    if rate > 0 {
        said = format!("{said}  ·  {}/s", megabytes(rate));
    }
    said
}

/// A download's share: `42%`, while its total is known.
pub(super) fn share(step: &Step) -> String {
    match (step, fraction(step)) {
        (Step::Downloading { .. }, Some(fraction)) => format!("{:.0}%", fraction * 100.0),
        _ => String::new(),
    }
}

/// How much of the download is here, 0 to 1: none while its total is not
/// known or nothing downloads, all once it is downloaded.
pub(super) fn fraction(step: &Step) -> Option<f32> {
    match *step {
        Step::Downloading {
            received,
            total: Some(total),
            ..
        } if total > 0 => Some((received.min(total) as f64 / total as f64) as f32),
        Step::Ready | Step::Installing => Some(1.0),
        _ => None,
    }
}

/// What changed: the notes' headings, their items behind a bullet, and
/// their paragraphs.
fn notes_view(notes: Option<&str>) -> View {
    let blocks = notes.map(blocks).unwrap_or_default();
    let line = |says: String| {
        text(says)
            .flex_1()
            .min_w(px(0.0))
            .line_height(LineHeight::Multiple(1.5))
            .selectable(true)
    };
    let column = view().w_full().flex_col().p(PADDING).gap(NOTES_GAP);
    if blocks.is_empty() {
        return column.child(
            text("No notes were published with this version.").text_color(theme::TEXT_MUTED),
        );
    }
    column.children(blocks.into_iter().map(|block| {
        let row = view().w_full().flex_none().flex_row().gap(NOTES_GAP);
        match block {
            Block::Heading(says) => row.child(line(says).font_weight(FontWeight::SEMIBOLD)),
            Block::Item(says) => row
                .child(
                    text("•")
                        .flex_none()
                        .line_height(LineHeight::Multiple(1.5))
                        .text_color(theme::ACCENT),
                )
                .child(line(says)),
            Block::Text(says) => row.child(line(says).text_color(theme::TEXT_MUTED)),
        }
    }))
}

/// A block of the notes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Block {
    Heading(String),
    Item(String),
    Text(String),
}

/// The notes' blocks: a line each, blank lines and rules dropped,
/// Markdown's marks taken off what they mark.
fn blocks(notes: &str) -> Vec<Block> {
    notes
        .lines()
        .map(str::trim)
        .filter(|line| !line.chars().all(|mark| matches!(mark, '-' | '*' | '_')))
        .map(|line| {
            if line.starts_with('#') {
                Block::Heading(plain(line.trim_start_matches('#').trim()))
            } else if let Some(item) = ["- ", "* ", "+ "]
                .iter()
                .find_map(|bullet| line.strip_prefix(bullet))
            {
                Block::Item(plain(item.trim()))
            } else {
                Block::Text(plain(line))
            }
        })
        .collect()
}

/// `text` without its emphasis and code marks, its links their text.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let link = after
            .split_once("](")
            .and_then(|(label, tail)| Some((label, tail.split_once(')')?.1)));
        if let Some((label, tail)) = link {
            out.push_str(label);
            rest = tail;
        } else {
            out.push('[');
            rest = after;
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace("__", "").replace('`', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notes_read_as_headings_items_and_text_without_their_marks() {
        let notes = "## What's new\n\n- **Faster** lists\n* See [the docs](https://x.y/z) for `git`\n---\nThanks!";
        assert_eq!(
            blocks(notes),
            [
                Block::Heading("What's new".into()),
                Block::Item("Faster lists".into()),
                Block::Item("See the docs for git".into()),
                Block::Text("Thanks!".into()),
            ]
        );
        assert_eq!(plain("a [b] c"), "a [b] c");
    }

    #[test]
    fn a_download_reads_in_megabytes_and_fills_the_head() {
        let at = |received, total, rate| Step::Downloading {
            received,
            total,
            rate,
        };
        let half = at(3_200_000, Some(6_400_000), 2_100_000);
        assert_eq!(figures(&half), "3.2 MB of 6.4 MB  ·  2.1 MB/s");
        assert_eq!(fraction(&half), Some(0.5));
        assert_eq!(share(&half), "50%");
        let unknown = at(512_000, None, 0);
        assert_eq!(figures(&unknown), "0.5 MB");
        assert_eq!((fraction(&unknown), share(&unknown)), (None, String::new()));
        assert_eq!(fraction(&at(0, Some(0), 0)), None);
        assert_eq!(fraction(&Step::Ready), Some(1.0));
        assert_eq!(fraction(&Step::Found), None);
    }
}
