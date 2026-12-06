//! The app's state, and everything that changes it.
//!
//! One [`Store`] is made by the shell and handed to every view (it is
//! `Copy`). Its fields are signals: a view reads the ones it shows and is
//! drawn again when they change. Its methods are what the user can do;
//! each runs its `git` off the UI thread ([`crate::git`] blocks) and
//! writes the answer back into the signals.

use std::{
    path::PathBuf,
    rc::Rc,
    sync::{
        Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use nsh_core::{element::Owner, file_dialog::OpenDialog, prelude::*};

use crate::{
    git::{self, Branch, Commit, CommitDetail, Diff, FileStatus, Repo, Staged, Status},
    storage,
    theme::ActiveTheme,
    ui::{Mark, Voice},
};

/// How long a strip that says something went well stays.
const PASSED_FOR: Duration = Duration::from_secs(4);

/// What the sidebar lists.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tab {
    /// The working tree's changes, and the commit form.
    Changes,
    /// The commits behind what is checked out.
    History,
}

/// The diff a view shows.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum DiffState {
    /// Nothing is selected to show one of.
    Nothing,
    Loading,
    Ready(Rc<Diff>),
    Failed(String),
}

/// Something that takes long enough to say so, and that the controls wait
/// for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Busy {
    Committing,
    Fetching,
    Pulling,
    Pushing,
    Publishing,
    Switching,
    Discarding,
}

impl Busy {
    /// What its strip says.
    pub(crate) const fn says(self) -> &'static str {
        match self {
            Self::Committing => "Committing…",
            Self::Fetching => "Fetching…",
            Self::Pulling => "Pulling…",
            Self::Pushing => "Pushing…",
            Self::Publishing => "Publishing the branch…",
            Self::Switching => "Switching branches…",
            Self::Discarding => "Discarding…",
        }
    }
}

/// What a strip says, and how.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Said {
    pub voice: Voice,
    pub text: String,
}

impl Said {
    fn new(voice: Voice, text: impl Into<String>) -> Self {
        Self {
            voice,
            text: text.into(),
        }
    }
}

/// What the app bar's sync cell does when pressed: the one step that brings
/// the branch and its upstream closer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Sync {
    /// There is no remote to talk to.
    NoRemote,
    /// The branch is not on `remote` yet.
    Publish { remote: String, branch: String },
    /// The upstream has this many commits the branch has not.
    Pull(u32),
    /// The branch has this many commits its upstream has not.
    Push(u32),
    /// Nothing known to move: ask the remotes what is new.
    Fetch,
}

/// Runs the jobs that change a repository one at a time, in the order they
/// were asked for: two `git`s writing one index at once fail on its lock,
/// and a commit must not overtake the staging pressed before it.
struct Lane {
    /// The next ticket to hand out.
    next: AtomicU64,
    /// The ticket whose job may run.
    serving: Mutex<u64>,
    turn: Condvar,
}

static LANE: Lane = Lane {
    next: AtomicU64::new(0),
    serving: Mutex::new(0),
    turn: Condvar::new(),
};

impl Lane {
    /// A place in the line, taken when the job is asked for.
    fn ticket(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    /// Waits for `ticket`'s turn and runs `job`. The next ticket is served
    /// when it returns, and also when it panics.
    fn run<T>(&self, ticket: u64, job: impl FnOnce() -> T) -> T {
        struct Served<'a>(&'a Lane);
        impl Drop for Served<'_> {
            fn drop(&mut self) {
                let mut serving = self
                    .0
                    .serving
                    .lock()
                    .unwrap_or_else(|held| held.into_inner());
                *serving += 1;
                self.0.turn.notify_all();
            }
        }

        let mut serving = self.serving.lock().unwrap_or_else(|held| held.into_inner());
        while *serving != ticket {
            serving = self
                .turn
                .wait(serving)
                .unwrap_or_else(|held| held.into_inner());
        }
        drop(serving);
        let _served = Served(self);
        job()
    }
}

/// The folder named on the command line (`618git <folder>`), whose
/// repository opens instead of the one that was open last.
fn asked_for() -> Option<PathBuf> {
    if cfg!(test) {
        // A test binary's arguments are its filters.
        return None;
    }
    std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
}

/// The app's state. `Copy`: a handle of signals, as each of them is.
#[derive(Clone, Copy)]
pub(crate) struct Store {
    /// The shell's owner: what a method starts lives as long as the app,
    /// not as long as the cell whose press called it.
    owner: Owner,
    pub theme: ActiveTheme,

    /// The repository shown.
    pub repo: Signal<Option<Repo>>,
    /// The saved repository is being opened: nothing to show yet.
    pub restoring: Signal<bool>,
    /// The repositories opened before, the latest first.
    pub recent: Signal<Vec<String>>,
    /// What the entry form says about the last try to open one.
    pub opening: Signal<Option<Said>>,

    pub status: Signal<Rc<Status>>,
    pub branches: Signal<Rc<Vec<Branch>>>,
    pub remotes: Signal<Vec<String>>,
    pub tab: Signal<Tab>,

    /// The changed file whose diff shows, by its path.
    pub selected: Signal<Option<String>>,
    pub diff: Signal<DiffState>,
    /// The commit message being written.
    pub summary: Signal<String>,
    pub description: Signal<String>,
    /// The changed file the user asked to discard, until they confirm.
    pub discarding: Signal<Option<String>>,

    pub commits: Signal<Rc<Vec<Commit>>>,
    /// Every commit is loaded: there is no more to ask for.
    history_end: Signal<bool>,
    history_loading: Signal<bool>,
    /// The commit opened, by its id.
    pub commit: Signal<Option<String>>,
    pub detail: Signal<Option<Rc<CommitDetail>>>,
    /// The file of the opened commit whose diff shows.
    pub commit_file: Signal<Option<String>>,
    pub commit_diff: Signal<DiffState>,

    pub busy: Signal<Option<Busy>>,
    /// What the last thing done has to say.
    pub said: Signal<Option<Said>>,

    /// Count the diffs and the details asked for, so that an answer that
    /// comes after a later question was asked is dropped.
    diff_turn: Signal<u64>,
    detail_turn: Signal<u64>,
    commit_diff_turn: Signal<u64>,
}

impl Store {
    /// Made once, by the shell: draws the app in its saved theme and opens
    /// the repository that was open last.
    pub(crate) fn new() -> Self {
        let settings = storage::load_settings();
        let store = Self {
            owner: Owner::current(),
            theme: ActiveTheme::restore(),
            repo: signal(None),
            restoring: signal(settings.open.is_some()),
            recent: signal(settings.recent.clone()),
            opening: signal(None),
            status: signal(Rc::default()),
            branches: signal(Rc::default()),
            remotes: signal(Vec::new()),
            tab: signal(Tab::Changes),
            selected: signal(None),
            diff: signal(DiffState::Nothing),
            summary: signal(String::new()),
            description: signal(String::new()),
            discarding: signal(None),
            commits: signal(Rc::default()),
            history_end: signal(false),
            history_loading: signal(false),
            commit: signal(None),
            detail: signal(None),
            commit_file: signal(None),
            commit_diff: signal(DiffState::Nothing),
            busy: signal(None),
            said: signal(None),
            diff_turn: signal(0),
            detail_turn: signal(0),
            commit_diff_turn: signal(0),
        };
        if let Some(path) = asked_for().or(settings.open.map(PathBuf::from)) {
            store.restoring.set(true);
            store.open(path);
        }
        store
    }

    // ----- running Git -------------------------------------------------

    /// Runs `job` on the open repository off the UI thread, in line with
    /// the other jobs, and hands its answer to `then` back on it. The
    /// answer of a repository closed meanwhile is dropped.
    fn work<T: Send + 'static>(
        self,
        job: impl FnOnce(&Repo) -> git::Result<T> + Send + 'static,
        then: impl FnOnce(git::Result<T>) + 'static,
    ) {
        let Some(repo) = self.repo.get_untracked() else {
            return;
        };
        let (asked, ticket) = (repo.clone(), LANE.ticket());
        // Started here, not in the task: the ticket is always served.
        let running = blocking(move || LANE.run(ticket, || job(&asked)));
        self.owner.run(|| {
            spawn(async move {
                let result = running.await.unwrap_or_else(|error| {
                    Err(git::Error::new(format!("Git's job stopped: {error}.")))
                });
                if self
                    .repo
                    .with_untracked(|open| open.as_ref() == Some(&repo))
                {
                    then(result);
                }
            });
        });
    }

    /// [`Self::work`] for what talks to a remote: out of the line, so that
    /// the changes can still be read and staged while it runs.
    fn network<T: Send + 'static>(
        self,
        job: impl FnOnce(&Repo) -> git::Result<T> + Send + 'static,
        then: impl FnOnce(git::Result<T>) + 'static,
    ) {
        let Some(repo) = self.repo.get_untracked() else {
            return;
        };
        let asked = repo.clone();
        let running = blocking(move || job(&asked));
        self.owner.run(|| {
            spawn(async move {
                let result = running.await.unwrap_or_else(|error| {
                    Err(git::Error::new(format!("Git's job stopped: {error}.")))
                });
                if self
                    .repo
                    .with_untracked(|open| open.as_ref() == Some(&repo))
                {
                    then(result);
                }
            });
        });
    }

    /// Runs a job that changes the repository while the controls wait
    /// (`busy`), says how it went (`passed`, or Git's own words), and reads
    /// the repository again.
    fn act(
        self,
        busy: Busy,
        remote: bool,
        passed: impl Into<String>,
        job: impl FnOnce(&Repo) -> git::Result<()> + Send + 'static,
        then: impl FnOnce() + 'static,
    ) {
        if self.busy.get_untracked().is_some() {
            return;
        }
        let passed = passed.into();
        self.busy.set(Some(busy));
        self.said.set(None);
        let done = move |result: git::Result<()>| {
            self.busy.set(None);
            match result {
                Ok(()) => {
                    self.say(Voice::Passed, passed);
                    then();
                }
                Err(error) => self.say(Voice::Failed, error.to_string()),
            }
            self.refresh();
            self.load_history();
        };
        if remote {
            self.network(job, done);
        } else {
            self.work(job, done);
        }
    }

    /// Shows `text` in the sidebar's strip. What went well goes by itself
    /// after a while; the rest stays until the next thing is done.
    fn say(self, voice: Voice, text: impl Into<String>) {
        let said = Said::new(voice, text);
        self.said.set(Some(said.clone()));
        if voice == Voice::Passed {
            self.owner.run(|| {
                set_timeout(PASSED_FOR, move || {
                    if self.said.with_untracked(|now| now.as_ref() == Some(&said)) {
                        self.said.set(None);
                    }
                });
            });
        }
    }

    // ----- repositories ------------------------------------------------

    /// Opens the repository `path` is in, and remembers it.
    pub(crate) fn open(self, path: PathBuf) {
        self.opening
            .set(Some(Said::new(Voice::Plain, "Opening the repository…")));
        let running = blocking(move || Repo::open(&path));
        self.owner.run(|| {
            spawn(async move {
                let result = running
                    .await
                    .unwrap_or_else(|error| Err(git::Error::new(error.to_string())));
                self.restoring.set(false);
                match result {
                    Ok(repo) => self.opened(repo),
                    Err(error) => self.not_opened(error.to_string()),
                }
            });
        });
    }

    /// Says why a repository did not open, where the user is looking: in
    /// the entry form, or in the sidebar of the repository that stays open.
    fn not_opened(self, why: String) {
        if self.repo.with_untracked(|repo| repo.is_some()) {
            self.opening.set(None);
            self.say(Voice::Failed, why);
        } else {
            // What did not open is not what to open next time.
            storage::update_settings(|settings| settings.open = None);
            self.opening.set(Some(Said::new(Voice::Failed, why)));
        }
    }

    fn opened(self, repo: Repo) {
        let path = repo.root().display().to_string();
        storage::update_settings(|settings| {
            settings.remember(&path);
            settings.open = Some(path.clone());
        });
        batch(|| {
            self.recent.set(storage::load_settings().recent);
            self.opening.set(None);
            self.forget();
            self.repo.set(Some(repo));
        });
        self.refresh();
    }

    /// Closes the open repository; the entry form shows again.
    pub(crate) fn close(self) {
        storage::update_settings(|settings| settings.open = None);
        batch(|| {
            self.forget();
            self.repo.set(None);
        });
    }

    /// Everything known of the repository that was open.
    fn forget(self) {
        self.status.set(Rc::default());
        self.branches.set(Rc::default());
        self.remotes.set(Vec::new());
        self.tab.set(Tab::Changes);
        self.selected.set(None);
        self.diff.set(DiffState::Nothing);
        self.summary.set(String::new());
        self.description.set(String::new());
        self.discarding.set(None);
        self.commits.set(Rc::default());
        self.history_end.set(false);
        self.history_loading.set(false);
        self.commit.set(None);
        self.detail.set(None);
        self.commit_file.set(None);
        self.commit_diff.set(DiffState::Nothing);
        self.busy.set(None);
        self.said.set(None);
    }

    /// Asks the user for a repository's folder, in the system's dialog.
    pub(crate) fn choose_folder(self) {
        let dialog = OpenDialog::folders()
            .title("Open repository")
            .button_label("Open");
        self.owner.run(|| {
            spawn(async move {
                match pick_paths(dialog).await {
                    Ok(picked) => {
                        if let Some(path) = picked.into_iter().flatten().next() {
                            self.open(path);
                        }
                    }
                    Err(error) => {
                        self.not_opened(format!("The folder dialog did not open: {error}."));
                    }
                }
            });
        });
    }

    /// Takes `path` out of the repositories remembered.
    pub(crate) fn forget_recent(self, path: &str) {
        storage::update_settings(|settings| settings.recent.retain(|known| known != path));
        self.recent.set(storage::load_settings().recent);
    }

    // ----- the working tree --------------------------------------------

    /// Reads the repository again: what is checked out, what changed, the
    /// branches and the remotes. Asked for after everything the app does,
    /// and whenever its window gets the focus back.
    pub(crate) fn refresh(self) {
        self.work(
            |repo| Ok((repo.status()?, repo.branches()?, repo.remotes()?)),
            move |result| match result {
                Ok((status, branches, remotes)) => {
                    let head_moved = self.status.with_untracked(|was| was.head != status.head);
                    batch(|| {
                        // The selection follows the file; when it is gone,
                        // the first one takes its place.
                        let selected = self
                            .selected
                            .get_untracked()
                            .filter(|path| status.file(path).is_some())
                            .or_else(|| status.files.first().map(|file| file.path.clone()));
                        self.selected.set(selected);
                        let discarding = self
                            .discarding
                            .get_untracked()
                            .filter(|path| status.file(path).is_some());
                        self.discarding.set(discarding);
                        self.status.set(Rc::new(status));
                        self.branches.set(Rc::new(branches));
                        self.remotes.set(remotes);
                    });
                    self.load_diff();
                    if head_moved || self.tab.get_untracked() == Tab::History {
                        self.load_history();
                    }
                }
                Err(error) => self.say(Voice::Failed, error.to_string()),
            },
        );
    }

    /// Shows `tab` in the sidebar.
    pub(crate) fn show(self, tab: Tab) {
        self.tab.set(tab);
        if tab == Tab::History {
            self.load_history();
        }
    }

    /// Shows the diff of the changed file at `path`.
    pub(crate) fn select(self, path: &str) {
        if self
            .selected
            .with_untracked(|now| now.as_deref() == Some(path))
        {
            return;
        }
        self.selected.set(Some(path.to_owned()));
        self.load_diff();
    }

    fn load_diff(self) {
        let turn = self.diff_turn.get_untracked() + 1;
        self.diff_turn.set(turn);
        let status = self.status.get_untracked();
        let file = self
            .selected
            .get_untracked()
            .and_then(|path| status.file(&path).cloned());
        let Some(file) = file else {
            self.diff.set(DiffState::Nothing);
            return;
        };
        // What shows stays until its replacement is read: a refresh that
        // finds the same diff then changes nothing on screen.
        if !matches!(self.diff.get_untracked(), DiffState::Ready(_)) {
            self.diff.set(DiffState::Loading);
        }
        let has_commits = status.head.has_commits();
        self.work(
            move |repo| repo.diff_change(&file, has_commits),
            move |result| {
                if self.diff_turn.get_untracked() == turn {
                    self.diff.set(match result {
                        Ok(diff) => DiffState::Ready(Rc::new(diff)),
                        Err(error) => DiffState::Failed(error.to_string()),
                    });
                }
            },
        );
    }

    /// A job that changes the index or the working tree at once (no strip
    /// while it runs): what it failed with is said, and the repository is
    /// read again either way.
    fn change(self, job: impl FnOnce(&Repo) -> git::Result<()> + Send + 'static) {
        self.work(job, move |result| {
            if let Err(error) = result {
                self.say(Voice::Failed, error.to_string());
            }
            self.refresh();
        });
    }

    /// Stages the changed file at `path`, or unstages it when all of it is
    /// staged.
    pub(crate) fn toggle_staged(self, path: &str) {
        let status = self.status.get_untracked();
        let Some(file) = status.file(path).cloned() else {
            return;
        };
        let has_commits = status.head.has_commits();
        self.change(move |repo| {
            if file.staged == Staged::All {
                repo.unstage(&file, has_commits)
            } else {
                repo.stage(&file)
            }
        });
    }

    /// How much of every change is staged (tracked): the mark of the cell
    /// that stages them all.
    pub(crate) fn all_staged(self) -> Mark {
        self.status.with(|status| {
            let staged = |file: &FileStatus| file.staged == Staged::All;
            if status.files.is_empty() || status.staged_count() == 0 {
                Mark::Unchecked
            } else if status.files.iter().all(staged) {
                Mark::Checked
            } else {
                Mark::Partly
            }
        })
    }

    /// Stages every change, or unstages them all when all are staged.
    pub(crate) fn toggle_all_staged(self) {
        let unstage = untracked(|| self.all_staged()) == Mark::Checked;
        let has_commits = self
            .status
            .with_untracked(|status| status.head.has_commits());
        self.change(move |repo| {
            if unstage {
                repo.unstage_all(has_commits)
            } else {
                repo.stage_all()
            }
        });
    }

    /// Asks whether to discard the change at `path`: the changes' confirm
    /// row shows until it is answered.
    pub(crate) fn ask_discard(self, path: &str) {
        self.discarding.set(Some(path.to_owned()));
    }

    /// The answer to [`Self::ask_discard`]: throws the change away when
    /// `confirmed`.
    pub(crate) fn answer_discard(self, confirmed: bool) {
        let Some(path) = self.discarding.get_untracked() else {
            return;
        };
        self.discarding.set(None);
        let status = self.status.get_untracked();
        let Some(file) = status.file(&path).cloned().filter(|_| confirmed) else {
            return;
        };
        let has_commits = status.head.has_commits();
        let passed = format!("Discarded the changes to {}.", file.name());
        self.act(
            Busy::Discarding,
            false,
            passed,
            move |repo| repo.discard(&file, has_commits),
            || {},
        );
    }

    /// Whether there is a commit to make (tracked): something staged, a
    /// summary, and nothing else running.
    pub(crate) fn can_commit(self) -> bool {
        self.busy.get().is_none()
            && self.status.with(|status| status.staged_count() > 0)
            && self.summary.with(|summary| !summary.trim().is_empty())
    }

    /// Commits what is staged with the message being written.
    pub(crate) fn commit(self) {
        if !untracked(|| self.can_commit()) {
            return;
        }
        let (summary, description) = (
            self.summary.get_untracked(),
            self.description.get_untracked(),
        );
        let passed = format!("Committed “{}”.", summary.trim());
        self.act(
            Busy::Committing,
            false,
            passed,
            move |repo| repo.commit(&summary, &description),
            move || {
                self.summary.set(String::new());
                self.description.set(String::new());
            },
        );
    }

    // ----- the history -------------------------------------------------

    /// Reads the newest commits. The list is replaced only when they are
    /// not the ones it starts with, so that reading again keeps what was
    /// scrolled to and opened.
    pub(crate) fn load_history(self) {
        self.work(
            |repo| repo.log(0, git::PAGE),
            move |result| match result {
                Ok(page) => {
                    let same = self.commits.with_untracked(|known| {
                        known.len() >= page.len() && known[..page.len()] == page[..]
                    }) && !page.is_empty();
                    if !same {
                        self.history_end.set(page.len() < git::PAGE);
                        self.commits.set(Rc::new(page));
                    }
                    // The opened commit stays open while it is listed; else
                    // the newest opens.
                    let commits = self.commits.get_untracked();
                    let open = self.commit.get_untracked();
                    let listed = open
                        .as_ref()
                        .is_some_and(|id| commits.iter().any(|commit| &commit.id == id));
                    if !listed {
                        match commits.first() {
                            Some(first) => self.open_commit(&first.id.clone()),
                            None => batch(|| {
                                self.commit.set(None);
                                self.detail.set(None);
                                self.commit_file.set(None);
                                self.commit_diff.set(DiffState::Nothing);
                            }),
                        }
                    }
                }
                Err(error) => self.say(Voice::Failed, error.to_string()),
            },
        );
    }

    /// Reads the next commits after the ones listed, when there are more.
    pub(crate) fn load_more_history(self) {
        if self.history_end.get_untracked() || self.history_loading.get_untracked() {
            return;
        }
        let known = self.commits.with_untracked(|commits| commits.len());
        if known == 0 {
            return;
        }
        self.history_loading.set(true);
        self.work(
            move |repo| repo.log(known, git::PAGE),
            move |result| {
                self.history_loading.set(false);
                let Ok(page) = result else { return };
                self.history_end.set(page.len() < git::PAGE);
                // The list may have been read again meanwhile: the page
                // only goes after the commits it was asked to follow.
                if self.commits.with_untracked(|commits| commits.len()) == known {
                    let mut commits = (*self.commits.get_untracked()).clone();
                    commits.extend(page);
                    self.commits.set(Rc::new(commits));
                }
            },
        );
    }

    /// Opens the commit `id`: its message, its files, and the diff of the
    /// first of them.
    pub(crate) fn open_commit(self, id: &str) {
        let commit = self
            .commits
            .with_untracked(|commits| commits.iter().find(|commit| commit.id == id).cloned());
        let Some(commit) = commit else { return };
        let turn = self.detail_turn.get_untracked() + 1;
        self.detail_turn.set(turn);
        self.commit.set(Some(commit.id.clone()));
        self.work(
            move |repo| repo.commit_detail(&commit),
            move |result| {
                if self.detail_turn.get_untracked() != turn {
                    return;
                }
                match result {
                    Ok(detail) => {
                        let first = detail.files.first().map(|file| file.path.clone());
                        batch(|| {
                            self.detail.set(Some(Rc::new(detail)));
                            self.commit_file.set(first);
                        });
                        self.load_commit_diff();
                    }
                    Err(error) => self.say(Voice::Failed, error.to_string()),
                }
            },
        );
    }

    /// Shows the diff of the opened commit's file at `path`.
    pub(crate) fn select_commit_file(self, path: &str) {
        if self
            .commit_file
            .with_untracked(|now| now.as_deref() == Some(path))
        {
            return;
        }
        self.commit_file.set(Some(path.to_owned()));
        self.load_commit_diff();
    }

    fn load_commit_diff(self) {
        let turn = self.commit_diff_turn.get_untracked() + 1;
        self.commit_diff_turn.set(turn);
        let detail = self.detail.get_untracked();
        let file = self.commit_file.get_untracked().and_then(|path| {
            let detail = detail.as_ref()?;
            let file = detail.files.iter().find(|file| file.path == path)?;
            Some((detail.commit.id.clone(), file.clone()))
        });
        let Some((id, file)) = file else {
            self.commit_diff.set(DiffState::Nothing);
            return;
        };
        if !matches!(self.commit_diff.get_untracked(), DiffState::Ready(_)) {
            self.commit_diff.set(DiffState::Loading);
        }
        self.work(
            move |repo| repo.diff_commit_file(&id, &file),
            move |result| {
                if self.commit_diff_turn.get_untracked() == turn {
                    self.commit_diff.set(match result {
                        Ok(diff) => DiffState::Ready(Rc::new(diff)),
                        Err(error) => DiffState::Failed(error.to_string()),
                    });
                }
            },
        );
    }

    // ----- branches and remotes ----------------------------------------

    /// Checks `branch` out.
    pub(crate) fn checkout(self, branch: &Branch) {
        if branch.current {
            return;
        }
        let branch = branch.clone();
        let passed = format!("Switched to {}.", branch.local_name());
        self.act(
            Busy::Switching,
            false,
            passed,
            move |repo| repo.checkout(&branch),
            || {},
        );
    }

    /// Makes branch `name` where the repository is, and checks it out;
    /// `then` runs once it is.
    pub(crate) fn create_branch(self, name: &str, then: impl FnOnce() + 'static) {
        let name = name.trim().to_owned();
        let passed = format!("Made the branch {name} and switched to it.");
        self.act(
            Busy::Switching,
            false,
            passed,
            move |repo| repo.create_branch(&name),
            then,
        );
    }

    /// What the sync cell would do now (tracked).
    pub(crate) fn sync(self) -> Sync {
        let remotes = self.remotes.get();
        let Some(first) = remotes.first() else {
            return Sync::NoRemote;
        };
        self.status.with(|status| {
            if status.upstream.is_none() {
                return match &status.head {
                    git::Head::Branch(branch) => Sync::Publish {
                        remote: first.clone(),
                        branch: branch.clone(),
                    },
                    _ => Sync::Fetch,
                };
            }
            if status.behind > 0 {
                Sync::Pull(status.behind)
            } else if status.ahead > 0 {
                Sync::Push(status.ahead)
            } else {
                Sync::Fetch
            }
        })
    }

    /// Does what [`Self::sync`] says.
    pub(crate) fn run_sync(self) {
        match untracked(|| self.sync()) {
            Sync::NoRemote => {}
            Sync::Fetch => self.fetch(),
            Sync::Pull(_) => self.act(Busy::Pulling, true, "Pulled.", |repo| repo.pull(), || {}),
            Sync::Push(_) => self.act(Busy::Pushing, true, "Pushed.", |repo| repo.push(), || {}),
            Sync::Publish { remote, branch } => {
                let passed = format!("Published {branch} to {remote}.");
                self.act(
                    Busy::Publishing,
                    true,
                    passed,
                    move |repo| repo.publish(&remote, &branch),
                    || {},
                );
            }
        }
    }

    /// Asks the remotes what is new.
    pub(crate) fn fetch(self) {
        self.act(Busy::Fetching, true, "Fetched.", |repo| repo.fetch(), || {});
    }
}
