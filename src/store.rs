//! The app's state, and everything that changes it.
//!
//! One [`Store`] is made by the shell and handed to every view (it is
//! `Copy`). Its fields are signals: a view reads the ones it shows and is
//! drawn again when they change. Its methods are what the user can do;
//! each runs its `git` off the UI thread ([`crate::git`] blocks) and
//! writes the answer back into the signals.

use std::{
    collections::BTreeSet,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use nsh_core::{element::Owner, file_dialog::OpenDialog, prelude::*};

use crate::{
    apps::Apps,
    git::{
        self, Blame, BlameOf, Branch, ChangeKind, Commit, CommitDetail, Deletion, Diff, FileStatus,
        Graph, Identity, LastCommit, LogFilter, Merged, Operation, OperationKind, Outcome,
        Progress, Repo, Side, Staged, Stash, Status,
    },
    storage,
    theme::ActiveTheme,
    ui::{Mark, Voice},
    updates::Updates,
};

/// How long a strip that says something went well stays.
const PASSED_FOR: Duration = Duration::from_secs(4);
/// How often a clone's progress is taken from the thread that hears it.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// How long the history's search field rests before what it holds is
/// searched: a pause in the typing, not every key.
const SEARCH_AFTER: Duration = Duration::from_millis(120);

/// What the sidebar lists.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tab {
    /// The working tree's changes, and the commit form.
    Changes,
    /// The commits behind what is checked out.
    History,
    /// The changes put aside.
    Stashes,
}

/// What the entry form is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Entry {
    /// Opening a repository that is on this machine.
    Open,
    /// Cloning one from its URL.
    Clone,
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

/// The blame a view shows.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum BlameState {
    /// There is no file to blame.
    Nothing,
    /// The file is new: no commit has a line of it yet.
    New,
    Loading,
    Ready(Rc<Blame>),
    Failed(String),
}

/// What there is to blame of the file shown.
enum Blamed {
    /// No file shows.
    Nothing,
    /// The file is new: no commit has a line of it yet.
    New,
    Of(BlameOf),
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
    Undoing,
    AddingRemote,
    Renaming,
    Deleting,
    Merging,
    Aborting,
    Continuing,
    Skipping,
    Picking,
    Reverting,
    Tagging,
    Stashing,
    Restoring,
    Dropping,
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
            Self::Undoing => "Undoing the commit…",
            Self::AddingRemote => "Adding the remote…",
            Self::Renaming => "Renaming the branch…",
            Self::Deleting => "Deleting the branch…",
            Self::Merging => "Merging…",
            Self::Aborting => "Aborting…",
            Self::Continuing => "Continuing…",
            Self::Skipping => "Skipping the commit…",
            Self::Picking => "Cherry-picking…",
            Self::Reverting => "Reverting…",
            Self::Tagging => "Tagging…",
            Self::Stashing => "Stashing the changes…",
            Self::Restoring => "Bringing the stash back…",
            Self::Dropping => "Dropping the stash…",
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

/// A line is only ever itself: the store's signal of it never changes.
impl PartialEq for Lane {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Lane {
    fn new() -> Self {
        Self {
            next: AtomicU64::new(0),
            serving: Mutex::new(0),
            turn: Condvar::new(),
        }
    }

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

/// What stops a clone that is running, when set. Each clone has its own.
#[derive(Clone, Default)]
struct Stop(Arc<AtomicBool>);

impl PartialEq for Stop {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// What a `git` run beside others read, once it is done.
fn read<T>(reading: std::thread::ScopedJoinHandle<'_, git::Result<T>>) -> git::Result<T> {
    reading
        .join()
        .unwrap_or_else(|_| Err(git::Error::new("Git's job stopped.")))
}

/// Which of a file's two changes shows: the one it has, or `chosen` where
/// some of it is staged and some is not.
fn side_of(staged: Staged, chosen: Side) -> Side {
    match staged {
        Staged::None => Side::Unstaged,
        Staged::All => Side::Staged,
        Staged::Partial => chosen,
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

/// The name a remembered repository's `path` shows as: its folder's.
fn name_of_path(path: &str) -> String {
    git::name_of(&path.replace('\\', "/")).to_owned()
}

/// The app's state. `Copy`: a handle of signals, as each of them is.
#[derive(Clone, Copy)]
pub(crate) struct Store {
    /// The shell's owner: what a method starts lives as long as the app,
    /// not as long as the cell whose press called it.
    owner: Owner,
    /// The line its local jobs wait in.
    lane: Signal<Arc<Lane>>,
    pub theme: ActiveTheme,
    /// The editor, terminal and file manager a repository's folder opens
    /// in.
    pub apps: Apps,
    /// The app's own updates.
    pub updates: Updates,
    /// The Settings panel shows.
    pub settings_open: Signal<bool>,

    /// The repository shown.
    pub repo: Signal<Option<Repo>>,
    /// The saved repository is being opened: nothing to show yet.
    pub restoring: Signal<bool>,
    /// The repositories opened before, the latest first.
    pub recent: Signal<Vec<String>>,
    /// What the entry form says about the last try to open one.
    pub opening: Signal<Option<Said>>,
    /// What the entry form is for now: opening, or cloning.
    pub entry: Signal<Entry>,
    /// The folder the last try to open found to be no repository: one can
    /// be made in it.
    pub creatable: Signal<Option<PathBuf>>,
    /// A remembered repository whose folder is gone (moved, or deleted
    /// outside the app), as it is remembered: the entry form asks where it
    /// is now, or removes it from the app.
    pub missing: Signal<Option<String>>,
    /// The remembered repository the user asked to move to the Trash, until
    /// they confirm.
    pub trashing: Signal<Option<String>>,
    /// The clone that is running: how far Git says it is.
    pub cloning: Signal<Option<Progress>>,
    /// Set to stop the clone that is running.
    clone_stop: Signal<Stop>,

    pub status: Signal<Rc<Status>>,
    pub branches: Signal<Rc<Vec<Branch>>>,
    pub remotes: Signal<Vec<String>>,
    pub tab: Signal<Tab>,

    /// The changed file whose diff shows, by its path.
    pub selected: Signal<Option<String>>,
    /// Which of its two changes shows, where it has both: the one the user
    /// chose ([`Self::shown_side`] is the one that does show).
    side: Signal<Side>,
    pub diff: Signal<DiffState>,
    /// The changed lines of the diff picked to stage or unstage, by where
    /// they are among its lines, and the one the last pick began at.
    pub picked: Signal<BTreeSet<usize>>,
    anchor: Signal<Option<usize>>,
    /// The commit message being written.
    pub summary: Signal<String>,
    pub description: Signal<String>,
    /// The changed file the user asked to discard, until they confirm.
    pub discarding: Signal<Option<String>>,
    /// The commit checked out: the one amending and undoing are about.
    pub last: Signal<Option<Rc<LastCommit>>>,
    /// The next commit takes the last one's place.
    pub amend: Signal<bool>,
    /// The next commit may change nothing (`--allow-empty`).
    pub allow_empty: Signal<bool>,
    /// Who the next commit is by, by Git's config.
    pub identity: Signal<Identity>,
    /// What was being written when amending began, to put back after.
    draft: Signal<Option<(String, String)>>,

    pub commits: Signal<Rc<Vec<Commit>>>,
    /// What the repository's branches and tags pointed at when the commits
    /// listed were read ([`Repo::refs`]): while they still do, the list is
    /// not read again. `None`: it is, whatever they say.
    history_refs: Signal<Option<u64>>,
    /// Every commit is loaded: there is no more to ask for.
    history_end: Signal<bool>,
    history_loading: Signal<bool>,
    /// What the history's search field holds, and the search it last
    /// applied: the one the list is of.
    pub history_query: Signal<String>,
    pub history_filter: Signal<Rc<LogFilter>>,
    /// Counts the lists of commits asked for, so that the answer to an
    /// earlier search is dropped.
    history_turn: Signal<u64>,
    /// Counts the edits of the search field, so that only the last one's
    /// pause searches.
    history_typed: Signal<u64>,
    /// Counts the lists a search put in place of the last: each is shown
    /// from its top.
    pub history_fresh: Signal<u64>,
    /// The list was emptied for another search, whose commits have not
    /// come yet.
    pub searching: Signal<bool>,
    /// The lanes of the commits listed: none for a search that leaves
    /// commits out.
    pub graph: Signal<Rc<Graph>>,
    /// The commit opened, by its id.
    pub commit: Signal<Option<String>>,
    pub detail: Signal<Option<Rc<CommitDetail>>>,
    /// The file of the opened commit whose diff shows.
    pub commit_file: Signal<Option<String>>,
    pub commit_diff: Signal<DiffState>,
    /// The content shows who last changed each line of the file, instead
    /// of its diff; and that blame.
    pub blaming: Signal<bool>,
    pub blame: Signal<BlameState>,
    /// What the blame is of, or is being read of; and whether a `git
    /// blame` runs: there is one at a time.
    blame_of: Signal<Option<BlameOf>>,
    blame_running: Signal<bool>,
    /// The opened commit was asked for by its id, not from the list: it
    /// stays open while the list does not have it.
    pinned: Signal<bool>,

    /// The merge, rebase, cherry-pick or revert that stopped half way,
    /// while there is one.
    pub operation: Signal<Option<Rc<Operation>>>,
    /// The local branch Git kept when asked to delete it, and what it said:
    /// the question the Branches panel asks before it forces it.
    pub deleting: Signal<Option<(String, String)>>,
    /// The commit being tagged, by its id, while its tag is being named.
    pub tagging: Signal<Option<String>>,

    /// The changes put aside, the newest first.
    pub stashes: Signal<Rc<Vec<Stash>>>,
    /// The stash opened, by its commit's id, what it holds, the file of it
    /// whose diff shows, and that diff.
    pub stash: Signal<Option<String>>,
    pub stash_detail: Signal<Option<Rc<CommitDetail>>>,
    pub stash_file: Signal<Option<String>>,
    pub stash_diff: Signal<DiffState>,
    /// The stash the user asked to drop, until they confirm.
    pub dropping: Signal<Option<String>>,

    pub busy: Signal<Option<Busy>>,
    /// Something was just done, and the repository is being read again:
    /// what is known of it is from before. The controls wait for this too,
    /// so none acts on a commit or a count that is no longer so.
    settling: Signal<bool>,
    /// What the last thing done has to say.
    pub said: Signal<Option<Said>>,

    /// Count the diffs and the details asked for, so that an answer that
    /// comes after a later question was asked is dropped.
    diff_turn: Signal<u64>,
    detail_turn: Signal<u64>,
    commit_diff_turn: Signal<u64>,
    blame_turn: Signal<u64>,
    stash_turn: Signal<u64>,
    stash_diff_turn: Signal<u64>,
}

impl Store {
    /// Made once, by the shell: draws the app in its saved theme and opens
    /// the repository that was open last.
    pub(crate) fn new() -> Self {
        let settings = storage::load_settings();
        let store = Self {
            owner: Owner::current(),
            lane: signal(Arc::new(Lane::new())),
            theme: ActiveTheme::restore(),
            apps: Apps::new(),
            updates: Updates::new(),
            settings_open: signal(false),
            repo: signal(None),
            restoring: signal(settings.open.is_some()),
            recent: signal(settings.recent.clone()),
            opening: signal(None),
            entry: signal(Entry::Open),
            creatable: signal(None),
            missing: signal(None),
            trashing: signal(None),
            cloning: signal(None),
            clone_stop: signal(Stop::default()),
            status: signal(Rc::default()),
            branches: signal(Rc::default()),
            remotes: signal(Vec::new()),
            tab: signal(Tab::Changes),
            selected: signal(None),
            side: signal(Side::Unstaged),
            diff: signal(DiffState::Nothing),
            picked: signal(BTreeSet::new()),
            anchor: signal(None),
            summary: signal(String::new()),
            description: signal(String::new()),
            discarding: signal(None),
            last: signal(None),
            amend: signal(false),
            allow_empty: signal(false),
            identity: signal(Identity::default()),
            draft: signal(None),
            commits: signal(Rc::default()),
            history_refs: signal(None),
            history_end: signal(false),
            history_loading: signal(false),
            history_query: signal(String::new()),
            history_filter: signal(Rc::default()),
            history_turn: signal(0),
            history_typed: signal(0),
            history_fresh: signal(0),
            searching: signal(false),
            graph: signal(Rc::default()),
            commit: signal(None),
            detail: signal(None),
            commit_file: signal(None),
            commit_diff: signal(DiffState::Nothing),
            blaming: signal(false),
            blame: signal(BlameState::Nothing),
            blame_of: signal(None),
            blame_running: signal(false),
            pinned: signal(false),
            operation: signal(None),
            deleting: signal(None),
            tagging: signal(None),
            stashes: signal(Rc::default()),
            stash: signal(None),
            stash_detail: signal(None),
            stash_file: signal(None),
            stash_diff: signal(DiffState::Nothing),
            dropping: signal(None),
            busy: signal(None),
            settling: signal(false),
            said: signal(None),
            diff_turn: signal(0),
            detail_turn: signal(0),
            commit_diff_turn: signal(0),
            blame_turn: signal(0),
            stash_turn: signal(0),
            stash_diff_turn: signal(0),
        };
        if let Some(path) = asked_for().or(settings.open.map(PathBuf::from)) {
            store.restoring.set(true);
            store.open(path);
        }
        // A restart would cut a `git` off half way.
        store
            .updates
            .start(move || store.waiting() || store.cloning.with(Option::is_some));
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
        let lane = self.lane.get_untracked();
        let (asked, ticket) = (repo.clone(), lane.ticket());
        // Started here, not in the task: the ticket is always served.
        let running = blocking(move || lane.run(ticket, || job(&asked)));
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

    /// [`Self::work`] out of the line, for what talks to a remote or only
    /// reads for long: the changes can still be read and staged while it
    /// runs.
    fn aside<T: Send + 'static>(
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
        let passed = passed.into();
        self.act_on(busy, remote, job, move |()| {
            then();
            Some(Said::new(Voice::Passed, passed))
        });
    }

    /// [`Self::act`] for a job with more than one way to end well: `then`
    /// is handed what it gave, and says how it went.
    fn act_on<T: Send + 'static>(
        self,
        busy: Busy,
        remote: bool,
        job: impl FnOnce(&Repo) -> git::Result<T> + Send + 'static,
        then: impl FnOnce(T) -> Option<Said> + 'static,
    ) {
        if untracked(|| self.waiting()) {
            return;
        }
        self.busy.set(Some(busy));
        self.said.set(None);
        let done = move |result: git::Result<T>| {
            batch(|| {
                self.busy.set(None);
                self.settling.set(true);
            });
            match result.map(then) {
                Ok(Some(said)) => self.say(said.voice, said.text),
                Ok(None) => {}
                Err(error) => self.say(Voice::Failed, error.to_string()),
            }
            // Which reads the history again too, where it shows or what
            // is checked out moved.
            self.refresh_then(move || self.settling.set(false));
        };
        if remote {
            self.aside(job, done);
        } else {
            self.work(job, done);
        }
    }

    /// Whether the controls that change the repository wait (tracked):
    /// something is running, or was just done and the repository is still
    /// being read again.
    pub(crate) fn waiting(self) -> bool {
        self.busy.get().is_some() || self.settling.get()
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
        self.open_as(path, None);
    }

    /// [`Self::open`], in place of the remembered repository `replaces`
    /// once it opens: where a missing one is now.
    fn open_as(self, path: PathBuf, replaces: Option<String>) {
        self.creatable.set(None);
        self.opening
            .set(Some(Said::new(Voice::Plain, "Opening the repository…")));
        let asked = path.clone();
        let running = blocking(move || Repo::open(&path));
        self.owner.run(|| {
            spawn(async move {
                let result = running
                    .await
                    .unwrap_or_else(|error| Err(git::Error::new(error.to_string())));
                self.restoring.set(false);
                match result {
                    Ok(repo) => self.opened(repo, replaces),
                    Err(error) => {
                        let remembered = asked.display().to_string();
                        if !asked.exists()
                            && self
                                .recent
                                .with_untracked(|recent| recent.contains(&remembered))
                        {
                            self.lost(remembered);
                            return;
                        }
                        let why = error.to_string();
                        // A folder that is no repository can become one.
                        let plain = asked.is_dir() && why.ends_with("is not a Git repository.");
                        self.not_opened(why);
                        self.creatable.set(plain.then_some(asked));
                    }
                }
            });
        });
    }

    /// Makes the folder the last try to open found to be no repository
    /// into one, and opens it.
    pub(crate) fn create_repository(self) {
        let Some(path) = self.creatable.get_untracked() else {
            return;
        };
        self.creatable.set(None);
        self.opening
            .set(Some(Said::new(Voice::Plain, "Making the repository…")));
        let running = blocking(move || Repo::init(&path));
        self.owner.run(|| {
            spawn(async move {
                let result = running
                    .await
                    .unwrap_or_else(|error| Err(git::Error::new(error.to_string())));
                match result {
                    Ok(repo) => self.opened(repo, None),
                    Err(error) => self.not_opened(error.to_string()),
                }
            });
        });
    }

    /// Clones the repository at `url` into a folder of its name in
    /// `parent`, saying how far it is while it runs, and opens it.
    pub(crate) fn clone_repository(self, url: &str, parent: &str) {
        if self.cloning.with_untracked(|cloning| cloning.is_some()) {
            return;
        }
        let (url, parent) = (url.trim().to_owned(), PathBuf::from(parent.trim()));
        // What is asked for wrongly is said before anything runs.
        if let Err(error) = git::clone_target(&url, &parent) {
            self.opening
                .set(Some(Said::new(Voice::Failed, error.to_string())));
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        batch(|| {
            self.creatable.set(None);
            self.opening.set(None);
            self.clone_stop.set(Stop(stop.clone()));
            self.cloning.set(Some(Progress {
                text: format!("Cloning {url}…"),
                fraction: None,
            }));
        });
        // Git reports on the thread that runs it; the latest report waits
        // here for the UI's thread to take it.
        let latest = Arc::new(Mutex::new(None::<Progress>));
        let heard = latest.clone();
        let running = blocking(move || {
            Repo::clone_from(&url, &parent, &stop, |progress| {
                *heard.lock().unwrap_or_else(|held| held.into_inner()) = Some(progress);
            })
        });
        self.owner.run(|| {
            let watching = spawn(async move {
                loop {
                    timer(PROGRESS_EVERY).await;
                    let said = latest
                        .lock()
                        .unwrap_or_else(|held| held.into_inner())
                        .take();
                    if let Some(said) = said {
                        self.cloning.set(Some(said));
                    }
                }
            });
            spawn(async move {
                let result = running
                    .await
                    .unwrap_or_else(|error| Err(git::Error::new(error.to_string())));
                watching.cancel();
                self.cloning.set(None);
                match result {
                    Ok(repo) => {
                        self.entry.set(Entry::Open);
                        self.opened(repo, None);
                    }
                    Err(error) => self
                        .opening
                        .set(Some(Said::new(Voice::Failed, error.to_string()))),
                }
            });
        });
    }

    /// Stops the clone that is running.
    pub(crate) fn stop_clone(self) {
        self.clone_stop
            .get_untracked()
            .0
            .store(true, Ordering::Relaxed);
    }

    /// Closes the open repository and shows the entry form, set to clone.
    pub(crate) fn show_clone(self) {
        self.close();
        self.entry.set(Entry::Clone);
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

    fn opened(self, repo: Repo, replaces: Option<String>) {
        let path = repo.root().display().to_string();
        storage::update_settings(|settings| {
            if let Some(old) = &replaces {
                settings.recent.retain(|known| known != old);
            }
            settings.remember(&path);
            settings.open = Some(path.clone());
        });
        batch(|| {
            self.recent.set(storage::load_settings().recent);
            self.opening.set(None);
            self.missing.set(None);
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
        self.side.set(Side::Unstaged);
        self.diff.set(DiffState::Nothing);
        self.picked.set(BTreeSet::new());
        self.anchor.set(None);
        self.summary.set(String::new());
        self.description.set(String::new());
        self.discarding.set(None);
        self.last.set(None);
        self.amend.set(false);
        self.allow_empty.set(false);
        self.identity.set(Identity::default());
        self.draft.set(None);
        self.commits.set(Rc::default());
        self.history_refs.set(None);
        self.history_end.set(false);
        self.history_loading.set(false);
        self.searching.set(false);
        self.history_query.set(String::new());
        self.history_filter.set(Rc::default());
        self.graph.set(Rc::default());
        self.commit.set(None);
        self.detail.set(None);
        self.commit_file.set(None);
        self.commit_diff.set(DiffState::Nothing);
        self.blaming.set(false);
        self.blame.set(BlameState::Nothing);
        self.blame_of.set(None);
        self.blame_running.set(false);
        self.pinned.set(false);
        self.operation.set(None);
        self.deleting.set(None);
        self.tagging.set(None);
        self.stashes.set(Rc::default());
        self.stash.set(None);
        self.stash_detail.set(None);
        self.stash_file.set(None);
        self.stash_diff.set(DiffState::Nothing);
        self.dropping.set(None);
        self.busy.set(None);
        self.settling.set(false);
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

    /// The remembered repository `path` is gone from where it was: it
    /// closes, and the entry form asks where it is now.
    fn lost(self, path: String) {
        let name = name_of_path(&path);
        storage::update_settings(|settings| settings.open = None);
        batch(|| {
            self.forget();
            self.repo.set(None);
            self.creatable.set(None);
            self.entry.set(Entry::Open);
            self.opening.set(Some(Said::new(
                Voice::Failed,
                format!("{name} is no longer at {path}. Locate it, or remove it from 618git."),
            )));
            self.missing.set(Some(path));
        });
    }

    /// Asks where the missing repository is now, in the system's dialog,
    /// and opens it there in its place.
    pub(crate) fn locate_missing(self) {
        let Some(old) = self.missing.get_untracked() else {
            return;
        };
        let dialog = OpenDialog::folders()
            .title(format!("Locate {}", name_of_path(&old)))
            .button_label("Open");
        self.owner.run(|| {
            spawn(async move {
                match pick_paths(dialog).await {
                    Ok(picked) => {
                        if let Some(path) = picked.into_iter().flatten().next() {
                            self.open_as(path, Some(old));
                        }
                    }
                    Err(error) => {
                        self.not_opened(format!("The folder dialog did not open: {error}."));
                    }
                }
            });
        });
    }

    /// Removes the remembered repository `path` from the app, closing it
    /// where it is the open one; its folder stays where it is.
    pub(crate) fn remove_repository(self, path: &str) {
        let is_open = self.repo.with_untracked(|repo| {
            repo.as_ref()
                .is_some_and(|repo| repo.root().display().to_string() == path)
        });
        if is_open {
            self.close();
        }
        if self
            .missing
            .with_untracked(|missing| missing.as_deref() == Some(path))
        {
            batch(|| {
                self.missing.set(None);
                self.opening.set(None);
            });
        }
        self.forget_recent(path);
    }

    /// Asks before moving the remembered repository `path`'s folder to the
    /// Trash ([`Self::answer_trash`]).
    pub(crate) fn ask_trash(self, path: &str) {
        self.trashing.set(Some(path.to_owned()));
    }

    /// The answer to [`Self::ask_trash`]: confirmed, the repository is
    /// removed from the app and its folder goes to the Trash.
    pub(crate) fn answer_trash(self, confirmed: bool) {
        let Some(path) = self.trashing.get_untracked() else {
            return;
        };
        self.trashing.set(None);
        if !confirmed {
            return;
        }
        let name = name_of_path(&path);
        self.remove_repository(&path);
        // A folder already gone has nothing to move: it is removed only.
        if !std::path::Path::new(&path).exists() {
            self.tell(Voice::Passed, format!("Removed {name} from 618git."));
            return;
        }
        let trashed = move_to_trash(PathBuf::from(&path));
        self.owner.run(|| {
            spawn(async move {
                match trashed.await {
                    Ok(_) => self.tell(Voice::Passed, format!("Moved {name} to the Trash.")),
                    Err(error) => self.tell(
                        Voice::Failed,
                        format!(
                            "{name} was removed from 618git, but its folder could not be moved to the Trash: {error}"
                        ),
                    ),
                }
            });
        });
    }

    /// Says `text` where the user is looking: the sidebar's strip while a
    /// repository is open, else the entry form.
    fn tell(self, voice: Voice, text: String) {
        if self.repo.with_untracked(|repo| repo.is_some()) {
            self.say(voice, text);
        } else {
            self.opening.set(Some(Said::new(voice, text)));
        }
    }

    // ----- the working tree --------------------------------------------

    /// Reads the repository again: what is checked out, what changed, the
    /// branches and the remotes. Asked for after everything the app does.
    pub(crate) fn refresh(self) {
        self.history_refs.set(None);
        self.look_again();
    }

    /// [`Self::refresh`] as the window gets the focus back, which it does
    /// all day: the history is only read again when it has moved.
    pub(crate) fn look_again(self) {
        self.refresh_then(|| {});
    }

    /// [`Self::refresh`], then `after`, once what was read is in place (or
    /// could not be read).
    fn refresh_then(self, after: impl FnOnce() + 'static) {
        self.work(
            |repo| {
                // Each is a `git` of its own that only reads, and none
                // waits for another's answer: side by side, reading the
                // repository again takes as long as the slowest of them,
                // not as all of them one after another.
                std::thread::scope(|scope| {
                    let branches = scope.spawn(|| repo.branches());
                    let remotes = scope.spawn(|| repo.remotes());
                    let last = scope.spawn(|| repo.last_commit());
                    let operation = scope.spawn(|| repo.operation());
                    let stashes = scope.spawn(|| repo.stashes());
                    let identity = scope.spawn(|| repo.identity());
                    let status = repo.status();
                    Ok((
                        status?,
                        read(branches)?,
                        read(remotes)?,
                        read(last)?,
                        read(operation)?,
                        read(stashes)?,
                        read(identity)?,
                    ))
                })
            },
            move |result| match result {
                Ok((status, branches, remotes, last, operation, stashes, identity)) => {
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
                        // Read again, the same commit is the same value:
                        // what shows it is not drawn again.
                        let same = self
                            .last
                            .with_untracked(|was| was.as_deref() == last.as_ref());
                        if !same {
                            self.last.set(last.map(Rc::new));
                        }
                        // The commit being amended is gone, or is not to
                        // be rewritten any more (it was pushed meanwhile).
                        self.operation_read(operation);
                        if self.amend.get_untracked()
                            && (!same || untracked(|| self.rewrite_refused()).is_some())
                        {
                            self.set_amend(false);
                        }
                        self.stashes_read(stashes);
                        if self.identity.with_untracked(|was| *was != identity) {
                            self.identity.set(identity);
                        }
                    });
                    self.load_diff();
                    if head_moved {
                        // Another branch: a commit opened by its id was
                        // of the one before.
                        self.pinned.set(false);
                        self.history_refs.set(None);
                    }
                    if head_moved || self.tab.get_untracked() == Tab::History {
                        self.load_history();
                    }
                    after();
                }
                Err(error) => {
                    // The folder went away under the app: ask where it is.
                    let gone = self.repo.with_untracked(|repo| {
                        repo.as_ref()
                            .map(|repo| repo.root().to_owned())
                            .filter(|root| !root.exists())
                    });
                    match gone {
                        Some(root) => self.lost(root.display().to_string()),
                        None => self.say(Voice::Failed, error.to_string()),
                    }
                    after();
                }
            },
        );
    }

    /// Shows `tab` in the sidebar.
    pub(crate) fn show(self, tab: Tab) {
        self.tab.set(tab);
        if tab == Tab::History {
            self.load_history();
        }
        self.load_blame();
    }

    /// Shows who last changed each line of the file shown, or its diff.
    pub(crate) fn set_blaming(self, on: bool) {
        self.blaming.set(on);
        self.load_blame();
    }

    /// What there is to blame of the file the tab shown shows: the changed
    /// file selected, as the working tree has it, or the opened commit's
    /// file, as that commit has it.
    fn blamed(self) -> Blamed {
        match self.tab.get_untracked() {
            Tab::Changes => {
                let status = self.status.get_untracked();
                let selected = self.selected.get_untracked();
                let Some(file) = selected.as_deref().and_then(|path| status.file(path)) else {
                    return Blamed::Nothing;
                };
                match (file.kind, &file.orig_path) {
                    // Git blames no file that is not in the index, and
                    // one that came into it has no commit either.
                    (ChangeKind::Added | ChangeKind::Untracked, _) => Blamed::New,
                    // Gone from the working tree: as the last commit had
                    // it.
                    (ChangeKind::Deleted, _) => Blamed::Of(BlameOf::at("HEAD", &file.path)),
                    // The history is of where the file was.
                    (ChangeKind::Renamed, Some(was)) => Blamed::Of(BlameOf {
                        rev: None,
                        path: was.clone(),
                        renamed_to: Some(file.path.clone()),
                    }),
                    _ => Blamed::Of(BlameOf::working_tree(&file.path)),
                }
            }
            Tab::History => {
                let detail = self.detail.get_untracked();
                let path = self.commit_file.get_untracked();
                let file = detail
                    .as_ref()
                    .zip(path.as_deref())
                    .and_then(|(detail, path)| {
                        let file = detail.files.iter().find(|file| file.path == path)?;
                        Some((&detail.commit.id, file))
                    });
                match file {
                    // A file the commit deleted is as its parent had it.
                    Some((id, file)) if file.kind == ChangeKind::Deleted => {
                        Blamed::Of(BlameOf::at(&format!("{id}^"), &file.path))
                    }
                    Some((id, file)) => Blamed::Of(BlameOf::at(id, &file.path)),
                    None => Blamed::Nothing,
                }
            }
            Tab::Stashes => Blamed::Nothing,
        }
    }

    /// Reads the blame of the file shown, while blaming. Asked whenever
    /// that file may be another one or may have changed. What a commit has
    /// does not change: the blame of it that is there, or on its way,
    /// stands.
    fn load_blame(self) {
        if !self.blaming.get_untracked() {
            return;
        }
        let of = match self.blamed() {
            Blamed::Of(of) => of,
            Blamed::Nothing => return self.blame_is(BlameState::Nothing),
            Blamed::New => return self.blame_is(BlameState::New),
        };
        let same = self
            .blame_of
            .with_untracked(|was| was.as_ref() == Some(&of));
        if same && self.tab.get_untracked() == Tab::History {
            return;
        }
        self.blame_turn.set(self.blame_turn.get_untracked() + 1);
        // Another file's blame does not stay under this one's name; the
        // same file's does, until it has been read again.
        if !same {
            self.blame_of.set(Some(of));
            self.blame.set(BlameState::Loading);
        }
        self.read_blame();
    }

    /// Shows `state` where there is no blame to read.
    fn blame_is(self, state: BlameState) {
        self.blame_turn.set(self.blame_turn.get_untracked() + 1);
        self.blame_of.set(None);
        self.blame.set(state);
    }

    /// Reads the blame asked for last, one `git blame` at a time: it may
    /// take seconds, and the files passed by on the way to another would
    /// each leave one running. The one that ends reads again where another
    /// was asked for meanwhile.
    fn read_blame(self) {
        if self.blame_running.get_untracked() {
            return;
        }
        let Some(of) = self.blame_of.get_untracked() else {
            return;
        };
        let turn = self.blame_turn.get_untracked();
        let asked = of.clone();
        self.blame_running.set(true);
        // It only reads: out of the line.
        self.aside(
            move |repo| repo.blame(&of),
            move |result| {
                self.blame_running.set(false);
                // Still the file shown: its blame shows, though it is to
                // be read again (the working tree's is, whenever the
                // repository is).
                if self
                    .blame_of
                    .with_untracked(|now| now.as_ref() == Some(&asked))
                {
                    let state = match result {
                        Ok(blame) => BlameState::Ready(Rc::new(blame)),
                        Err(error) => BlameState::Failed(error.to_string()),
                    };
                    if self.blame.with_untracked(|shown| *shown != state) {
                        self.blame.set(state);
                    }
                }
                if self.blame_turn.get_untracked() != turn {
                    self.read_blame();
                }
            },
        );
    }

    /// Takes in the operation in progress, as just read. When a merge
    /// begins, the commit form gets Git's message for the commit that
    /// concludes it, unless something is being written there; when it is
    /// over, a message that is still Git's goes again.
    fn operation_read(self, read: Option<Operation>) {
        let was = self.operation.get_untracked();
        if was.as_deref() == read.as_ref() {
            return;
        }
        let message = |op: &Operation| match op {
            Operation::Merge {
                summary,
                description,
                ..
            } => Some((summary.clone(), description.clone())),
            _ => None,
        };
        let written = (
            self.summary.get_untracked(),
            self.description.get_untracked(),
        );
        match (
            was.as_deref().and_then(message),
            read.as_ref().and_then(message),
        ) {
            (None, Some((summary, description)))
                if written.0.trim().is_empty() && written.1.trim().is_empty() =>
            {
                self.summary.set(summary);
                self.description.set(description);
            }
            (Some(was), None) if written == was => {
                self.summary.set(String::new());
                self.description.set(String::new());
            }
            _ => {}
        }
        self.operation.set(read.map(Rc::new));
    }

    /// Which operation is in progress (tracked).
    pub(crate) fn operation_kind(self) -> Option<OperationKind> {
        self.operation.with(|op| op.as_ref().map(|op| op.kind()))
    }

    /// Takes in the stashes, as just read: the opened one stays open while
    /// it is there, else the newest opens.
    fn stashes_read(self, stashes: Vec<Stash>) {
        if self.stashes.with_untracked(|known| **known == stashes) {
            return;
        }
        let open = self
            .stash
            .get_untracked()
            .filter(|id| stashes.iter().any(|stash| &stash.id == id));
        let first = stashes.first().map(|stash| stash.id.clone());
        let asked = self
            .dropping
            .get_untracked()
            .filter(|id| stashes.iter().any(|stash| &stash.id == id));
        self.dropping.set(asked);
        self.stashes.set(Rc::new(stashes));
        match open.or(first) {
            Some(id) => self.open_stash(&id),
            None => {
                self.stash.set(None);
                self.stash_detail.set(None);
                self.stash_file.set(None);
                self.stash_diff.set(DiffState::Nothing);
            }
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
        self.unpick();
        self.load_diff();
    }

    /// Which of the selected file's two changes shows (tracked): the one
    /// it has, or the chosen one where it has both.
    pub(crate) fn shown_side(self) -> Side {
        let chosen = self.side.get();
        let staged = self.selected.with(|path| {
            let path = path.as_deref()?;
            self.status
                .with(|status| status.file(path).map(|file| file.staged))
        });
        staged.map_or(chosen, |staged| side_of(staged, chosen))
    }

    /// Whether the selected file has both changes to choose between
    /// (tracked): some of it staged, some not.
    pub(crate) fn has_both_sides(self) -> bool {
        self.selected.with(|path| {
            let Some(path) = path.as_deref() else {
                return false;
            };
            self.status.with(|status| {
                status
                    .file(path)
                    .is_some_and(|file| file.staged == Staged::Partial)
            })
        })
    }

    /// Shows `side` of the selected file's change.
    pub(crate) fn show_side(self, side: Side) {
        if self.side.get_untracked() == side {
            return;
        }
        self.side.set(side);
        self.unpick();
        self.load_diff();
    }

    fn load_diff(self) {
        self.load_blame();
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
        let side = side_of(file.staged, self.side.get_untracked());
        self.work(
            move |repo| repo.diff_change(&file, side, has_commits),
            move |result| {
                if self.diff_turn.get_untracked() != turn {
                    return;
                }
                let state = match result {
                    Ok(diff) => DiffState::Ready(Rc::new(diff)),
                    Err(error) => DiffState::Failed(error.to_string()),
                };
                // The same diff read again changes nothing on screen, and
                // keeps what is picked in it; another one's lines are
                // other lines.
                if self.diff.with_untracked(|shown| *shown != state) {
                    batch(|| {
                        self.unpick();
                        self.diff.set(state);
                    });
                }
            },
        );
    }

    // ----- hunks and lines ---------------------------------------------

    /// The diff that shows, where its hunks and lines can be staged or
    /// unstaged apart.
    fn split_diff(self) -> Option<Rc<Diff>> {
        match self.diff.get_untracked() {
            DiffState::Ready(diff) if diff.side.is_some() => Some(diff),
            _ => None,
        }
    }

    /// Picks the changed line at `index` of the diff, or lets go of it
    /// when it is picked. `extend` (Shift held): picks every changed line
    /// from the one picked before to this one.
    pub(crate) fn pick_line(self, index: usize, extend: bool) {
        let Some(diff) = self.split_diff() else {
            return;
        };
        if !diff.is_change(index) {
            return;
        }
        match self.anchor.get_untracked().filter(|_| extend) {
            Some(anchor) => {
                let lines = anchor.min(index)..anchor.max(index) + 1;
                self.picked
                    .update(|picked| picked.extend(diff.changes_in(lines)));
            }
            None => {
                self.picked.update(|picked| {
                    if !picked.remove(&index) {
                        picked.insert(index);
                    }
                });
                self.anchor.set(Some(index));
            }
        }
    }

    /// Lets go of every picked line.
    pub(crate) fn unpick(self) {
        if self.picked.with_untracked(|picked| !picked.is_empty()) {
            self.picked.set(BTreeSet::new());
        }
        self.anchor.set(None);
    }

    /// Stages the picked lines, or unstages them where the staged change
    /// shows.
    pub(crate) fn apply_picked(self) {
        self.apply_lines(self.picked.get_untracked());
    }

    /// Stages (or unstages) the hunk the line at `index` is in.
    pub(crate) fn apply_hunk(self, index: usize) {
        let Some(diff) = self.split_diff() else {
            return;
        };
        if let Some(hunk) = diff.hunk_at(index) {
            self.apply_lines(diff.changes_in(hunk.header..hunk.end));
        }
    }

    /// Stages (or unstages) the one changed line at `index`.
    pub(crate) fn apply_line(self, index: usize) {
        self.apply_lines(BTreeSet::from([index]));
    }

    /// Applies the diff's `lines` to the index: the patch is built from
    /// the diff that shows, for the side it is of.
    fn apply_lines(self, lines: BTreeSet<usize>) {
        let Some(diff) = self.split_diff() else {
            return;
        };
        let Some(side) = diff.side else { return };
        match diff.patch(&lines) {
            Ok(patch) => {
                self.unpick();
                self.change(move |repo| repo.apply(&patch, side));
            }
            Err(error) => self.say(Voice::Failed, error.to_string()),
        }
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
        // The question stays while what would answer it has to wait.
        if confirmed && untracked(|| self.waiting()) {
            return;
        }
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
    /// summary, and nothing else running. An amended commit may change the
    /// message alone, and one that allows it may change nothing.
    pub(crate) fn can_commit(self) -> bool {
        let ready = match self.operation_kind() {
            // The commit that concludes a merge may change nothing itself;
            // it waits for every conflict to be settled.
            Some(OperationKind::Merge) => self.conflicts() == 0,
            // The others make their commits themselves.
            Some(_) => false,
            None => {
                self.amend.get()
                    || self.allow_empty.get()
                    || self.status.with(|status| status.staged_count() > 0)
            }
        };
        !self.waiting() && ready && self.summary.with(|summary| !summary.trim().is_empty())
    }

    /// How many files a merge left in conflict (tracked).
    pub(crate) fn conflicts(self) -> usize {
        self.status.with(|status| {
            let conflicted = |file: &&FileStatus| file.kind == ChangeKind::Conflicted;
            status.files.iter().filter(conflicted).count()
        })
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
        // The commit amended is the one the form's message was taken from.
        let amend = self.amend.get_untracked();
        let allow_empty = self.allow_empty.get_untracked();
        let amended = self
            .last
            .with_untracked(|last| last.as_ref().map(|last| last.id.clone()))
            .filter(|_| amend);
        let passed = if amend {
            format!("Amended the last commit: “{}”.", summary.trim())
        } else {
            format!("Committed “{}”.", summary.trim())
        };
        self.act(
            Busy::Committing,
            false,
            passed,
            move |repo| repo.commit_with(&summary, &description, amended.as_deref(), allow_empty),
            move || {
                // What was being written before amending began comes back;
                // the options were for the one commit.
                let (summary, description) = self.draft.get_untracked().unwrap_or_default();
                batch(|| {
                    self.amend.set(false);
                    self.allow_empty.set(false);
                    self.draft.set(None);
                    self.summary.set(summary);
                    self.description.set(description);
                });
            },
        );
    }

    /// Why the last commit is not to be amended or undone, in a few words
    /// (tracked); `None` while it may be. Both rewrite it, and the app has
    /// no forced push: a commit a remote has stays as it is, and so does a
    /// merge.
    pub(crate) fn rewrite_refused(self) -> Option<&'static str> {
        if let Some(kind) = self.operation_kind() {
            return Some(kind.in_progress());
        }
        self.last.with(|last| {
            last.as_ref()
                .map_or(Some("no commit yet"), |last| last.fixed())
        })
    }

    /// Turns amending on or off. On, the form holds the last commit's
    /// message, and the next commit takes its place; off, the form holds
    /// again what was being written before.
    pub(crate) fn set_amend(self, on: bool) {
        if on == self.amend.get_untracked() {
            return;
        }
        if on {
            let Some(last) = self.last.get_untracked() else {
                return;
            };
            if untracked(|| self.rewrite_refused()).is_some() {
                return;
            }
            batch(|| {
                self.draft.set(Some((
                    self.summary.get_untracked(),
                    self.description.get_untracked(),
                )));
                self.summary.set(last.summary.clone());
                self.description.set(last.description.clone());
                self.amend.set(true);
            });
        } else {
            let (summary, description) = self.draft.get_untracked().unwrap_or_default();
            batch(|| {
                self.draft.set(None);
                self.summary.set(summary);
                self.description.set(description);
                self.amend.set(false);
            });
        }
    }

    /// Takes the last commit back: what it changed is staged again, and its
    /// message is in the form to commit it anew.
    pub(crate) fn undo_commit(self) {
        let Some(last) = self.last.get_untracked() else {
            return;
        };
        if untracked(|| self.rewrite_refused()).is_some() {
            return;
        }
        let last = (*last).clone();
        let (summary, description) = (last.summary.clone(), last.description.clone());
        let passed = format!("Undid “{summary}”: its changes are staged again.");
        self.act(
            Busy::Undoing,
            false,
            passed,
            move |repo| repo.undo_commit(&last),
            move || {
                batch(|| {
                    self.amend.set(false);
                    self.draft.set(None);
                    self.summary.set(summary);
                    self.description.set(description);
                });
            },
        );
    }

    // ----- the history -------------------------------------------------

    /// Reads the newest commits the search keeps, as many as are listed: a
    /// tag or a branch that came onto a commit far down the list shows
    /// there too. The list is replaced only when they are not the ones it
    /// starts with, so that reading again keeps what was scrolled to and
    /// opened.
    pub(crate) fn load_history(self) {
        self.read_history(false);
    }

    /// [`Self::load_history`]; `quiet`, Git's refusal is not said: a
    /// search still being typed (`branch:ma` on the way to `main`) is
    /// only left with nothing listed.
    fn read_history(self, quiet: bool) {
        let turn = self.history_turn.get_untracked() + 1;
        self.history_turn.set(turn);
        let filter = self
            .history_filter
            .with_untracked(|filter| (**filter).clone());
        let narrows = filter.narrows();
        // The commits listed are still the last search's: the new one's
        // take their place whole, a page of them.
        let fresh = self.searching.get_untracked();
        let listed = self.commits.with_untracked(|commits| commits.len());
        let limit = if fresh {
            git::PAGE
        } else {
            listed.max(git::PAGE)
        };
        let known = self
            .history_refs
            .get_untracked()
            .filter(|_| !filter.dated());
        // Read before the commits: what moves in between is seen to have
        // moved the next time.
        let job = move |repo: &Repo| {
            let refs = repo.refs()?;
            if refs.is_some() && refs == known {
                return Ok(None);
            }
            Ok(Some((refs, repo.log(&filter, 0, limit)?)))
        };
        let then = move |result: git::Result<Option<(Option<u64>, Vec<Commit>)>>| {
            if self.history_turn.get_untracked() != turn {
                return;
            }
            let result = match result {
                // The list stands as it is.
                Ok(None) => return,
                Ok(Some((refs, page))) => {
                    self.history_refs.set(refs);
                    Ok(page)
                }
                Err(error) => Err(error),
            };
            let result = if quiet {
                result.or_else(|_| Ok(Vec::new()))
            } else {
                result
            };
            // In one go: the last list stays until this one is drawn.
            batch(|| {
                self.searching.set(false);
                self.history_read(result, limit, fresh);
            });
        };
        // A search through the whole history only reads, and for long: out
        // of the line, staging does not wait behind it.
        if narrows {
            self.aside(job, then);
        } else {
            self.work(job, then);
        }
    }

    /// Takes in the newest commits, as [`Self::load_history`] just read
    /// up to `limit` of them; `fresh`, for another search than the one
    /// listed.
    fn history_read(self, result: git::Result<Vec<Commit>>, limit: usize, fresh: bool) {
        match result {
            Ok(page) => {
                let same = !fresh
                    && self.commits.with_untracked(|known| {
                        known.len() >= page.len() && known[..page.len()] == page[..]
                    })
                    && !page.is_empty();
                if !same {
                    // A search that leaves commits out has no graph: the
                    // parents its lines would run to are missing.
                    let mut graph = Graph::default();
                    if !self
                        .history_filter
                        .with_untracked(|filter| filter.narrows())
                    {
                        graph.extend(&page);
                    }
                    batch(|| {
                        self.history_end.set(page.len() < limit);
                        self.graph.set(Rc::new(graph));
                        self.commits.set(Rc::new(page));
                        if fresh {
                            self.history_fresh.update(|fresh| *fresh += 1);
                        }
                    });
                }
                let commits = self.commits.get_untracked();
                let open = self.commit.get_untracked();
                let listed = open
                    .as_ref()
                    .is_some_and(|id| commits.iter().any(|commit| &commit.id == id));
                if listed {
                    // One opened by its id that the list has now is a
                    // commit of the list like the others.
                    self.pinned.set(false);
                } else if !self.pinned.get_untracked() {
                    // The opened commit stays open while it is listed;
                    // else the newest opens.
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
        }
    }

    /// Reads the next commits after the ones listed, when there are more.
    pub(crate) fn load_more_history(self) {
        // While a search runs, the list is the last one's, done with.
        if self.history_end.get_untracked()
            || self.history_loading.get_untracked()
            || self.searching.get_untracked()
        {
            return;
        }
        let known = self.commits.with_untracked(|commits| commits.len());
        if known == 0 {
            return;
        }
        let asked = self.history_filter.get_untracked();
        let filter = (*asked).clone();
        let narrows = filter.narrows();
        self.history_loading.set(true);
        let job = move |repo: &Repo| repo.log(&filter, known, git::PAGE);
        let then = move |result: git::Result<Vec<Commit>>| {
            self.history_loading.set(false);
            // Another search: the page is of what was listed before.
            if !self
                .history_filter
                .with_untracked(|now| Rc::ptr_eq(now, &asked))
            {
                return;
            }
            let Ok(page) = result else { return };
            self.history_end.set(page.len() < git::PAGE);
            // The list may have been read again meanwhile: the page only
            // goes after the commits it was asked to follow. Added to the
            // list itself: the commits it holds are not copied to make
            // room for a page more.
            if self.commits.with_untracked(|commits| commits.len()) == known {
                batch(|| {
                    if !narrows {
                        self.graph.update(|graph| Rc::make_mut(graph).extend(&page));
                    }
                    self.commits
                        .update(|commits| Rc::make_mut(commits).extend(page));
                });
            }
        };
        if narrows {
            self.aside(job, then);
        } else {
            self.work(job, then);
        }
    }

    /// Has the history list the commits `filter` keeps, read anew from
    /// the top by the [`Self::load_history`] that follows. The list keeps
    /// the last search's commits until they come: emptied, it would flash
    /// between the two.
    fn set_filter(self, filter: LogFilter) {
        batch(|| {
            self.history_filter.set(Rc::new(filter));
            self.history_refs.set(None);
            self.history_end.set(false);
            self.pinned.set(false);
            self.searching.set(true);
        });
    }

    /// Lists the commits the search field asks for, from the newest, now
    /// (Return): a search still waiting for a pause in the typing is not
    /// made, and Git's refusal is said. The same search again reads only
    /// when it listed nothing, as a quiet one that failed did.
    pub(crate) fn search_history(self) {
        self.history_typed.update(|typed| *typed += 1);
        let filter = LogFilter::parse(&self.history_query.get_untracked());
        if self.history_filter.with_untracked(|now| **now == filter) {
            if self.commits.with_untracked(|commits| commits.is_empty()) {
                self.load_history();
            }
            return;
        }
        self.set_filter(filter);
        self.load_history();
    }

    /// Searches what the field holds once the typing pauses, quietly: as
    /// it is typed, the list follows.
    pub(crate) fn search_history_soon(self) {
        let typed = self.history_typed.get_untracked() + 1;
        self.history_typed.set(typed);
        self.owner.run(|| {
            set_timeout(SEARCH_AFTER, move || {
                if self.history_typed.get_untracked() != typed {
                    return;
                }
                let filter = LogFilter::parse(&self.history_query.get_untracked());
                if self.history_filter.with_untracked(|now| **now != filter) {
                    self.set_filter(filter);
                    self.read_history(true);
                }
            });
        });
    }

    /// Lists the commits that changed the file at `path`, in History.
    pub(crate) fn show_file_history(self, path: &str) {
        batch(|| {
            self.history_query.set(LogFilter::term("path", path));
            // The filter is set as it is, not read from the field: a path
            // with a `"` in it is still the path.
            self.set_filter(LogFilter {
                paths: vec![path.to_owned()],
                ..LogFilter::default()
            });
            self.blaming.set(false);
        });
        self.show(Tab::History);
    }

    /// Opens the commit `id` in History, with its diff: the one a line of
    /// a blame was last changed in.
    pub(crate) fn show_commit(self, id: &str) {
        self.blaming.set(false);
        self.open_commit(id);
        self.show(Tab::History);
    }

    /// Empties the search field, and lists every commit again.
    pub(crate) fn clear_history_search(self) {
        self.history_query.set(String::new());
        self.search_history();
    }

    /// Opens the commit `id`: its message, its files, and the diff of the
    /// first of them, or of the file searched for where it has it. One the
    /// list does not have is read by its id, and stays open.
    pub(crate) fn open_commit(self, id: &str) {
        let listed = self
            .commits
            .with_untracked(|commits| commits.iter().find(|commit| commit.id == id).cloned());
        self.pinned.set(listed.is_none());
        let turn = self.detail_turn.get_untracked() + 1;
        self.detail_turn.set(turn);
        self.commit.set(Some(id.to_owned()));
        let filter = self.history_filter.get_untracked();
        let id = id.to_owned();
        self.work(
            move |repo| {
                let commit = match listed {
                    Some(commit) => commit,
                    None => repo.commit_named(&id)?,
                };
                repo.commit_detail(&commit)
            },
            move |result| {
                if self.detail_turn.get_untracked() != turn {
                    return;
                }
                match result {
                    Ok(detail) => {
                        let searched = filter
                            .paths
                            .first()
                            .and_then(|path| detail.files.iter().find(|file| &file.path == path));
                        let first = searched
                            .or(detail.files.first())
                            .map(|file| file.path.clone());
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
        self.load_blame();
        self.load_file_diff(
            self.detail,
            self.commit_file,
            self.commit_diff,
            self.commit_diff_turn,
        );
    }

    /// Reads the diff of the `file` picked among an opened commit's (or an
    /// opened stash's) into `diff`.
    fn load_file_diff(
        self,
        detail: Signal<Option<Rc<CommitDetail>>>,
        file: Signal<Option<String>>,
        diff: Signal<DiffState>,
        turns: Signal<u64>,
    ) {
        let turn = turns.get_untracked() + 1;
        turns.set(turn);
        let detail = detail.get_untracked();
        let file = file.get_untracked().and_then(|path| {
            let detail = detail.as_ref()?;
            let file = detail.files.iter().find(|file| file.path == path)?;
            Some((detail.commit.id.clone(), file.clone()))
        });
        let Some((id, file)) = file else {
            diff.set(DiffState::Nothing);
            return;
        };
        if !matches!(diff.get_untracked(), DiffState::Ready(_)) {
            diff.set(DiffState::Loading);
        }
        self.work(
            move |repo| repo.diff_commit_file(&id, &file),
            move |result| {
                if turns.get_untracked() == turn {
                    diff.set(match result {
                        Ok(diff) => DiffState::Ready(Rc::new(diff)),
                        Err(error) => DiffState::Failed(error.to_string()),
                    });
                }
            },
        );
    }

    // ----- stashes -----------------------------------------------------

    /// The stash `id` names, among the ones listed.
    fn stash_named(self, id: &str) -> Option<Stash> {
        self.stashes
            .with_untracked(|stashes| stashes.iter().find(|stash| stash.id == id).cloned())
    }

    /// Opens the stash `id`: the files it holds, and the diff of the first.
    pub(crate) fn open_stash(self, id: &str) {
        let Some(stash) = self.stash_named(id) else {
            return;
        };
        let turn = self.stash_turn.get_untracked() + 1;
        self.stash_turn.set(turn);
        self.stash.set(Some(stash.id.clone()));
        self.work(
            move |repo| repo.stash_detail(&stash),
            move |result| {
                if self.stash_turn.get_untracked() != turn {
                    return;
                }
                match result {
                    Ok(detail) => {
                        let first = detail.files.first().map(|file| file.path.clone());
                        batch(|| {
                            self.stash_detail.set(Some(Rc::new(detail)));
                            self.stash_file.set(first);
                        });
                        self.load_stash_diff();
                    }
                    Err(error) => self.say(Voice::Failed, error.to_string()),
                }
            },
        );
    }

    /// Shows the diff of the opened stash's file at `path`.
    pub(crate) fn select_stash_file(self, path: &str) {
        if self
            .stash_file
            .with_untracked(|now| now.as_deref() == Some(path))
        {
            return;
        }
        self.stash_file.set(Some(path.to_owned()));
        self.load_stash_diff();
    }

    fn load_stash_diff(self) {
        self.load_file_diff(
            self.stash_detail,
            self.stash_file,
            self.stash_diff,
            self.stash_diff_turn,
        );
    }

    /// Puts every change aside as a stash called `message` (Git names it
    /// where that is empty); `then` runs once it is.
    pub(crate) fn stash_all(self, message: &str, then: impl FnOnce() + 'static) {
        let message = message.trim().to_owned();
        self.act(
            Busy::Stashing,
            false,
            "Stashed the changes.",
            move |repo| repo.stash_all(&message),
            then,
        );
    }

    /// Brings the stash `id` back into the working tree. `pop`: and drops
    /// it, once it is back.
    pub(crate) fn restore_stash(self, id: &str, pop: bool) {
        let Some(stash) = self.stash_named(id) else {
            return;
        };
        let passed = if pop {
            format!("Popped “{}”.", stash.title())
        } else {
            format!("Applied “{}”: the stash is kept.", stash.title())
        };
        self.dropping.set(None);
        self.act(
            Busy::Restoring,
            false,
            passed,
            move |repo| {
                if pop {
                    repo.stash_pop(&stash)
                } else {
                    repo.stash_apply(&stash)
                }
            },
            move || self.tab.set(Tab::Changes),
        );
    }

    /// Asks whether to drop the stash `id`: the Stashes tab's confirm row
    /// shows until it is answered.
    pub(crate) fn ask_drop(self, id: &str) {
        self.dropping.set(Some(id.to_owned()));
    }

    /// The answer to [`Self::ask_drop`]: throws the stash away when
    /// `confirmed`.
    pub(crate) fn answer_drop(self, confirmed: bool) {
        if confirmed && untracked(|| self.waiting()) {
            return;
        }
        let Some(id) = self.dropping.get_untracked() else {
            return;
        };
        self.dropping.set(None);
        let Some(stash) = self.stash_named(&id).filter(|_| confirmed) else {
            return;
        };
        let passed = format!("Dropped “{}”.", stash.title());
        self.act(
            Busy::Dropping,
            false,
            passed,
            move |repo| repo.stash_drop(&stash),
            || {},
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

    /// Gives the local branch `branch` the name `to`; `then` runs once it
    /// has it.
    pub(crate) fn rename_branch(self, branch: &str, to: &str, then: impl FnOnce() + 'static) {
        let (branch, to) = (branch.to_owned(), to.trim().to_owned());
        let passed = format!("Renamed {branch} to {to}.");
        self.act(
            Busy::Renaming,
            false,
            passed,
            move |repo| repo.rename_branch(&branch, &to),
            then,
        );
    }

    /// Deletes the local branch `branch`. Where Git keeps it because it
    /// has commits no other branch has, the Branches panel asks, in Git's
    /// words, before it is forced ([`Self::answer_delete`]).
    pub(crate) fn delete_branch(self, branch: &str) {
        let branch = branch.to_owned();
        let named = branch.clone();
        self.deleting.set(None);
        self.act_on(
            Busy::Deleting,
            false,
            move |repo| repo.delete_branch(&branch, false),
            move |deletion| match deletion {
                Deletion::Done => Some(Said::new(Voice::Passed, format!("Deleted {named}."))),
                Deletion::Unmerged(said) => {
                    self.deleting.set(Some((named, said)));
                    None
                }
            },
        );
    }

    /// The answer to the question [`Self::delete_branch`] left: deletes the
    /// branch whatever only it has, when `confirmed`.
    pub(crate) fn answer_delete(self, confirmed: bool) {
        if confirmed && untracked(|| self.waiting()) {
            return;
        }
        let Some((branch, _)) = self.deleting.get_untracked() else {
            return;
        };
        self.deleting.set(None);
        if !confirmed {
            return;
        }
        let passed = format!("Deleted {branch}, and the commits only it had.");
        self.act(
            Busy::Deleting,
            false,
            passed,
            move |repo| repo.delete_branch(&branch, true).map(drop),
            || {},
        );
    }

    /// Merges `branch` into what is checked out. A merge that stops in
    /// conflict stays in progress: the sidebar says so until it is
    /// concluded by a commit or given up.
    pub(crate) fn merge(self, branch: &Branch) {
        let name = branch.name.clone();
        let into = self.status.with_untracked(|status| status.head.label());
        let merged = name.clone();
        self.act_on(
            Busy::Merging,
            false,
            move |repo| repo.merge(&name),
            move |merged_how| {
                Some(match merged_how {
                    Merged::Done => {
                        Said::new(Voice::Passed, format!("Merged {merged} into {into}."))
                    }
                    Merged::UpToDate => {
                        Said::new(Voice::Plain, format!("{into} has all of {merged} already."))
                    }
                    Merged::Conflicted(said) => {
                        self.tab.set(Tab::Changes);
                        Said::new(Voice::Failed, said)
                    }
                })
            },
        );
    }

    /// Gives the operation in progress up.
    pub(crate) fn abort_operation(self) {
        let Some(kind) = untracked(|| self.operation_kind()) else {
            return;
        };
        self.act(
            Busy::Aborting,
            false,
            format!(
                "Gave the {} up: everything is as it was before it.",
                kind.noun()
            ),
            move |repo| repo.abort_operation(kind),
            || {},
        );
    }

    /// Moves the operation in progress on, once its conflicts are settled
    /// and staged.
    pub(crate) fn continue_operation(self) {
        let Some(kind) = untracked(|| self.operation_kind()) else {
            return;
        };
        self.step(
            Busy::Continuing,
            format!("Finished the {}.", kind.noun()),
            move |repo| repo.continue_operation(kind),
        );
    }

    /// Leaves out the commit the operation stopped at, and goes on.
    pub(crate) fn skip_operation(self) {
        let Some(kind) = untracked(|| self.operation_kind()) else {
            return;
        };
        self.step(
            Busy::Skipping,
            format!("Skipped the commit: the {} is finished.", kind.noun()),
            move |repo| repo.skip_operation(kind),
        );
    }

    /// Runs `job`, a step of a sequence of commits, as [`Self::act_on`]
    /// does. Done, it says `passed`; stopped in conflict, it says Git's
    /// own words and shows the changes, where the conflict is settled.
    fn step(
        self,
        busy: Busy,
        passed: String,
        job: impl FnOnce(&Repo) -> git::Result<Outcome> + Send + 'static,
    ) {
        self.act_on(busy, false, job, move |outcome| {
            Some(match outcome {
                Outcome::Done => Said::new(Voice::Passed, passed),
                Outcome::Stopped(said) => {
                    self.show(Tab::Changes);
                    Said::new(Voice::Failed, said)
                }
            })
        });
    }

    /// The listed commit `id`, and the name of what is checked out: what a
    /// cherry-pick or a revert applies, and onto what. None while an
    /// operation is in progress, which is moved on or given up first.
    fn applied(self, id: &str) -> Option<(Commit, String)> {
        if self.operation.with_untracked(Option::is_some) {
            return None;
        }
        let commit = self
            .commits
            .with_untracked(|commits| commits.iter().find(|commit| commit.id == id).cloned())?;
        let head = self.status.with_untracked(|status| status.head.label());
        Some((commit, head))
    }

    /// Applies the listed commit `id` onto what is checked out. One that
    /// stops in conflict stays in progress, as a merge does.
    pub(crate) fn cherry_pick(self, id: &str) {
        let Some((commit, head)) = self.applied(id) else {
            return;
        };
        self.step(
            Busy::Picking,
            format!("Cherry-picked “{}” onto {head}.", commit.summary),
            move |repo| repo.cherry_pick(&commit),
        );
    }

    /// Makes the commit that undoes the listed commit `id`.
    pub(crate) fn revert(self, id: &str) {
        let Some((commit, head)) = self.applied(id) else {
            return;
        };
        self.step(
            Busy::Reverting,
            format!("Reverted “{}” on {head}.", commit.summary),
            move |repo| repo.revert(&commit),
        );
    }

    /// Asks for the name of a tag on the commit `id`: History's entry row
    /// shows until it is given or let go of.
    pub(crate) fn ask_tag(self, id: &str) {
        self.tagging.set(Some(id.to_owned()));
    }

    /// Lets go of the tag being named.
    pub(crate) fn cancel_tag(self) {
        self.tagging.set(None);
    }

    /// Makes the tag `name` on the commit being tagged. The entry row goes
    /// once it is made, and what was typed in it with it.
    pub(crate) fn create_tag(self, name: &str) {
        let Some(id) = self.tagging.get_untracked() else {
            return;
        };
        let name = name.trim().to_owned();
        let passed = format!("Tagged {} as {name}.", git::short_id(&id));
        self.act(
            Busy::Tagging,
            false,
            passed,
            move |repo| repo.create_tag(&name, &id),
            move || self.tagging.set(None),
        );
    }

    /// The remote the branch checked out talks to (tracked): its
    /// upstream's, else the first one.
    pub(crate) fn sync_remote(self) -> Option<String> {
        self.status
            .with(|status| status.upstream_remote().map(str::to_owned))
            .or_else(|| self.remotes.with(|remotes| remotes.first().cloned()))
    }

    /// Pushes the tag `name` to [`Self::sync_remote`].
    pub(crate) fn push_tag(self, name: &str) {
        let Some(remote) = untracked(|| self.sync_remote()) else {
            return;
        };
        let name = name.to_owned();
        let passed = format!("Pushed the tag {name} to {remote}.");
        self.act(
            Busy::Pushing,
            true,
            passed,
            move |repo| repo.push_tag(&remote, &name),
            || {},
        );
    }

    /// Tells the repository of the remote at `url`, by `name`; `then` runs
    /// once it knows it.
    pub(crate) fn add_remote(self, name: &str, url: &str, then: impl FnOnce() + 'static) {
        let (name, url) = (name.trim().to_owned(), url.trim().to_owned());
        let passed = format!("Added the remote {name}.");
        self.act(
            Busy::AddingRemote,
            false,
            passed,
            move |repo| repo.add_remote(&name, &url),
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
