//! NSH compile-time assets: the fonts, which the crate's asset registry
//! registers before the first frame. The icons are inline markup
//! (`ui::Icon`); no loose file is read at run time.

use nsh_core::element::{FontAsset, asset};

#[allow(dead_code)]
pub(crate) const IBM_PLEX_MONO_REGULAR: FontAsset =
    asset!("fonts/ibm-plex-mono/IBMPlexMono-Regular.ttf");
#[allow(dead_code)]
pub(crate) const IBM_PLEX_MONO_MEDIUM: FontAsset =
    asset!("fonts/ibm-plex-mono/IBMPlexMono-Medium.ttf");
#[allow(dead_code)]
pub(crate) const IBM_PLEX_MONO_SEMIBOLD: FontAsset =
    asset!("fonts/ibm-plex-mono/IBMPlexMono-SemiBold.ttf");
#[allow(dead_code)]
pub(crate) const IBM_PLEX_MONO_BOLD: FontAsset = asset!("fonts/ibm-plex-mono/IBMPlexMono-Bold.ttf");
