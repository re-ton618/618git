//! The app's own updates: a check asks the newest GitHub Release's
//! `latest.json`, signed with the update key (`nsh.json`'s `"updater"`),
//! for a newer version; NSH's updater downloads it, replaces the installed
//! app and starts it again.
//!
//! A version found is offered in the app's prompt
//! (`crate::shell::update_prompt`): Ignore, Restart later, Install now. A
//! check of the app's (at launch, then as often as Settings says) offers it
//! once a run, and not once ignored; one the user asks for always does.
//! With [`Updates::on_quit`] (the default) it also downloads by itself and
//! installs as the app quits, unless it is ignored; without, nothing
//! downloads before a press.
//!
//! Only an app `nsh package` made updates: `cargo run` and `nsh run` carry
//! no update configuration. One the user cannot write to (a `.deb`, an
//! `.rpm`, the PKGBUILD's) is told of a version and opens its page.

use std::{
    cell::RefCell,
    fs,
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

use nsh_core::{
    element::Owner,
    platform::{HttpCache, HttpRequest},
    prelude::*,
    runtime::{UpdatePrompt, UpdatePromptOptions, prompt_for_update, set_update_presenter},
};

use crate::storage;

/// How often the schedule looks whether a check is due.
const TICK: Duration = Duration::from_secs(60);
/// How long a download's speed is measured over.
const RATE_WINDOW: Duration = Duration::from_millis(500);
/// The most a manifest or its signature may be.
const SMALL_FILE: usize = 1 << 20;
/// What NSH names the directory a process unpacks an update into, beside
/// the app's, before the process' id and a dot (`nsh_updater::install`).
const STAGED: &str = ".nsh-updater-staged-";

/// Who asked for a check.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Origin {
    /// The app, at launch or on the schedule.
    #[default]
    App,
    /// The user, in Settings.
    User,
}

/// How far an update is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Step {
    /// Nothing checked yet, or what was found was ignored.
    #[default]
    Idle,
    Checking,
    /// The app is the newest version.
    Newest,
    /// The app does not update (a development build).
    Unavailable,
    /// A check, a download or an install failed: why.
    Failed(String),
    /// [`State::release`] is offered, and not downloading.
    Found,
    Downloading {
        received: u64,
        total: Option<u64>,
        /// Bytes a second; 0 until it is measured.
        rate: u64,
    },
    /// Downloaded and unpacked: it installs as the app quits.
    Ready,
    /// Being installed; the app starts again once it is.
    Installing,
}

/// A newer version a check found.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Release {
    /// The app's name, as it was packaged.
    pub name: String,
    /// The version that runs.
    pub current: String,
    pub version: String,
    /// What changed, as Markdown.
    pub notes: Option<String>,
    /// The app installs it itself; else its page opens.
    pub installable: bool,
    /// The user ignored it before: only their own check finds it then, and
    /// it does not install by itself.
    pub ignored: bool,
}

/// What follows a download.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Then {
    /// It installs as the app quits.
    #[default]
    OnQuit,
    /// The app restarts in it, as soon as no `git` runs.
    Relaunch,
}

/// An update, as the views show it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct State {
    pub step: Step,
    /// The version found, while there is one.
    pub release: Option<Release>,
    /// The prompt shows over the app.
    pub prompt: bool,
    pub then: Then,
    /// Where the download's speed was last measured from.
    mark: Option<(Instant, u64)>,
}

impl State {
    /// A check found `release`: the prompt offers it, but to a check of the
    /// app's only once a run.
    fn found(&mut self, release: Release, origin: Origin) {
        let told = self
            .release
            .as_ref()
            .is_some_and(|known| known.version == release.version);
        self.release = Some(release);
        self.step = Step::Found;
        self.prompt |= origin == Origin::User || !told;
    }

    /// A check ended at `step` with no version to offer: one an earlier
    /// check found is still offered.
    fn unfound(&mut self, step: Step) {
        self.step = if self.release.is_some() && step != Step::Newest {
            Step::Found
        } else {
            self.release = None;
            step
        };
    }

    /// The version found is one the app may install without a press.
    fn installs_itself(&self) -> bool {
        self.step == Step::Found
            && self
                .release
                .as_ref()
                .is_some_and(|release| release.installable && !release.ignored)
    }

    /// How far the download is at `now`; its speed is measured over
    /// [`RATE_WINDOW`], and smoothed.
    fn progress(&mut self, received: u64, total: Option<u64>, now: Instant) {
        let before = match self.step {
            Step::Downloading { rate, .. } => rate,
            _ => 0,
        };
        let rate = match self.mark {
            Some((at, from)) if now.duration_since(at) >= RATE_WINDOW => {
                self.mark = Some((now, received));
                let fresh =
                    received.saturating_sub(from) as f64 / now.duration_since(at).as_secs_f64();
                if before == 0 {
                    fresh as u64
                } else {
                    (before as f64 * 0.7 + fresh * 0.3) as u64
                }
            }
            Some(_) => before,
            None => {
                self.mark = Some((now, received));
                0
            }
        };
        self.step = Step::Downloading {
            received,
            total,
            rate,
        };
    }

    /// Closes the prompt. An `Install now` that is still on its way becomes
    /// an install on quit: the user went back to work, and the app does not
    /// restart under it.
    fn close(&mut self) {
        self.prompt = false;
        if self.step != Step::Installing {
            self.then = Then::OnQuit;
        }
    }
}

/// How often the app checks by itself: at launch, then every so many hours;
/// or never.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Interval {
    Off,
    #[default]
    Hourly,
    SixHours,
    TwelveHours,
    Daily,
}

impl Interval {
    pub(crate) const ALL: [Self; 5] = [
        Self::Off,
        Self::Hourly,
        Self::SixHours,
        Self::TwelveHours,
        Self::Daily,
    ];

    /// What Settings saves; 0: never.
    pub(crate) const fn hours(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Hourly => 1,
            Self::SixHours => 6,
            Self::TwelveHours => 12,
            Self::Daily => 24,
        }
    }

    fn from_hours(hours: u32) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|interval| interval.hours() == hours)
    }

    /// The time between two checks; none where the app does not check.
    fn every(self) -> Option<Duration> {
        (self != Self::Off).then(|| Duration::from_secs(u64::from(self.hours()) * 3600))
    }
}

/// What the updates work with, which no view shows.
#[derive(Default)]
struct Work {
    /// The update NSH found, to download and install.
    found: Option<UpdatePrompt>,
    /// Who asked for the check NSH is making.
    origin: Origin,
    /// The download, then the unpacking, on their way: Ignore ends them.
    download: Option<Spawned<()>>,
    /// When the last check began.
    checked: Option<Instant>,
}

/// There is one, made with the updates: their signal of it never changes.
impl PartialEq for Work {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

/// The app's updates. `Copy`: a handle of signals, as the store is.
#[derive(Clone, Copy)]
pub(crate) struct Updates {
    /// The store's owner: a download outlives the panel whose press began
    /// it.
    owner: Owner,
    pub state: Signal<State>,
    /// How often the app checks by itself.
    pub interval: Signal<Interval>,
    /// A version found downloads by itself and installs as the app quits.
    pub on_quit: Signal<bool>,
    work: Signal<Rc<RefCell<Work>>>,
}

impl Updates {
    /// With the saved choices; nothing is checked before [`Self::start`].
    pub(crate) fn new() -> Self {
        let settings = storage::load_settings();
        Self {
            owner: Owner::current(),
            state: signal(State::default()),
            interval: signal(
                settings
                    .update_every
                    .and_then(Interval::from_hours)
                    .unwrap_or_default(),
            ),
            on_quit: signal(settings.update_on_quit.unwrap_or(true)),
            work: signal(Rc::default()),
        }
    }

    /// Starts the updates, once: the prompt in place of NSH's window, a
    /// check at launch unless the user turned checks off, and the schedule.
    /// The app never restarts while `busy` (tracked).
    pub(crate) fn start(self, busy: impl Fn() -> bool + 'static) {
        set_update_presenter(move |found| {
            self.present(found);
            true
        });
        effect(move || {
            let asked = self
                .state
                .with(|state| state.step == Step::Ready && state.then == Then::Relaunch);
            if asked && !busy() {
                untracked(|| self.relaunch());
            }
        });
        if self.interval.get_untracked() != Interval::Off {
            self.check(Origin::App);
        }
        self.run(async move {
            loop {
                timer(TICK).await;
                let checked = self.work().borrow().checked;
                let due =
                    self.interval.get_untracked().every().is_some_and(|every| {
                        checked.is_none_or(|checked| checked.elapsed() >= every)
                    });
                if due {
                    self.check(Origin::App);
                }
            }
        });
    }

    // ----- what the user can do -----------------------------------------

    /// Checks for a newer version. An update on its way stands, and so does
    /// the prompt while it is open.
    pub(crate) fn check(self, origin: Origin) {
        let stands = self.state.with_untracked(|state| {
            state.prompt
                || matches!(
                    state.step,
                    Step::Checking | Step::Downloading { .. } | Step::Ready | Step::Installing
                )
        });
        if stands {
            return;
        }
        self.work().borrow_mut().checked = Some(Instant::now());
        self.settle(Step::Checking);
        self.run(async move {
            match look().await {
                Ok(Found::Unconfigured) => self.unfound(Step::Unavailable),
                Ok(Found::Newest) => self.unfound(Step::Newest),
                Ok(Found::Newer(version)) if origin == Origin::App && is_ignored(&version) => {
                    self.unfound(Step::Idle);
                }
                Ok(Found::Newer(_)) => {
                    self.work().borrow_mut().origin = origin;
                    // NSH finds it again, and hands it to `present`. Quiet:
                    // what goes wrong is said here, not in an alert.
                    prompt_for_update(UpdatePromptOptions::default().quiet(true)).await;
                    let lost = self
                        .state
                        .with_untracked(|state| state.step == Step::Checking);
                    if lost {
                        self.check_failed("the release could not be read".to_owned());
                    }
                }
                Err(error) => self.check_failed(error),
            }
        });
    }

    /// Opens the prompt for the version found.
    pub(crate) fn show(self) {
        self.state
            .update(|state| state.prompt = state.release.is_some());
    }

    /// Closes the prompt and answers nothing: Settings opens it again.
    pub(crate) fn close(self) {
        self.state.update(State::close);
    }

    /// Has the update install as the app quits, downloading it first.
    pub(crate) fn later(self) {
        self.close();
        self.download();
    }

    /// Has the app restart in the update once it is downloaded and no `git`
    /// runs.
    pub(crate) fn install_now(self) {
        self.state.update(|state| state.then = Then::Relaunch);
        self.download();
    }

    /// Ignores the version offered: checks of the app's no longer offer it,
    /// and what is here of it does not install.
    pub(crate) fn ignore(self) {
        let version = self
            .state
            .with_untracked(|state| Some(state.release.as_ref()?.version.clone()));
        storage::update_settings(|settings| settings.ignored_update = version);
        let work = self.work();
        let download = {
            let mut work = work.borrow_mut();
            work.found = None;
            work.download.take()
        };
        if let Some(download) = download {
            download.cancel();
        }
        if let Ok(executable) = std::env::current_exe() {
            unstage(&executable);
        }
        self.state.set(State::default());
    }

    /// Downloads the update found, again after it failed, and unpacks it
    /// beside the app; or opens its page, where the app does not install it
    /// itself.
    pub(crate) fn download(self) {
        let offered = self
            .state
            .with_untracked(|state| matches!(state.step, Step::Found | Step::Failed(_)));
        let found = self.work().borrow().found.clone();
        let Some(found) = found.filter(|_| offered) else {
            return;
        };
        if !found.can_install {
            self.run(async move {
                found.open_url().await;
            });
            return;
        }
        self.state.update(|state| {
            state.mark = None;
            state.progress(0, None, Instant::now());
        });
        let download = self.run(async move {
            let progress = move |received, total| {
                self.state
                    .update(|state| state.progress(received, total, Instant::now()));
            };
            if let Err(error) = found.download(progress).await {
                return self.failed(error);
            }
            // Unpacked now, so that quitting only renames it.
            match found.install_on_quit().await {
                Ok(()) => self.settle(Step::Ready),
                Err(error) => self.failed(error),
            }
        });
        self.work().borrow_mut().download = Some(download);
    }

    /// Keeps how often the app checks; a check that is now due starts at
    /// the schedule's next look.
    pub(crate) fn choose_interval(self, interval: Interval) {
        self.interval.set(interval);
        storage::update_settings(|settings| settings.update_every = Some(interval.hours()));
    }

    /// Keeps whether a version found installs as the app quits; turned on,
    /// that goes for one already offered.
    pub(crate) fn choose_on_quit(self, on_quit: bool) {
        self.on_quit.set(on_quit);
        storage::update_settings(|settings| settings.update_on_quit = Some(on_quit));
        self.download_by_itself();
    }

    // ----- what NSH's updater answers -----------------------------------

    /// Takes the update NSH found: the app's prompt offers it.
    fn present(self, found: &UpdatePrompt) {
        let release = Release {
            name: found.app_name.clone(),
            current: found.current_version.clone(),
            version: found.version.clone(),
            notes: found.notes.clone(),
            installable: found.can_install,
            ignored: is_ignored(&found.version),
        };
        let work = self.work();
        let origin = {
            let mut work = work.borrow_mut();
            work.found = Some(found.clone());
            work.origin
        };
        self.state.update(|state| state.found(release, origin));
        self.download_by_itself();
    }

    fn download_by_itself(self) {
        if self.on_quit.get_untracked() && self.state.with_untracked(State::installs_itself) {
            self.download();
        }
    }

    /// Installs the update; the app quits as the user's quit does and
    /// starts again in the new version.
    fn relaunch(self) {
        let Some(found) = self.work().borrow().found.clone() else {
            return;
        };
        self.settle(Step::Installing);
        self.run(async move {
            if let Err(error) = found.install_and_restart().await {
                self.failed(error);
            }
        });
    }

    fn settle(self, step: Step) {
        self.state.update(|state| state.step = step);
    }

    fn unfound(self, step: Step) {
        self.state.update(|state| state.unfound(step));
    }

    fn check_failed(self, error: String) {
        log::warn!("618git: the check for updates failed: {error}");
        self.unfound(Step::Failed(error));
    }

    fn failed(self, error: String) {
        log::warn!("618git: the update failed: {error}");
        self.settle(Step::Failed(error));
    }

    fn work(self) -> Rc<RefCell<Work>> {
        self.work.get_untracked()
    }

    fn run(self, task: impl Future<Output = ()> + 'static) -> Spawned<()> {
        self.owner.run(|| spawn(task))
    }
}

fn is_ignored(version: &str) -> bool {
    storage::load_settings().ignored_update.as_deref() == Some(version)
}

/// Removes what this process unpacked to install as it quits. NSH has no
/// call that takes such an install back; without what it unpacked it fails,
/// which leaves the app as it was.
fn unstage(executable: &Path) {
    let mine = format!("{STAGED}{}.", std::process::id());
    // Beside the app's directory, or on macOS its `.app`.
    for beside in executable.ancestors().skip(2).take(3) {
        for entry in fs::read_dir(beside).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with(&mine)
                && let Err(error) = fs::remove_dir_all(entry.path())
            {
                log::warn!("618git: the ignored version stays: {error}");
            }
        }
    }
}

/// What a check found.
enum Found {
    /// The app carries no update configuration: a development build.
    Unconfigured,
    Newest,
    /// This version.
    Newer(String),
}

/// Asks the release's manifest for a newer version, as NSH's updater does.
/// The app asks first because NSH does not tell a failed check from none
/// found.
async fn look() -> Result<Found, String> {
    let config = match fetch("asset:/nsh-updater.json").await {
        Ok(response) if response.ok() => response.body,
        Ok(_) | Err(_) => return Ok(Found::Unconfigured),
    };
    let config = nsh_updater::Config::parse(&config).map_err(|error| error.to_string())?;
    let manifest = small_file(config.manifest_url()).await?;
    let signature = match config.signature_url() {
        Some(url) => Some(small_file(url).await?),
        None => None,
    };
    let available = config
        .check(&manifest, signature.as_deref(), &nsh_updater::platform())
        .map_err(|error| error.to_string())?;
    Ok(available.map_or(Found::Newest, |available| Found::Newer(available.version)))
}

/// A small file (the manifest, its signature), whole and fresh.
async fn small_file(url: String) -> Result<Vec<u8>, String> {
    let response = fetch(HttpRequest::get(url.as_str()).cache(HttpCache::NoStore))
        .await
        .map_err(|error| format!("{url}: {error}"))?;
    if !response.ok() {
        return Err(format!("{url}: HTTP {}", response.status()));
    }
    if response.body.len() > SMALL_FILE {
        return Err(format!("{url}: over 1 MiB"));
    }
    Ok(response.body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str) -> Release {
        Release {
            version: version.to_owned(),
            installable: true,
            ..Release::default()
        }
    }

    #[test]
    fn a_version_is_offered_once_a_run_and_whenever_the_user_asks() {
        let mut state = State::default();
        state.found(release("1.1.0"), Origin::App);
        assert!(state.prompt);
        state.close();
        state.found(release("1.1.0"), Origin::App);
        assert!(!state.prompt, "closed, and the same version again");
        assert_eq!(state.step, Step::Found, "Settings still opens it");
        state.found(release("1.1.0"), Origin::User);
        assert!(state.prompt);
        state.close();
        state.found(release("1.2.0"), Origin::App);
        assert!(state.prompt, "a newer one");
    }

    #[test]
    fn a_version_installs_itself_unless_ignored_or_not_the_apps_to_install() {
        let found = |release| {
            let mut state = State::default();
            state.found(release, Origin::User);
            state.installs_itself()
        };
        assert!(found(release("1.1.0")));
        assert!(!found(Release {
            ignored: true,
            ..release("1.1.0")
        }));
        assert!(!found(Release {
            installable: false,
            ..release("1.1.0")
        }));
    }

    #[test]
    fn a_check_that_fails_keeps_what_an_earlier_one_found() {
        let failed = || Step::Failed("offline".to_owned());
        let mut state = State::default();
        state.unfound(failed());
        assert_eq!(state.step, failed());
        state.found(release("1.1.0"), Origin::App);
        state.unfound(failed());
        assert_eq!(state.step, Step::Found);
        // The release was taken back.
        state.unfound(Step::Newest);
        assert_eq!((state.step, state.release), (Step::Newest, None));
    }

    #[test]
    fn closing_the_prompt_takes_the_restart_back_but_not_the_install() {
        let mut state = State::default();
        state.found(release("1.1.0"), Origin::User);
        state.then = Then::Relaunch;
        state.progress(1, Some(2), Instant::now());
        state.close();
        assert_eq!(state.then, Then::OnQuit);
        assert!(matches!(state.step, Step::Downloading { .. }));
    }

    #[test]
    fn a_downloads_speed_is_measured_over_a_while() {
        let start = Instant::now();
        let mut state = State::default();
        let mut rate = |received, after| {
            state.progress(received, None, start + Duration::from_millis(after));
            match state.step {
                Step::Downloading { rate, .. } => rate,
                _ => unreachable!(),
            }
        };
        assert_eq!(rate(0, 0), 0);
        assert_eq!(rate(500, 100), 0, "too soon to tell");
        assert_eq!(rate(1_000, 1_000), 1_000);
        assert_eq!(rate(1_100, 1_100), 1_000, "it stands between two looks");
        assert_eq!(rate(3_000, 2_000), 1_300, "smoothed");
    }

    #[test]
    fn an_interval_is_saved_by_its_hours() {
        for interval in Interval::ALL {
            assert_eq!(Interval::from_hours(interval.hours()), Some(interval));
        }
        assert_eq!(Interval::from_hours(5), None);
        assert_eq!(Interval::Off.every(), None);
        assert_eq!(Interval::Daily.every(), Some(Duration::from_secs(86_400)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_ignored_update_that_was_unpacked_leaves_the_app_as_it_was() {
        use std::os::unix::fs::PermissionsExt as _;

        let directory = tempfile::tempdir().unwrap();
        let app = |parent: &str, says: &str| {
            let root = directory.path().join(parent).join("app");
            fs::create_dir_all(&root).unwrap();
            fs::write(root.join("618git"), says).unwrap();
            fs::set_permissions(root.join("618git"), fs::Permissions::from_mode(0o755)).unwrap();
            root
        };
        let installed = app("opt", "old");
        app("new", "new");
        let archive = directory.path().join("new.tar.gz");
        let packed = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(directory.path().join("new"))
            .arg("app")
            .status()
            .unwrap();
        assert!(packed.success());

        let executable = installed.join("618git");
        let installation =
            nsh_updater::install::Installation::directory(&installed, &executable).unwrap();
        let staged = installation.stage(&archive).unwrap();
        unstage(&executable);
        assert!(staged.finish().is_err());
        assert_eq!(fs::read_to_string(&executable).unwrap(), "old");
        let beside = fs::read_dir(directory.path().join("opt")).unwrap();
        assert_eq!(beside.count(), 1, "nothing is left beside the app");

        // Unpacked and not ignored, it installs.
        installation.stage(&archive).unwrap().finish().unwrap();
        assert_eq!(fs::read_to_string(&executable).unwrap(), "new");
    }
}
