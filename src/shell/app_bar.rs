//! The app bar: the window's title bar, and the one row that says which
//! repository and branch are open and how they stand against the remote.
//!
//! From the left: the room macOS draws its traffic lights in, the wordmark, the repository (its menu lists the ones
//! opened before), the branch (its panel lists the others), the sync cell
//! (fetch, pull, push or publish, whichever is next; adding a remote while
//! there is none), the spacer that drags
//! the window, Settings, and the window's own buttons. Leading cells own
//! their left edge and the last of them its right; trailing cells own their
//! left.

use nsh_base::MenuEvent;
use nsh_core::{
    desktop::{TitleBarOptions, TitleBarStyle, WindowControl, WindowMode},
    element::desktop::{current_window, title_bar},
    platform::Os,
    prelude::*,
};

use super::{branches, remote, settings, trash};
use crate::{
    git::name_of,
    store::{Store, Sync},
    theme::{self, Role},
    ui::{self, Icon},
};

/// The bar, its border included.
const BAR_HEIGHT: Points = px(40.0);
/// The cell at the bar's left end that macOS's traffic lights sit centered
/// in, as wide as two icon cells.
const TRAFFIC_LIGHTS_CELL: f32 = 80.0;
/// AppKit's traffic lights: from the close button's left to the zoom
/// button's right, and a button's frame height.
const TRAFFIC_LIGHTS_SPAN: f32 = 54.0;
const TRAFFIC_LIGHT_HEIGHT: f32 = 16.0;
/// At this width or narrower the bar goes compact.
const COMPACT_AT: f32 = 768.0;
/// An icon cell, and a compact one.
const ICON_CELL: f32 = 40.0;
const ICON_CELL_COMPACT: f32 = 36.0;
/// The wordmark's inset and its text, and their compact sizes.
const WORDMARK_PADDING: f32 = 16.0;
const WORDMARK_PADDING_COMPACT: f32 = 12.0;
// Not 14: at one pixel per point, hinting makes IBM Plex Mono's capitals and
// digits a pixel taller there than the box Linux draws them in, which cuts
// their top row off.
const WORDMARK_TEXT_SIZE: f32 = 13.0;
const WORDMARK_TEXT_SIZE_COMPACT: f32 = 12.0;
/// A fitted label cell: its inset, its text, and the room between its
/// icon, its name and its glyph.
const LABEL_PADDING: Points = px(12.0);
const LABEL_TEXT_SIZE: Points = px(12.0);
const LABEL_GAP: Points = px(8.0);
/// The most room a repository's or a branch's name takes before it is cut,
/// and in a compact bar.
const NAME_MAX_WIDTH: Points = px(200.0);
const NAME_MAX_WIDTH_COMPACT: Points = px(110.0);

/// Who draws the window's title bar and its buttons.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Chrome {
    /// The app: the window has no frame, and the bar draws its buttons
    /// (Windows, Linux).
    Drawn,
    /// The bar is the title bar, drawn around the system's traffic lights
    /// in a window that keeps its frame (macOS: a borderless window can be
    /// neither minimized nor put in full screen).
    TrafficLights,
}

impl Chrome {
    pub(super) fn of(os: Os) -> Self {
        match os {
            Os::MacOs => Self::TrafficLights,
            _ => Self::Drawn,
        }
    }
}

/// macOS's title bar, hidden under the app bar: as tall as the bar with the
/// window's padding above and below it, its traffic lights centered in the
/// bar's first cell.
pub(super) fn traffic_lights_title_bar() -> TitleBarOptions {
    let inset = ui::REGION_GAP.0;
    let mut options = TitleBarOptions::default();
    options.style = TitleBarStyle::Hidden;
    options.height = Some(px(2.0 * inset + BAR_HEIGHT.0));
    options.controls_offset = Some(point(
        px(inset + (TRAFFIC_LIGHTS_CELL - TRAFFIC_LIGHTS_SPAN) / 2.0),
        px(inset + (BAR_HEIGHT.0 - TRAFFIC_LIGHT_HEIGHT) / 2.0),
    ));
    options
}

/// The app bar, as `chrome` has it.
pub(super) fn bar(store: Store, chrome: Chrome) -> impl IntoElement {
    let compact = computed(|| window().width.0 <= COMPACT_AT);
    let has_repo = computed(move || store.repo.with(|repo| repo.is_some()));
    let settings_open = store.settings_open;
    let branches_open = signal(false);
    let remote_open = signal(false);
    let bar_ref = element_ref();
    let branch_ref = element_ref();
    let sync_ref = element_ref();
    let repository_ref = element_ref();
    // The panel that adds a remote goes when there is one to talk to.
    effect(move || {
        if store.remotes.with(|remotes| !remotes.is_empty()) {
            remote_open.set(false);
        }
    });

    let wordmark = dynamic(move || {
        let compact = compact.get();
        view()
            .test_id("wordmark")
            .h_full()
            .flex_none()
            .flex()
            .items_center()
            .px(px(if compact {
                WORDMARK_PADDING_COMPACT
            } else {
                WORDMARK_PADDING
            }))
            .text_size(px(if compact {
                WORDMARK_TEXT_SIZE_COMPACT
            } else {
                WORDMARK_TEXT_SIZE
            }))
            .font_weight(FontWeight::BOLD)
            .window_drag(true)
            .child(text("618GIT"))
    });

    let branch = label_cell(
        Icon::Branch,
        move || store.status.with(|status| status.head.label()),
        move || branches_open.get(),
        compact,
    )
    .element_ref(&branch_ref)
    .border_l_1()
    .border_color(theme::BORDER)
    .label(move || {
        format!(
            "Branch, {}",
            store.status.with(|status| status.head.label())
        )
    })
    .test_id("branch")
    .accessibility_state(move || AccessibilityState {
        expanded: Some(branches_open.get()),
        ..Default::default()
    })
    .tooltip(ui::hint(move || {
        store.status.with(|status| status.head.label())
    }))
    .on_press(move || branches_open.update(|open| *open = !*open));

    // The cells that are about the open repository: gone while none is.
    let of_repo = view()
        .h_full()
        .flex_none()
        .flex_row()
        .style_when(move || !has_repo.get(), |style| style.hidden())
        .child(branch)
        .child(sync_cell(store, compact, remote_open).element_ref(&sync_ref));

    let settings = dynamic(move || {
        let width = icon_cell_width(compact.get());
        ui::icon_cell(Icon::Settings, px(width))
            .border_l_1()
            .border_color(theme::BORDER)
            .text_color(move || {
                if settings_open.get() {
                    theme::ACCENT.get()
                } else {
                    theme::TEXT_MUTED.get()
                }
            })
            .hover(|style| style.bg(theme::BACKGROUND))
            .label("Settings")
            .test_id("settings-button")
            .accessibility_state(move || AccessibilityState {
                expanded: Some(settings_open.get()),
                ..Default::default()
            })
            .tooltip(ui::hint(|| "Settings".to_owned()))
            .on_press(move || settings_open.update(|open| *open = !*open))
    });

    view()
        .element_ref(&bar_ref)
        .test_id("app-bar")
        .role(AccessibilityRole::Toolbar)
        .label("App bar")
        .h(BAR_HEIGHT)
        .w_full()
        .flex_none()
        .flex_row()
        .border_1()
        .border_color(theme::BORDER)
        .bg(theme::SURFACE)
        .children(traffic_lights_room(chrome))
        .child(wordmark)
        .child(repository_cell(store, compact, &repository_ref))
        .child(of_repo)
        // What is left of the bar is what there is to take the window by.
        .child(
            view()
                .flex_1()
                .h_full()
                .border_l_1()
                .border_color(theme::BORDER)
                .window_drag(true),
        )
        .child(settings)
        .children((chrome == Chrome::Drawn).then(|| window_buttons(compact)))
        // Outside the bar's `dynamic`s, so a panel survives the bar going
        // compact under it.
        .child(dynamic(move || {
            branches_open
                .get()
                .then(|| branches::panel(store, &branch_ref, move || branches_open.set(false)))
        }))
        .child(dynamic(move || {
            (remote_open.get() && has_repo.get())
                .then(|| remote::panel(store, &sync_ref, move || remote_open.set(false)))
        }))
        .child(dynamic(move || {
            store
                .trashing
                .with(Option::is_some)
                .then(|| trash::panel(store, &repository_ref, move || store.answer_trash(false)))
        }))
        .child(dynamic(move || {
            settings_open
                .get()
                .then(|| settings::panel(store, &bar_ref, move || settings_open.set(false)))
        }))
}

fn icon_cell_width(compact: bool) -> f32 {
    if compact {
        ICON_CELL_COMPACT
    } else {
        ICON_CELL
    }
}

/// A fitted cell that names a thing and opens what lists the others: its
/// icon, the name (cut past its most width, its whole in the cell's
/// tooltip), and `▾`. Muted at rest with the name in the text color, all
/// of it in the accent while `open`.
fn label_cell(
    icon: Icon,
    name: impl Fn() -> String + Copy + 'static,
    open: impl Fn() -> bool + Copy + 'static,
    compact: Memo<bool>,
) -> View {
    let in_state = move |rest: Role| {
        move || {
            if open() {
                theme::ACCENT.get()
            } else {
                rest.get()
            }
        }
    };
    view()
        .h_full()
        .flex_none()
        .flex()
        .items_center()
        .gap(LABEL_GAP)
        .px(LABEL_PADDING)
        .text_size(LABEL_TEXT_SIZE)
        .text_color(in_state(theme::TEXT_MUTED))
        .role(AccessibilityRole::Button)
        .transition_colors()
        .hover(|style| style.bg(theme::BACKGROUND))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .child(icon.view(ui::ICON_SIZE))
        .child(
            text(name)
                .max_w(move || {
                    if compact.get() {
                        NAME_MAX_WIDTH_COMPACT
                    } else {
                        NAME_MAX_WIDTH
                    }
                })
                .number_of_lines(1)
                .text_color(in_state(theme::TEXT)),
        )
        .child(text("▾").text_color(in_state(theme::TEXT_FAINT)))
}

/// The repository's cell and its menu: the repositories opened before (the
/// open one in the accent; the secondary button on one opens its own menu,
/// which removes it from the app, or moves its folder to the Trash too),
/// then opening another, and what can be done with the open one.
fn repository_cell(store: Store, compact: Memo<bool>, cell_ref: &ElementRef) -> impl IntoElement {
    let open = signal(false);
    let has_repo = move || store.repo.with(|repo| repo.is_some());
    let name = move || {
        store.repo.with(|repo| {
            repo.as_ref()
                .map_or_else(|| "Open repository".to_owned(), |repo| repo.name())
        })
    };
    let root = move || {
        store.repo.with(|repo| {
            repo.as_ref()
                .map(|repo| repo.root().display().to_string())
                .unwrap_or_default()
        })
    };
    let trigger = label_cell(Icon::Repository, name, move || open.get(), compact)
        .element_ref(cell_ref)
        .border_l_1()
        .border_color(theme::BORDER)
        .label(move || format!("Repository, {}", name()))
        .test_id("repository")
        .accessibility_state(move || AccessibilityState {
            expanded: Some(open.get()),
            ..Default::default()
        })
        .tooltip(ui::hint(root).style_when(move || !has_repo(), |style| style.hidden()));

    let recent = each(
        move || store.recent.get(),
        |path: &String| path.clone(),
        move |path, _| {
            let path = path.get_untracked();
            let current = {
                let path = path.clone();
                move || root() == path
            };
            let shown = name_of(&path.replace('\\', "/")).to_owned();
            let (opened, revealed, removed, trashed, whole) = (
                path.clone(),
                path.clone(),
                path.clone(),
                path.clone(),
                path.clone(),
            );
            let open = move || store.open(std::path::PathBuf::from(opened.clone()));
            let row = ui::menu_row(shown.clone(), open.clone())
                .text_color(move || {
                    if current() {
                        theme::ACCENT.get()
                    } else {
                        theme::TEXT.get()
                    }
                })
                .tooltip(ui::hint(move || whole.clone()));
            ui::subject_menu(row)
                .child(ui::menu_row("Open", open))
                .child(ui::group_start(ui::menu_row(
                    "Show in file manager",
                    move || drop(reveal_path(std::path::PathBuf::from(revealed.clone()))),
                )))
                .child(ui::group_start(ui::menu_row(
                    "Remove from 618git",
                    move || store.remove_repository(&removed),
                )))
                .child(
                    ui::menu_row("Remove and move to Trash…", move || {
                        store.ask_trash(&trashed)
                    })
                    .text_color(theme::DANGER),
                )
        },
    );
    // A new group, when there is a group before it.
    let open_another = dynamic(move || {
        let row = ui::menu_row("Open repository…", move || store.choose_folder());
        if store.recent.with(|recent| recent.is_empty()) {
            row
        } else {
            ui::group_start(row)
        }
    });
    // Cloning is the entry form's: it shows once no repository is open.
    let clone = ui::menu_row("Clone repository…", move || store.show_clone());
    let of_open = when(has_repo, move || {
        [
            ui::menu_row("Show in file manager", move || {
                if let Some(repo) = store.repo.get_untracked() {
                    drop(reveal_path(repo.root().to_owned()));
                }
            }),
            ui::menu_row("Close repository", move || store.close()),
        ]
    });

    ui::bar_menu(trigger)
        .on_open_change(move |event: &MenuEvent| {
            if let MenuEvent::OpenChange(now, _) = event {
                open.set(*now);
            }
        })
        .child(recent)
        .child(open_another)
        .child(clone)
        .child(of_open)
}

/// The sync cell: the one step that brings the branch and its upstream
/// closer, with how many commits it moves. The step that has something to
/// move reads in the accent; while it runs, the cell says so and waits. In
/// a compact bar it is its icon and its count, the rest in its tooltip.
/// While the repository has no remote, the step is to add one: the cell
/// opens the panel that does (`remote_open`), and reads in the accent while
/// it is open.
fn sync_cell(store: Store, compact: Memo<bool>, remote_open: Signal<bool>) -> View {
    let sync = computed(move || store.sync());
    let waiting = move || store.waiting();
    let remote = move || store.sync_remote().unwrap_or_default();
    let says = move || match sync.get() {
        Sync::NoRemote => "Add remote".to_owned(),
        Sync::Publish { .. } => "Publish branch".to_owned(),
        Sync::Pull(_) => format!("Pull {}", remote()),
        Sync::Push(_) => format!("Push {}", remote()),
        Sync::Fetch => format!("Fetch {}", remote()),
    };
    let count = move || match sync.get() {
        Sync::Pull(count) | Sync::Push(count) => crate::format::grouped(count),
        Sync::NoRemote | Sync::Publish { .. } | Sync::Fetch => String::new(),
    };
    let moves = move || match sync.get() {
        Sync::NoRemote => remote_open.get(),
        Sync::Fetch => false,
        Sync::Publish { .. } | Sync::Pull(_) | Sync::Push(_) => true,
    };
    let color = move |rest: Role| {
        move || {
            if moves() {
                theme::ACCENT.get()
            } else {
                rest.get()
            }
        }
    };
    let icon = dynamic(move || {
        match sync.get() {
            Sync::Pull(_) => Icon::Down,
            Sync::Push(_) | Sync::Publish { .. } => Icon::Up,
            Sync::NoRemote | Sync::Fetch => Icon::Refresh,
        }
        .view(ui::ICON_SIZE)
    });
    let press = move || {
        if sync.get_untracked() == Sync::NoRemote {
            remote_open.update(|open| *open = !*open);
        } else {
            store.run_sync();
        }
    };
    view()
        .h_full()
        .flex_none()
        .flex()
        .items_center()
        .gap(LABEL_GAP)
        .px(LABEL_PADDING)
        .border_l_1()
        .border_color(theme::BORDER)
        .text_size(LABEL_TEXT_SIZE)
        .text_color(color(theme::TEXT_MUTED))
        .role(AccessibilityRole::Button)
        .label(move || format!("{} {}", says(), count()).trim().to_owned())
        .test_id("sync")
        .disabled(waiting)
        .accessibility_state(move || AccessibilityState {
            disabled: waiting(),
            busy: store.waiting(),
            expanded: (sync.get() == Sync::NoRemote).then(|| remote_open.get()),
            ..Default::default()
        })
        .transition_colors()
        .hover(|style| style.bg(theme::BACKGROUND))
        .active(|style| style.bg(theme::BORDER))
        .focus_visible(|style| style.outline(ui::EDGE).outline_color(theme::ACCENT))
        .disabled_style(|style| style.opacity(0.5))
        .tooltip(ui::hint(move || {
            format!("{} {}", says(), count()).trim().to_owned()
        }))
        .on_press(press)
        .child(icon)
        .child(
            text(says)
                .number_of_lines(1)
                .text_color(color(theme::TEXT))
                .style_when(move || compact.get(), |style| style.hidden()),
        )
        .child(
            text(count)
                .tabular_nums()
                .number_of_lines(1)
                .style_when(move || count().is_empty(), |style| style.hidden()),
        )
}

/// The cell macOS draws its traffic lights centered in
/// ([`traffic_lights_title_bar`] places them), with its own right edge. In
/// full screen, where the title bar is the system's, it goes.
fn traffic_lights_room(chrome: Chrome) -> Option<View> {
    (chrome == Chrome::TrafficLights).then(|| {
        view()
            .test_id("traffic-lights")
            .h_full()
            .w(px(TRAFFIC_LIGHTS_CELL))
            .flex_none()
            .border_r_1()
            .border_color(theme::BORDER)
            .window_drag(true)
            .style_when(move || title_bar().left.0 <= 0.0, |style| style.hidden())
    })
}

/// The window's buttons, where the app draws them: amber, green and red
/// under the pointer; only Close under a tiling window manager, which
/// minimizes no window and lays it out itself. None has a press handler:
/// the platform hit-tests each as the system's own button (snap layouts
/// open over maximize) and carries its press out.
fn window_buttons(compact: Memo<bool>) -> impl IntoElement {
    let main_window = current_window();
    // The window's state changes with every move and resize; the buttons
    // are only drawn again when its mode does.
    let maximized = computed(move || {
        main_window
            .state()
            .is_some_and(|state| state.mode == WindowMode::Maximized)
    });
    let tiling = tiling_window_manager();
    dynamic(move || {
        let width = px(icon_cell_width(compact.get()));
        let button = |control: WindowControl, label: &'static str, icon: Icon, hovered: Role| {
            ui::icon_cell(icon, width)
                .border_l_1()
                .border_color(theme::BORDER)
                .label(label)
                .window_control(control)
                .hover(move |style| style.bg(theme::BACKGROUND).text_color(hovered))
        };
        let mut buttons = view().h_full().flex_none().flex_row();
        if !tiling {
            let (zoom_label, zoom_icon) = if maximized.get() {
                ("Restore window", Icon::Restore)
            } else {
                ("Maximize window", Icon::Maximize)
            };
            buttons = buttons
                .child(button(
                    WindowControl::Minimize,
                    "Minimize window",
                    Icon::Minimize,
                    theme::WARNING,
                ))
                .child(button(
                    WindowControl::Maximize,
                    zoom_label,
                    zoom_icon,
                    theme::SUCCESS,
                ));
        }
        buttons.child(button(
            WindowControl::Close,
            "Close window",
            Icon::Close,
            theme::DANGER,
        ))
    })
}

/// Whether the session's window manager tiles: named by
/// `XDG_CURRENT_DESKTOP` (a `:`-separated list), or its IPC socket set.
#[cfg(target_os = "linux")]
fn tiling_window_manager() -> bool {
    const DESKTOPS: [&str; 12] = [
        "Hyprland",
        "sway",
        "i3",
        "niri",
        "river",
        "qtile",
        "bspwm",
        "dwm",
        "awesome",
        "xmonad",
        "herbstluftwm",
        "leftwm",
    ];
    const SOCKETS: [&str; 3] = ["HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK", "NIRI_SOCKET"];
    let named = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| {
        desktops
            .split(':')
            .any(|d| DESKTOPS.iter().any(|t| d.eq_ignore_ascii_case(t)))
    });
    named || SOCKETS.iter().any(|v| std::env::var_os(v).is_some())
}

#[cfg(not(target_os = "linux"))]
fn tiling_window_manager() -> bool {
    false
}
