//! The color roles: the named colors the UI draws with, which every theme
//! file in `themes/` gives a value.
//!
//! A role says what a color is for, never what it looks like (`TEXT_MUTED`,
//! not `GRAY`), so each theme is free to pick its own. To add one, add it
//! to the list below with what it is for, then give it a color in every
//! theme file; `cargo test` names any theme that misses it.

use std::rc::Rc;

use nsh_core::{
    element::{IntoReactive, Reactive},
    prelude::*,
};

/// A themed color: a role, at an opacity. Every color style takes one
/// (`.bg(theme::SURFACE)`, `.text_color(theme::ACCENT.opacity(0.5))`) and
/// reads it again whenever the theme changes, so the open UI repaints in
/// place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Role {
    name: &'static str,
    opacity: f32,
}

impl Role {
    const fn named(name: &'static str) -> Self {
        Self { name, opacity: 1.0 }
    }

    /// The key theme files give it a color under; also its NSH token's
    /// name, so it is a Tailwind color too (`bg-surface`).
    pub(crate) const fn name(self) -> &'static str {
        self.name
    }

    /// This color with its alpha multiplied by `opacity`.
    pub(crate) const fn opacity(self, opacity: f32) -> Self {
        Self {
            opacity: self.opacity * opacity,
            ..self
        }
    }

    /// Its color in the theme now. Reading it subscribes: what read it runs
    /// again when the theme changes.
    pub(crate) fn get(self) -> AdaptiveColor {
        nsh_core::element::tokens()
            .color(self.name)
            .unwrap_or(AdaptiveColor::TRANSPARENT)
            .opacity(self.opacity)
    }
}

impl IntoReactive<AdaptiveColor> for Role {
    fn into_reactive(self) -> Reactive<AdaptiveColor> {
        Reactive::Bound(Rc::new(move || self.get()))
    }
}

impl Role {
    /// Its color laid over `under`'s, as one opaque color: the fill of a
    /// block that covers what scrolls beneath it, yet reads as the tinted
    /// block beside it.
    pub(crate) fn over(self, under: Role) -> AdaptiveColor {
        let (over, under) = (self.get(), under.get());
        AdaptiveColor {
            light: under.light.blend(over.light),
            dark: under.dark.blend(over.dark),
        }
    }
}

/// For props that take one color (a field's caret, placeholder, selection).
impl IntoReactive<Hsla> for Role {
    fn into_reactive(self) -> Reactive<Hsla> {
        Reactive::Bound(Rc::new(move || nsh_core::element::color(self.get())))
    }
}

macro_rules! roles {
    ($( $(#[doc = $doc:literal])* $role:ident = $name:literal, )*) => {
        $( $(#[doc = $doc])* pub(crate) const $role: Role = Role::named($name); )*
        /// Every role, in the order theme files list them.
        pub(crate) const ROLES: &[Role] = &[$($role),*];
    };
}

roles! {
    /// The window, content bodies, text fields, the selected tab.
    BACKGROUND = "background",
    /// The app bar, region headers, inactive tabs, bars and strips inside
    /// content; the hover fill on a panel and on a list's line.
    SURFACE = "surface",
    /// Floating panels, menus, dropdown lists, tooltips, the entry form.
    PANEL = "panel",
    /// Every line; the press fill.
    BORDER = "border",
    /// What is read.
    TEXT = "text",
    /// Labels, resting controls, inactive tabs, secondary text.
    TEXT_MUTED = "text-muted",
    /// Placeholders and glyphs.
    TEXT_FAINT = "text-faint",
    /// Selected, open, active; the caret; the main action's text.
    ACCENT = "accent",
    /// Errors, destructive actions, a path left in conflict.
    DANGER = "danger",
    /// Confirmations: a commit made, a branch published.
    SUCCESS = "success",
    /// Needs a look, being waited for.
    WARNING = "warning",
    /// A line a change adds, and a file it adds.
    ADDED = "added",
    /// A line a change takes out, and a file it deletes.
    REMOVED = "removed",
    /// A file a change edits in place, renames or retypes.
    MODIFIED = "modified",
    /// What dims the window behind a modal.
    BACKDROP = "backdrop",
}

/// NSH's standard token names (shadcn/ui's), drawn from the roles so the
/// pieces NSH draws itself match the theme. Theme files never set these.
pub(super) const NSH_ALIASES: &[(&str, Role)] = &[
    ("foreground", TEXT),
    ("card", SURFACE),
    ("card-foreground", TEXT),
    ("popover", PANEL),
    ("popover-foreground", TEXT),
    ("primary", ACCENT),
    ("primary-foreground", BACKGROUND),
    ("accent-foreground", BACKGROUND),
    ("ring", ACCENT),
    ("muted", SURFACE),
    ("muted-foreground", TEXT_MUTED),
    ("secondary", SURFACE),
    ("secondary-foreground", TEXT),
    ("destructive", DANGER),
    ("input", BORDER),
];
