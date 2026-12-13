//! The shared 618 controls: text fields, flat buttons, tooltips, strips
//! (a message's, and the one that shows progress),
//! settings rows ([`form`]), menus ([`menu`]), floating panels ([`panel`]),
//! icons ([`icons`]), the app's scroll bar ([`scrollbar`]) and the long
//! lists' scrolling, which the app drives ([`row_scroll`]).
//!
//! Every screen draws with these and with NSH's primitives, never with an
//! unstyled `nsh_base` part: each of those is wrapped here once, with the
//! 618 states on it (hover `SURFACE`, press `BORDER`, chosen `ACCENT`).

mod form;
mod icons;
mod menu;
mod panel;
mod row_scroll;
mod scrollbar;

pub(crate) use form::{Mark, check_mark, dropdown, label_column_row, segment, select_from};
pub(crate) use icons::Icon;
pub(crate) use menu::{MenuRow, RowMenu, bar_menu, group_start, menu_row, subject_menu};
pub(crate) use panel::{Side, floating_panel};
pub(crate) use row_scroll::{RowScroll, row_key};
pub(crate) use scrollbar::use_app_scrollbars;

use nsh_core::{
    LineHeight,
    element::{Input, input},
    prelude::*,
};

use crate::theme;

/// A form row, and a single-line field in one.
pub(crate) const ROW_HEIGHT: Points = px(36.0);
/// A line of a list.
pub(crate) const LINE_HEIGHT: Points = px(28.0);
/// The cells of a region's header; the header is this and its line.
pub(crate) const HEADER_HEIGHT: Points = px(32.0);
/// Every line in the app is one point wide.
pub(crate) const EDGE: Points = px(1.0);
/// The room between top-level regions, and the window's padding.
pub(crate) const REGION_GAP: Points = px(8.0);
/// A cell's inset, and a strip's.
const CELL_PADDING: Points = px(10.0);
/// The default text.
const TEXT_SIZE: Points = px(11.0);
/// A strip's inset above and below its text.
const STRIP_PADDING_Y: Points = px(5.0);
/// The edge that tells a meaningful strip from a plain one, and its tint.
const STRIP_EDGE: Points = px(3.0);
const STRIP_TINT: f32 = 0.1;
/// The column of a progress line's percentage: room for `100%`.
const SHARE_WIDTH: Points = px(30.0);
/// The tint of a text field's selection over its background.
const SELECTION_TINT: f32 = 0.35;
/// A tooltip: at most 420 wide, inset 6 across and 4 down, 10pt.
const HINT_MAX_WIDTH: Points = px(420.0);
const HINT_PADDING_X: Points = px(6.0);
const HINT_PADDING_Y: Points = px(4.0);
const HINT_TEXT_SIZE: Points = px(10.0);
/// A tag: 9pt, semibold, spaced.
const TAG_TEXT_SIZE: Points = px(9.0);
const TAG_LETTER_SPACING: Points = px(0.8);
/// A multi-line field: three lines at least, then it grows to this.
const TEXT_AREA_MIN_HEIGHT: Points = px(64.0);
const TEXT_AREA_MAX_HEIGHT: Points = px(160.0);
const TEXT_AREA_PADDING_Y: Points = px(8.0);

/// The look every field shares: the cell of its row, with no border of its
/// own, its caret in the accent.
fn field(value: Signal<String>) -> Input {
    input()
        .value(move || value.get())
        .on_change(move |text: &str| value.set(text.to_owned()))
        .min_w(px(0.0))
        .px(CELL_PADDING)
        .text_size(TEXT_SIZE)
        .text_color(theme::TEXT)
        .bg(theme::BACKGROUND)
        .placeholder_color(theme::TEXT_FAINT)
        .caret_color(theme::ACCENT)
        // Windows' text box takes the selection as plain RGB, dropping
        // alpha, so the tint is laid over the field's background up front.
        .selection_color(|| {
            nsh_core::element::color(theme::BACKGROUND.get()).blend(nsh_core::element::color(
                theme::ACCENT.opacity(SELECTION_TINT).get(),
            ))
        })
        .auto_correct(false)
        .auto_capitalize(AutoCapitalize::None)
}

/// A single-line text field bound to `value`.
///
/// The field is controlled: every edit writes `value`, and writing `value`
/// from code (clearing it after a commit) updates the field. Chain
/// `flex_1`, `placeholder`, `label`, `on_submit` onto it as needed.
pub(crate) fn text_field(value: Signal<String>) -> Input {
    field(value).h(ROW_HEIGHT)
}

/// A text field of several lines bound to `value`, which grows with its
/// text between three lines and its most, then scrolls.
pub(crate) fn text_area(value: Signal<String>) -> Input {
    field(value)
        .multiline(true)
        .w_full()
        .min_h(TEXT_AREA_MIN_HEIGHT)
        .max_h(TEXT_AREA_MAX_HEIGHT)
        .py(TEXT_AREA_PADDING_Y)
        .line_height(LineHeight::Multiple(1.5))
}

/// A tooltip's box: `content` in small text on a panel (an element's
/// `.tooltip(..)`): the whole of something cut short, or what an icon-only
/// cell does.
pub(crate) fn hint(content: impl Fn() -> String + 'static) -> View {
    view()
        .max_w(HINT_MAX_WIDTH)
        .px(HINT_PADDING_X)
        .py(HINT_PADDING_Y)
        .bg(theme::PANEL)
        .border_1()
        .border_color(theme::BORDER)
        .text_size(HINT_TEXT_SIZE)
        .text_color(theme::TEXT)
        .child(text(content))
}

/// How a [`button`] reads.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    /// Primary text: ordinary actions.
    Normal,
    /// Accent text: the main action of a view.
    Accent,
    /// Muted text that turns red on hover: a row's remove.
    Quiet,
    /// Red text: confirming something destructive.
    Danger,
}

/// A flat, borderless text cell that fills its row's height, with hover,
/// press, keyboard focus and disabled states. The caller gives it its
/// width, its edge, its `label` where the text does not say enough, its
/// `test_id` and its `on_press`.
pub(crate) fn button(says: impl IntoReactive<SharedString>, tone: Tone) -> View {
    cell(says, tone).h_full()
}

/// A [`button`] beside a strip, in the strip's row: as tall as the strip
/// is, however many lines it runs to.
pub(crate) fn strip_action(says: impl IntoReactive<SharedString>, tone: Tone) -> View {
    cell(says, tone)
}

/// A flat text cell with its states, whose height its row gives it.
fn cell(says: impl IntoReactive<SharedString>, tone: Tone) -> View {
    let color = match tone {
        Tone::Normal => theme::TEXT,
        Tone::Accent => theme::ACCENT,
        Tone::Quiet => theme::TEXT_MUTED,
        Tone::Danger => theme::DANGER,
    };
    view()
        .flex()
        .items_center()
        .px(CELL_PADDING)
        .text_size(TEXT_SIZE)
        .text_color(color)
        .role(AccessibilityRole::Button)
        .transition_colors()
        .hover(move |style| {
            let style = style.bg(theme::SURFACE);
            if tone == Tone::Quiet {
                style.text_color(theme::DANGER)
            } else {
                style
            }
        })
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(EDGE).outline_color(theme::ACCENT))
        .disabled_style(|style| style.opacity(0.5))
        .child(text(says).number_of_lines(1))
}

/// What a [`strip`] is saying.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Voice {
    /// Something to know.
    Plain,
    /// Something being waited for, or that needs a look.
    Waiting,
    /// A failure that ended something.
    Failed,
    /// Something done.
    Passed,
}

impl Voice {
    fn role(self) -> theme::Role {
        match self {
            Self::Plain => theme::TEXT_MUTED,
            Self::Waiting => theme::WARNING,
            Self::Failed => theme::DANGER,
            Self::Passed => theme::SUCCESS,
        }
    }
}

/// A message: a full-width block of the stack it is in, which gives it the
/// stack's line. A meaningful one has a 3pt edge in its color, a 10% tint
/// of it and its text in it.
pub(crate) fn strip(said: impl IntoReactive<SharedString>, voice: Voice) -> View {
    let role = voice.role();
    let strip = view()
        .w_full()
        .flex_none()
        .px(CELL_PADDING)
        .py(STRIP_PADDING_Y)
        .text_size(TEXT_SIZE)
        .text_color(role)
        .role(if voice == Voice::Failed {
            AccessibilityRole::Alert
        } else {
            AccessibilityRole::Text
        })
        .child(text(said).line_height(LineHeight::Multiple(1.5)));
    if voice == Voice::Plain {
        strip
    } else {
        strip
            .border_l(STRIP_EDGE)
            .border_l_color(role)
            .bg(role.opacity(STRIP_TINT))
    }
}

/// How far something long is, as a strip: its fill is a tint of the accent
/// up to `fraction` of its width (none while that is not known), and `said`
/// says the rest, the figure included.
/// How far something long is, as a strip: its fill is a tint of the accent
/// up to `fraction` of its width (none while that is not known), under
/// its `lines`, each a [`progress_line`].
pub(crate) fn progress(
    lines: impl IntoIterator<Item = View>,
    fraction: impl Fn() -> Option<f32> + 'static,
) -> View {
    view()
        .relative()
        .w_full()
        .flex_none()
        .role(AccessibilityRole::Progressbar)
        .child(
            view()
                .absolute()
                .top(px(0.0))
                .bottom(px(0.0))
                .left(px(0.0))
                .w(move || relative(fraction().unwrap_or(0.0).clamp(0.0, 1.0)))
                .bg(theme::ACCENT.opacity(STRIP_TINT)),
        )
        .child(
            view()
                .w_full()
                .flex_col()
                .px(CELL_PADDING)
                .py(STRIP_PADDING_Y)
                .text_size(TEXT_SIZE)
                .text_color(theme::TEXT_MUTED)
                .children(lines),
        )
}

/// A line of a progress strip, never wrapped: what is going on at its
/// left, cut short where it is long, and its figures at its right. A
/// `share` (a percentage) takes a column of its own at the right edge, so
/// that it stands still as it counts; where there is none, the figures
/// reach the edge.
pub(crate) fn progress_line(
    what: impl IntoReactive<SharedString>,
    figures: impl IntoReactive<SharedString>,
    share: impl Fn() -> String + Copy + 'static,
) -> View {
    let line = |says: Text| {
        says.number_of_lines(1)
            .line_height(LineHeight::Multiple(1.5))
    };
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(CELL_PADDING)
        .child(
            line(text(what))
                .flex_1()
                .min_w(px(0.0))
                .text_color(theme::TEXT),
        )
        .child(line(text(figures)).flex_none().text_right().tabular_nums())
        .child(
            line(text(share))
                .w(SHARE_WIDTH)
                .flex_none()
                .text_right()
                .tabular_nums()
                .text_color(theme::TEXT)
                .style_when(move || share().is_empty(), |style| style.hidden()),
        )
}

/// A tag: a 9pt uppercase label, semibold and spaced, in the color of its
/// cell.
pub(crate) fn tag(says: impl IntoReactive<SharedString>) -> Text {
    text(says)
        .text_size(TAG_TEXT_SIZE)
        .font_weight(FontWeight::SEMIBOLD)
        .letter_spacing(AbsoluteLength::from(TAG_LETTER_SPACING))
        .number_of_lines(1)
}

/// A square icon cell of a bar or a header, `side` wide: its icon, 12pt,
/// in the cell's text color (muted at rest). The caller gives it its edge,
/// its hover fill, its `label`, `test_id` and `on_press`.
pub(crate) fn icon_cell(icon: Icon, side: impl IntoReactive<Length>) -> View {
    view()
        .h_full()
        .w(side)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme::TEXT_MUTED)
        .role(AccessibilityRole::Button)
        .transition_colors()
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(EDGE).outline_color(theme::ACCENT))
        .disabled_style(|style| style.opacity(0.5))
        .child(icon.view(ICON_SIZE))
}

/// An icon in a bar or a header.
pub(crate) const ICON_SIZE: Points = px(12.0);
