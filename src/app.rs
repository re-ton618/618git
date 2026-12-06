//! Native Shell lifecycle for the desktop Cargo launcher.
//!
//! `nsh run` and `nsh package` generate their own runners from the same
//! `crate::App` root. This module only exists so that `cargo run` starts
//! the app too.

/// The app's id on the platforms that name apps by one (`nsh.json`'s too).
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
const APP_ID: &str = "com.git618.app";

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub fn run() -> impl std::process::Termination {
    #[cfg(target_os = "linux")]
    use nsh_platform_linux as platform;
    #[cfg(target_os = "macos")]
    use nsh_platform_macos as platform;
    #[cfg(target_os = "windows")]
    use nsh_platform_windows as platform;

    env_logger::init();
    // The crate's UI set is not handed to the platform here: its assets are
    // the fonts, which this launcher gives the root as bytes below, where
    // NSH's own runners read them from the files they package.
    // nsh.json's `window.restoreBounds`, which NSH's runners compile into
    // their root: the window opens where it was left, at `size` the first time.
    let mut window = nsh_core::desktop::MainWindowOptions::default();
    window.restore_bounds = true;
    platform::run_app(
        platform::AppSource::Rust(
            platform::Root::of::<crate::App>()
                .app_id(APP_ID)
                .main_window(window)
                .tokens(crate::theme::tokens())
                .font(
                    include_bytes!("../assets/fonts/ibm-plex-mono/IBMPlexMono-Regular.ttf")
                        .to_vec(),
                )
                .font(
                    include_bytes!("../assets/fonts/ibm-plex-mono/IBMPlexMono-Medium.ttf").to_vec(),
                )
                .font(
                    include_bytes!("../assets/fonts/ibm-plex-mono/IBMPlexMono-SemiBold.ttf")
                        .to_vec(),
                )
                .font(include_bytes!("../assets/fonts/ibm-plex-mono/IBMPlexMono-Bold.ttf").to_vec())
                .appearance(nsh_core::platform::Appearance::Dark),
        ),
        platform::AppOptions {
            title: crate::shell::TITLE.to_owned(),
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            app_id: APP_ID.to_owned(),
            size: (1280, 800),
            appearance: platform::Appearance::Dark,
            ..Default::default()
        },
    )
}
