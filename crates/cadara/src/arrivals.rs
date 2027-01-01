//! Takes what others write into the open projects without holding up the window.
//!
//! What arrives waits aside in its project (`project::Project::defer_arrivals`) until a copy of
//! the project replayed it on a thread of its own. The view keeps what it shows until then, and
//! all that arrived meanwhile comes with the next replay, as one update. On the web, which has
//! no threads, the replay runs on the page.

use crate::App;
use iced::time::{Duration, Instant};
use project::{CatchUpError, CaughtUp, DataId, Follower, News, NotCaughtUp, Project};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use workspace_kit::kinds::WorkspaceState;

/// The least time between two updates of a project with what others wrote.
const PACE: Duration = Duration::from_millis(100);
/// How long the edits of the user may throw replays away before one runs on the UI thread, where
/// no edit comes in between.
const PATIENCE: Duration = Duration::from_secs(1);
/// After a replay on the UI thread, how many times its length no other starts there.
const REST: u32 = 9;
/// How long the last replay may have taken for the next one to run on the UI thread.
const SHORT: Duration = Duration::from_secs(1);
/// How long the copy of a project stays once nothing arrives any more.
const KEEP: Duration = Duration::from_secs(10);

/// The copy that replayed, how long it took and what came of it.
type Landing = (Follower, Duration, Result<CaughtUp, CatchUpError>);

/// What replays the arrivals of one open project.
#[derive(Default)]
pub struct Arrivals {
    /// Away while it replays.
    follower: Option<Follower>,
    replaying: Option<Receiver<Landing>>,
    /// Lets the harness release a drag after the next replay lands but before the shell sees it.
    #[cfg(debug_driver)]
    pub(crate) ready: Option<std::sync::mpsc::Sender<()>>,
    /// The mark of what waited and the time when the last replay started.
    started: Option<(u64, Instant)>,
    /// Since when the edits of the user threw every replay away.
    behind: Option<Instant>,
    /// How long the last replay on a thread took.
    took: Duration,
    /// When the next replay may start.
    next: Option<Instant>,
    /// The mark of what waited at the start of a replay that failed as a whole, which only
    /// something new tries again.
    failed: Option<u64>,
}

impl Arrivals {
    /// Whether a replay is to start now or once its pause is over.
    fn wants(&self, project: &Project) -> bool {
        self.replaying.is_none()
            && self.failed != Some(project.beside_mark().0)
            && (self.behind.is_some() || project.has_news(self.follower.as_ref()))
    }

    fn due(&self, project: &Project) -> bool {
        self.next.is_none_or(|next| Instant::now() >= next) && self.wants(project)
    }

    /// Whether the next replay runs on the UI thread.
    fn stays_here(&self) -> bool {
        cfg!(target_arch = "wasm32")
            || (self.took < SHORT && self.behind.is_some_and(|since| since.elapsed() >= PATIENCE))
    }

    /// The copy of `project` for a replay that starts now, and what it is to replay.
    fn start(&mut self, project: &Project) -> (Follower, News) {
        let now = Instant::now();
        self.started = Some((project.beside_mark().0, now));
        self.next = Some(now + PACE);
        let kept = self.follower.take().filter(|f| f.follows(project));
        let mut follower = kept.unwrap_or_else(|| Follower::new(project));
        let news = follower.news(project);
        (follower, news)
    }

    /// The replay that ended on its thread since the last call.
    fn landed(&mut self) -> Option<Result<CaughtUp, CatchUpError>> {
        let landed = match self.replaying.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Ok((follower, took, caught_up)) => {
                self.took = took;
                self.follower = caught_up.is_ok().then_some(follower);
                caught_up
            }
            Err(TryRecvError::Disconnected) => Err(CatchUpError::Crashed),
        };
        self.replaying = None;
        Some(landed)
    }

    /// Lets go of the copy of `project` once nothing arrived for a while.
    fn tidy(&mut self, project: &Project) {
        let idle = self.started.is_some_and(|(_, at)| at.elapsed() >= KEEP);
        if idle && !self.wants(project) {
            self.follower = None;
        }
    }
}

impl App {
    /// The folders of the open projects that let what others write wait for a replay.
    fn shared_projects(&self) -> Vec<PathBuf> {
        let open = self.open_projects.iter();
        self.autosave
            .iter()
            .map(|autosave| (autosave, &self.project))
            .chain(open.map(|open| (&open.autosave, &open.project)))
            .filter(|(_, project)| project.defers_arrivals())
            .map(|(autosave, _)| autosave.path().to_path_buf())
            .collect()
    }

    /// Whether what others wrote waits for the pause before its replay.
    pub(crate) fn arrivals_wait(&self) -> bool {
        self.any_arrival(Arrivals::wants)
    }

    /// Whether something others wrote is replayed or waits for its replay.
    #[cfg(debug_driver)]
    pub(crate) fn arriving(&self) -> bool {
        self.any_arrival(|arrivals, project| {
            arrivals.replaying.is_some() || arrivals.wants(project)
        })
    }

    /// Whether something others wrote into the project at `path` is replayed or waits for it.
    pub(crate) fn arrives_at(&self, path: &Path) -> bool {
        let Some((project, _)) = self.project_of(path) else {
            return false;
        };
        let none = Arrivals::default();
        let arrivals = self.arrivals.get(path).unwrap_or(&none);
        arrivals.replaying.is_some() || arrivals.wants(project)
    }

    fn any_arrival(&self, is: impl Fn(&Arrivals, &Project) -> bool) -> bool {
        let none = Arrivals::default();
        self.shared_projects().iter().any(|path| {
            let arrivals = self.arrivals.get(path).unwrap_or(&none);
            self.project_of(path)
                .is_some_and(|(project, _)| is(arrivals, project))
        })
    }

    /// Shows what others wrote once it is replayed, and has what arrived since replayed.
    pub(crate) fn take_arrivals(&mut self) -> iced::Task<crate::Message> {
        let shared = self.shared_projects();
        self.arrivals.retain(|path, _| shared.contains(path));
        let mut task = iced::Task::none();
        for path in shared {
            let mut arrivals = self.arrivals.remove(&path).unwrap_or_default();
            if let Some(landed) = arrivals.landed() {
                task = task.chain(self.catch_up_workspace(&path));
                self.show_arrivals(&path, &mut arrivals, landed);
            }
            if self
                .project_of(&path)
                .is_some_and(|(project, _)| arrivals.due(project))
            {
                if arrivals.stays_here() {
                    task = task.chain(self.catch_up_workspace(&path));
                    self.replay_here(&path, &mut arrivals);
                } else {
                    self.replay_away(&path, &mut arrivals);
                }
            }
            if let Some((project, _)) = self.project_of(&path) {
                arrivals.tidy(project);
            }
            self.arrivals.insert(path, arrivals);
        }
        task
    }

    /// Replays all that waits in the project at `path` now and shows it, holding up the window
    /// meanwhile.
    pub(crate) fn finish_arrivals(&mut self, path: &Path) -> iced::Task<crate::Message> {
        if !self.arrives_at(path) {
            return iced::Task::none();
        }
        let task = self.catch_up_workspace(path);
        // A replay on its thread is thrown away, since this one takes what it had too.
        let mut arrivals = Arrivals::default();
        self.replay_here(path, &mut arrivals);
        self.arrivals.insert(path.to_path_buf(), arrivals);
        task
    }

    /// Has the workspace on screen catch up when it shows the project at `path`: what the user
    /// did on the state on screen is written on that state first.
    fn catch_up_workspace(&mut self, path: &Path) -> iced::Task<crate::Message> {
        if self.project_path() != Some(path) {
            return iced::Task::none();
        }
        let task = self.with_workspace(WorkspaceState::refresh);
        task.map_or_else(iced::Task::none, |task| task.map(crate::Message::Workspace))
    }

    /// Replays what waits in the project at `path` on a thread, which wakes the window when done.
    fn replay_away(&self, path: &Path, arrivals: &mut Arrivals) {
        let Some((project, _)) = self.project_of(path) else {
            return;
        };
        let (mut follower, news) = arrivals.start(project);
        let reg = self.reg.clone();
        let (land, landing) = channel();
        #[cfg(debug_driver)]
        let ready = arrivals.ready.take();
        let replay = move || {
            let start = Instant::now();
            let caught_up = follower.catch_up(&news, &reg);
            let _ = land.send((follower, start.elapsed(), caught_up));
            #[cfg(debug_driver)]
            if let Some(ready) = ready {
                let _ = ready.send(());
            }
            workspace_kit::background::wake();
        };
        if let Err(e) = std::thread::Builder::new()
            .name("arrivals".into())
            .spawn(replay)
        {
            log::error!("starting the replay of what others wrote failed: {e}");
        }
        arrivals.replaying = Some(landing);
    }

    /// Replays what waits in the project at `path` and shows it, holding up the window meanwhile.
    fn replay_here(&mut self, path: &Path, arrivals: &mut Arrivals) {
        let start = Instant::now();
        let Some((project, _)) = self.project_of(path) else {
            return;
        };
        let (mut follower, news) = arrivals.start(project);
        let caught_up = follower.catch_up(&news, &self.reg);
        arrivals.follower = caught_up.is_ok().then_some(follower);
        self.show_arrivals(path, arrivals, caught_up);
        arrivals.next = Some(Instant::now() + PACE.max(start.elapsed() * REST));
    }

    /// Takes `caught_up` into the open project at `path`, unless that changed meanwhile.
    fn show_arrivals(
        &mut self,
        path: &Path,
        arrivals: &mut Arrivals,
        caught_up: Result<CaughtUp, CatchUpError>,
    ) {
        let started = arrivals.started;
        let behind = arrivals.behind.take();
        let caught_up = match caught_up {
            Ok(caught_up) if caught_up.is_empty() => return,
            Ok(caught_up) => caught_up,
            Err(e) => {
                log::error!("what others wrote does not replay: {e}");
                arrivals.failed = started.map(|(mark, _)| mark);
                self.say_unreadable(path);
                return;
            }
        };
        let reg = self.reg.clone();
        let shown = self.shown_of(path);
        let drafted = self.drafted_tabs(path);
        let typed = self.typed_before(path);
        let Some((project, view, _)) = self.open_project_mut(path) else {
            return;
        };
        let before = project.log_len();
        let crashed = !caught_up.unreadable().is_empty();
        match project.take_caught_up(caught_up, &reg) {
            Ok((caught_up, _)) => *view = std::sync::Arc::new(caught_up),
            Err(NotCaughtUp::Changed) => {
                arrivals.behind = behind.or_else(|| started.map(|(_, at)| at));
                arrivals.next = None;
                return;
            }
            Err(NotCaughtUp::View(e)) => {
                log::error!("showing what others wrote failed: {e}");
                return;
            }
        }
        let mut arrived = project.log()[before..].iter();
        let files = arrived.any(|entry| entry.attachments().next().is_some());
        if files {
            let missing = project.missing_attachments();
            self.request_attachments(missing);
        }
        let told = self.tell_lost_texts(path, typed);
        self.close_vanished_tabs();
        if self.active_tab == crate::home::ActiveTab::Projects {
            self.rescan();
        }
        self.tell_deleted(path, shown, &told, &drafted);
        if crashed {
            self.say_unreadable(path);
        }
    }

    /// The data the tabs of the project at `path` show or edit in place that has a draft open.
    fn drafted_tabs(&self, path: &Path) -> Vec<DataId> {
        let kinds = crate::workspaces::kinds();
        let has_draft = |data: &DataId| {
            let view = self.project_view_of(path);
            view.is_some_and(|view| kinds.has_draft(view, *data))
        };
        let tabs = self.tabs.iter().filter(|tab| tab.path == path);
        let mut shown: Vec<_> = tabs.flat_map(|tab| [tab.home().1, tab.data]).collect();
        shown.sort_unstable();
        shown.dedup();
        shown.retain(has_draft);
        shown
    }

    /// Says which of what the tabs of the project at `path` had `shown` another person deleted,
    /// but for what the notice of a typed text `told`, and how a draft that was open there comes
    /// back.
    fn tell_deleted(
        &mut self,
        path: &Path,
        mut shown: Vec<(DataId, String)>,
        told: &[DataId],
        drafted: &[DataId],
    ) {
        if drafted.is_empty() {
            shown.retain(|(data, _)| !told.contains(data));
        }
        let Some(deleted) = self.deleted_of(path, shown) else {
            return;
        };
        let view = self.project_view_of(path);
        let gone = |data: &&DataId| view.is_some_and(|view| view.owner_of(**data).is_none());
        let kept = match drafted.iter().filter(gone).count() {
            0 => "",
            1 => " Your open dialog comes back if they undo that before you close Hinagata.",
            _ => " Your open dialogs come back if they undo that before you close Hinagata.",
        };
        self.report_error_on(
            format!("{deleted} by another person.{kept}"),
            crate::project_io::ErrorOn::Notice,
        );
    }

    /// Says that a replay crashed on what another person wrote in the project at `path`.
    fn say_unreadable(&mut self, path: &Path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.show_notice(format!(
            "A change by another person in {name} could not be read. It and what builds on it are left out."
        ));
    }
}
