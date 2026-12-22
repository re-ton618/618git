//! A long list's vertical scrolling, which the app drives itself instead
//! of the platform, so the rows the list shows are always bound.
//!
//! A scroll the platform makes natively (its scroll bar, the wheel) moves
//! the list's offset at once, and the engine binds the rows coming into
//! view later: scrolled further ahead of it than the rows kept bound around
//! the viewport, the list shows rows not bound yet. A non-animated
//! `scroll_to_offset` from the app moves the core's window of rows and
//! binds the new ones in the commit that sends the scroll, so the offset
//! never gets ahead of its rows. So the list does not scroll by itself: the
//! wheel over it, the scroll keys while the pointer is over it and its own
//! scroll bar all set one offset ([`RowScroll`]), which goes to the list at
//! most once an engine turn. A fast drag sends its latest position, never a
//! queue of old ones: the rows and the thumb may trail the pointer, but
//! never show blank. Sideways scrolling, where a list has any, stays the
//! platform's.
//!
//! The list must be a `list` of rows all one height (no header,
//! footer, padding or separators), given to [`RowScroll::drive`].

use std::{
    cell::{Cell, RefCell},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    time::Duration,
};

use nsh_core::{
    AccessibilityActionDef, AccessibilityValue,
    element::{AnimatedValue, Owner, Spawned},
    keymap::When,
    prelude::*,
    scroll::KEY_LINE,
    time::{Instant, now},
};

use crate::theme;

/// A wheel line in points, as the platform scrolls one. A notch is the
/// system's lines per notch, three by default; GTK counts the whole notch
/// as one.
const WHEEL_LINE: f32 = if cfg!(target_os = "linux") {
    48.0
} else {
    16.0
};
/// The share of the viewport a page scrolls (the rest stays in view), as
/// the platform's page keys do.
const PAGE: f32 = 0.875;
/// The bar: a block along the list's right edge, over it, this wide with
/// its left line. No wider: a line of the changes ends in its 28pt mark
/// cell, whose 12pt mark the bar must stay clear of.
pub(super) const BAR_WIDTH: Points = px(6.0);
/// The shortest thumb, however many rows there are.
pub(super) const MIN_THUMB: f32 = 32.0;
/// The thumb is the color of muted text, at this much of it at rest and
/// while the pointer is on the bar or drags it.
const THUMB_REST: f32 = 0.35;
const THUMB_HELD: f32 = 0.70;
/// How long the bar stays after the last scroll or hover, and how long it
/// takes to come in and to fade.
pub(super) const IDLE: Duration = Duration::from_millis(500);
pub(super) const ENTER_MS: f32 = 80.0;
pub(super) const EXIT_MS: f32 = 120.0;
/// How long the track is held before it pages again, and how often then.
const REPEAT_DELAY: Duration = Duration::from_millis(300);
const REPEAT_EVERY: Duration = Duration::from_millis(50);

/// A row's identity for its list's `keys`, from the text that names it (a
/// path, a commit's id), which is not copied to make it.
pub(crate) fn row_key(name: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    hasher.finish()
}

/// Where a scroll key moves the rows.
#[derive(Clone, Copy)]
enum Step {
    By(f32),
    Pages(f32),
    Start,
    End,
}

/// The scroll keys. Space is left out: it presses the cell the keyboard is
/// on.
const KEYS: [(&str, Step); 8] = [
    ("up", Step::By(-KEY_LINE.0)),
    ("down", Step::By(KEY_LINE.0)),
    ("pageup", Step::Pages(-1.0)),
    ("pagedown", Step::Pages(1.0)),
    ("home", Step::Start),
    ("end", Step::End),
    ("ctrl+home", Step::Start),
    ("ctrl+end", Step::End),
];

/// The rows' vertical offset: the one place it is kept, the latest asked
/// for, within the rows. Every scroll goes through [`RowScroll::to`].
#[derive(Clone, Copy)]
pub(crate) struct RowScroll {
    /// Every row's height.
    row: f32,
    /// Where the rows are scrolled to, `[0, max]`.
    target: Signal<f32>,
    /// The rows' viewport height, as laid out.
    viewport: Signal<f32>,
    /// How many rows there are.
    count: Memo<usize>,
    /// The furthest offset: the rows' height past the viewport.
    max: Memo<f32>,
    /// The rows moved a moment ago: the bar shows.
    moving: Signal<bool>,
    /// When `moving` ends, unless they move again before.
    rests_at: Signal<Option<Instant>>,
    /// The pointer is over the list.
    hovered: Signal<bool>,
    /// The list's owner: what the offset starts lives as long as the list.
    owner: Owner,
}

impl RowScroll {
    /// The offset of `list`, a list of `count` rows `row_height` tall,
    /// which sends it to the list once a turn while it changes.
    pub(crate) fn new(
        list: ElementRef,
        row_height: Points,
        count: impl Fn() -> usize + 'static,
    ) -> Self {
        let row = row_height.0;
        let target = signal(0.0_f32);
        let viewport = signal(0.0_f32);
        let count = computed(count);
        let max = computed(move || (count.get() as f32 * row - viewport.get()).max(0.0));
        let scroll = Self {
            row,
            target,
            viewport,
            count,
            max,
            moving: signal(false),
            rests_at: signal(None),
            hovered: signal(false),
            owner: Owner::current(),
        };
        // Fewer rows or a taller viewport: still within the rows.
        effect(move || {
            let max = max.get();
            if target.get_untracked() > max {
                target.set(max);
            }
        });
        // The writes of a turn send one scroll, of where the last left the
        // offset: a task runs once the turn's events are handled, before
        // its commit. Spawned under the list's owner, not this effect,
        // which runs again (and would end it) on the next write.
        let owner = scroll.owner;
        let pending = Rc::new(Cell::new(false));
        let first = Cell::new(true);
        effect(move || {
            target.with(|_| ());
            if first.replace(false) {
                return;
            }
            scroll.moved();
            if pending.replace(true) {
                return;
            }
            let pending = pending.clone();
            owner.run(|| {
                spawn(async move {
                    pending.set(false);
                    list.scroll_to_offset(px(target.get_untracked()), false);
                })
            });
        });
        scroll
    }

    /// Scrolls the rows to `offset` (within them).
    pub(crate) fn to(self, offset: f32) {
        let max = self.max.get_untracked();
        self.target.set(offset.clamp(0.0, max));
    }

    /// Scrolls the rows by `delta` (positive: towards the end).
    pub(crate) fn by(self, delta: f32) {
        self.to(self.target.get_untracked() + delta);
    }

    /// Scrolls the rows by `pages` viewports, less a little, so the rows at
    /// the edge stay in view.
    pub(crate) fn page(self, pages: f32) {
        let page = (self.viewport.get_untracked() * PAGE).max(KEY_LINE.0);
        self.by(pages * page);
    }

    /// The row `y` points below the top of the rows' viewport, where there
    /// is one.
    pub(crate) fn row_at(self, y: f32) -> Option<usize> {
        if y < 0.0 {
            return None;
        }
        let row = ((self.target.get_untracked() + y) / self.row).floor() as usize;
        (row < self.count.get_untracked()).then_some(row)
    }

    /// `list` scrolled by this offset: the calls the list needs, made
    /// together so none is missed. The platform neither scrolls it nor
    /// draws its bar, the wheel over it goes here, and its laid-out height
    /// is the viewport.
    pub(crate) fn drive(self, list: List) -> List {
        list.scrollable(false)
            .scrollbar(false)
            .on_layout(move |bounds: &Bounds<Points>| self.viewport.set(bounds.size.height.0))
            .on_wheel(move |event: &WheelEvent| self.wheel(event))
    }

    /// `list` (already [driven](Self::drive)) filling `frame` under this
    /// offset's bar, named `label`: the bar lies over the rows' right edge,
    /// and the scroll keys are the list's while the pointer is in the
    /// frame. For a list with nothing else around its rows.
    pub(crate) fn frame(self, frame: View, list: List, label: &'static str) -> View {
        self.watch(frame)
            .relative()
            .flex_col()
            .child(list.flex_1().min_h(px(0.0)))
            .child(self.scrollbar(label))
    }

    /// `area` as what the pointer has to be over for the scroll keys to be
    /// the list's, as the platform's keyboard scrolling follows the pointer.
    pub(crate) fn watch(self, area: View) -> View {
        self.bind_keys();
        area.on_mouse_enter(move |_: &MouseEvent| self.hovered.set(true))
            .on_mouse_leave(move |_: &MouseEvent| self.hovered.set(false))
    }

    /// `list` (already [driven](Self::drive)) in an area the platform
    /// scrolls sideways once `content_width` points is wider than it, under
    /// this offset's bar named `label`. `scrolled` is the sideways offset:
    /// what must stay at the area's left edge binds to it.
    pub(crate) fn sideways(
        self,
        list: List,
        content_width: impl Fn() -> f32 + 'static,
        scrolled: &AnimatedValue,
        label: &'static str,
    ) -> View {
        let viewport = signal(Size::new(px(0.0), px(0.0)));
        // The rows are as wide as the widest of them, and at least the
        // area.
        let body = view()
            .w(move || px(viewport.get().width.0.max(content_width())))
            .h(move || px(viewport.get().height.0))
            .flex_col()
            .child(list.flex_1().min_h(px(0.0)));
        self.watch(view().flex_1().min_h(px(0.0)).min_w(px(0.0)))
            .relative()
            .on_layout(move |bounds: &Bounds<Points>| viewport.set(bounds.size))
            .child(
                nsh_core::prelude::scroll()
                    .horizontal()
                    .absolute()
                    .inset_0()
                    .scroll_value(scrolled)
                    .child(body),
            )
            // Beside the rows, at the area's edge whatever the sideways
            // scroll.
            .child(self.scrollbar(label))
    }

    fn step(self, step: Step) {
        match step {
            Step::By(delta) => self.by(delta),
            Step::Pages(pages) => self.page(pages),
            Step::Start => self.to(0.0),
            Step::End => self.to(f32::MAX),
        }
    }

    /// A wheel or touchpad over the rows. A sideways one (Shift + wheel, a
    /// tilted wheel, a touchpad swiped sideways) and Control + wheel are
    /// left to the platform.
    fn wheel(self, event: &WheelEvent) {
        if event.modifiers.ctrl || (event.modifiers.shift && !event.delta.precise()) {
            return;
        }
        let delta = event.delta.points(px(WHEEL_LINE));
        if delta.x.0.abs() > delta.y.0.abs() {
            return;
        }
        self.by(delta.y.0);
    }

    /// Binds the scroll keys while the pointer is over the list and no text
    /// field has the focus.
    fn bind_keys(self) {
        effect(move || {
            if !self.hovered.get() {
                return;
            }
            let options = KeyOptions {
                when: When::NotEditing,
                repeat: true,
                ..KeyOptions::default()
            };
            for (keys, step) in KEYS {
                on_key_with(keys, options, move |_| self.step(step));
            }
        });
    }

    /// The rows moved: the bar shows until [`IDLE`] after the last move.
    fn moved(self) {
        if !self.moving.get_untracked() {
            self.moving.set(true);
        }
        if self.rests_at.get_untracked().is_none() {
            self.rest_after(IDLE);
        }
        self.rests_at.set(Some(now() + IDLE));
    }

    /// Ends `moving` when its time comes, waiting again while it moved on.
    /// The wait is the list's, not that of the effect that heard the move:
    /// that one runs again on the next move, and would end the wait with
    /// it, leaving the bar shown for good.
    fn rest_after(self, delay: Duration) {
        self.owner.run(|| self.wait_to_rest(delay));
    }

    fn wait_to_rest(self, delay: Duration) {
        set_timeout(delay, move || {
            let Some(at) = self.rests_at.get_untracked() else {
                return;
            };
            let left = at.saturating_duration_since(now());
            if left.is_zero() {
                self.rests_at.set(None);
                self.moving.set(false);
            } else {
                self.rest_after(left);
            }
        });
    }

    /// The scroll bar, named `label`: a block over the rows' right edge, as
    /// tall as they are, with its left line: a column on the surface, and
    /// in it the thumb, a square block as wide as the column. Dragging the
    /// thumb scrolls the rows, and pressing above or below it pages towards
    /// the pointer (again while held). It shows while the rows scroll or
    /// the pointer is on it, and fades after; it is gone while every row
    /// shows. Its parent must be `relative`, the size of the rows'
    /// viewport.
    pub(crate) fn scrollbar(self, label: &'static str) -> View {
        let Self {
            row,
            target,
            viewport,
            count,
            max,
            ..
        } = self;
        let thumb = computed(move || {
            let view = viewport.get();
            let content = count.get() as f32 * row;
            if content <= view {
                return view;
            }
            (view * view / content).max(MIN_THUMB).min(view)
        });
        let top = computed(move || {
            let (max, travel) = (max.get(), (viewport.get() - thumb.get()).max(0.0));
            if max <= 0.0 {
                0.0
            } else {
                target.get() / max * travel
            }
        });
        let dragging = signal(false);
        let over = signal(false);

        // It comes in quickly and fades once the rows rest.
        let shown = computed(move || {
            max.get() > 0.0 && (self.moving.get() || over.get() || dragging.get())
        });

        let start = Rc::new(Cell::new(0.0_f32));
        let (grant_start, move_start) = (start.clone(), start);
        let handle = view()
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .top(move || px(top.get()))
            .h(move || px(thumb.get()))
            .bg(move || {
                let held = over.get() || dragging.get();
                theme::TEXT_MUTED
                    .opacity(if held { THUMB_HELD } else { THUMB_REST })
                    .get()
            })
            .transition_colors()
            .claim_touches(TouchClaim::on_start())
            .keep_touches(true)
            .on_responder_grant(move |_: &ResponderEvent| {
                grant_start.set(target.get_untracked());
                dragging.set(true);
            })
            .on_responder_move(move |event: &ResponderEvent| {
                let travel = (viewport.get_untracked() - thumb.get_untracked()).max(0.0);
                if travel > 0.0 {
                    let per_point = max.get_untracked() / travel;
                    self.to(move_start.get() + event.gesture.delta.y.0 * per_point);
                }
            })
            .on_responder_release(move |_: &ResponderEvent| dragging.set(false))
            .on_responder_terminate(move |_: &ResponderEvent| dragging.set(false));

        // A press beside the thumb pages once, then again while held until
        // the thumb reaches the pointer.
        let owner = Owner::current();
        let pointer = Rc::new(Cell::new(0.0_f32));
        let repeat = Rc::new(RefCell::new(None::<Spawned<()>>));
        let towards = move |y: f32| {
            let top = top.get_untracked();
            if y < top {
                -1.0
            } else if y > top + thumb.get_untracked() {
                1.0
            } else {
                0.0
            }
        };
        let stop = {
            let repeat = repeat.clone();
            move || {
                let held = repeat.borrow_mut().take();
                if let Some(held) = held {
                    held.cancel();
                }
            }
        };
        let (grant_pointer, move_pointer) = (pointer.clone(), pointer);
        let grant_repeat = repeat;
        let (release_stop, terminate_stop) = (stop.clone(), stop.clone());
        let rows_label = move || {
            let rows = count.get();
            let first = (target.get() / row).floor() as usize;
            let last = ((target.get() + viewport.get()) / row).ceil() as usize;
            format!(
                "Rows {} to {} of {rows}",
                (first + 1).min(rows),
                last.min(rows)
            )
        };
        view()
            .absolute()
            .top(px(0.0))
            .bottom(px(0.0))
            .right(px(0.0))
            .w(BAR_WIDTH)
            .bg(theme::SURFACE)
            .border_l_1()
            .border_color(theme::BORDER)
            .style_when(move || max.get() <= 0.0, |style| style.hidden())
            .opacity(move || if shown.get() { 1.0_f32 } else { 0.0 })
            .transition_opacity()
            .duration(move || if shown.get() { ENTER_MS } else { EXIT_MS })
            .test_id("scrollbar")
            .role(AccessibilityRole::Adjustable)
            .label(label)
            .accessibility_value(move || {
                Some(AccessibilityValue {
                    min: Some(0.0),
                    max: Some(max.get().round()),
                    now: Some(target.get().round()),
                    text: Some(rows_label().into()),
                    ..AccessibilityValue::default()
                })
            })
            .accessibility_actions(vec![
                AccessibilityActionDef {
                    name: "increment".into(),
                    label: None,
                },
                AccessibilityActionDef {
                    name: "decrement".into(),
                    label: None,
                },
            ])
            .on_accessibility_action(move |name: &str| match name {
                "increment" => self.page(1.0),
                "decrement" => self.page(-1.0),
                _ => {}
            })
            .on_mouse_enter(move |_: &MouseEvent| over.set(true))
            .on_mouse_leave(move |_: &MouseEvent| over.set(false))
            .on_wheel(move |event: &WheelEvent| self.wheel(event))
            // The bar lies over the rows' edge and is none of them: the
            // secondary button on it is not about the row under it.
            .on_context_menu(|_: &ContextMenuEvent| {})
            .claim_touches(TouchClaim::on_start())
            .keep_touches(true)
            .on_responder_grant(move |event: &ResponderEvent| {
                stop();
                let y = event.location.y.0;
                grant_pointer.set(y);
                let direction = towards(y);
                if direction == 0.0 {
                    return;
                }
                self.page(direction);
                let pointer = grant_pointer.clone();
                let held = owner.run(|| {
                    spawn(async move {
                        timer(REPEAT_DELAY).await;
                        while towards(pointer.get()) == direction {
                            self.page(direction);
                            timer(REPEAT_EVERY).await;
                        }
                    })
                });
                *grant_repeat.borrow_mut() = Some(held);
            })
            .on_responder_move(move |event: &ResponderEvent| move_pointer.set(event.location.y.0))
            .on_responder_release(move |_: &ResponderEvent| release_stop())
            .on_responder_terminate(move |_: &ResponderEvent| terminate_stop())
            .child(handle)
    }
}
