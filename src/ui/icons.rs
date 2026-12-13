//! The app's icons: one family of line glyphs on a 24 × 24 grid, at one
//! stroke width with square ends, drawn in the text color of their cell.

use nsh_core::{element::ImageSrc, prelude::*};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Icon {
    Settings,
    /// A repository: the folder it is in.
    Repository,
    Branch,
    /// Read again; fetch.
    Refresh,
    /// Push, publish.
    Up,
    /// Pull.
    Down,
    /// Merge a branch into the one checked out.
    Merge,
    /// Rename.
    Rename,
    Minimize,
    Maximize,
    /// Back from maximized.
    Restore,
    Close,
    /// Options that change what an action does.
    Options,
    /// A code editor.
    Code,
    /// A terminal.
    Terminal,
}

impl Icon {
    fn paths(self) -> &'static str {
        match self {
            Self::Settings => {
                r#"<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>"#
            }
            Self::Repository => r#"<path d="M3 5h6l2 3h10v11H3z"/>"#,
            Self::Branch => {
                r#"<path d="M6 3v12"/><circle cx="18" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M18 9a9 9 0 0 1-9 9"/>"#
            }
            Self::Refresh => {
                r#"<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/>"#
            }
            Self::Up => r#"<path d="m5 12 7-7 7 7"/><path d="M12 19V5"/>"#,
            Self::Down => r#"<path d="M12 5v14"/><path d="m19 12-7 7-7-7"/>"#,
            Self::Merge => {
                r#"<circle cx="18" cy="18" r="3"/><circle cx="6" cy="6" r="3"/><path d="M6 21V9a9 9 0 0 0 9 9"/>"#
            }
            Self::Rename => r#"<path d="M12 20h9"/><path d="M16.5 3.5l4 4L8 20H4v-4z"/>"#,
            Self::Minimize => r#"<path d="M5 12h14"/>"#,
            Self::Maximize => r#"<rect x="5" y="5" width="14" height="14"/>"#,
            Self::Restore => r#"<path d="M5 9h10v10H5z"/><path d="M9 9V5h10v10h-4"/>"#,
            Self::Close => r#"<path d="M18 6 6 18M6 6l12 12"/>"#,
            Self::Code => r#"<path d="m16 18 6-6-6-6"/><path d="m8 6-6 6 6 6"/>"#,
            Self::Terminal => r#"<path d="m4 17 6-6-6-6"/><path d="M12 19h8"/>"#,
            Self::Options => {
                r#"<path d="M20 7h-9"/><path d="M14 17H5"/><circle cx="17" cy="17" r="3"/><circle cx="7" cy="7" r="3"/>"#
            }
        }
    }

    fn markup(self) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter">{}</svg>"#,
            self.paths()
        )
    }

    /// The glyph, `size` points square, in its cell's text color.
    pub(crate) fn view(self, size: Points) -> Svg {
        svg(ImageSrc::svg_markup(&self.markup()))
            .w(size)
            .h(size)
            .flex_shrink_0()
    }
}
