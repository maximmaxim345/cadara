//! Keeps the work that stays out of a shared project in a project of its own
//! (`docs/specs/sessions.md` section 6).
//!
//! The copy is written first. The shared project lets go of the work only once the store has the
//! copy, which in the browser may take until a later call. An app that ends in between leaves the
//! work in both, and the next one finds the copy by its id.

use crate::branch_switch::parts;
use crate::home::ActiveTab;
use crate::project_io::create_copy;
use crate::App;
use iced::time::{Duration, Instant};
use project::{AttachmentId, Denial, Project, RefusedWork};
use session::{GuestSession, Name, Over, Stage};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use storage::fs::Revision;
use sync::{LinkId, Said};
use workspace_kit::kinds::WorkspaceState;

/// How long to wait after a copy could not be written, twice as long after each failure in a row.
const KEEP_AGAIN: Duration = Duration::from_secs(5);
const KEEP_AGAIN_AT_MOST: Duration = Duration::from_secs(60);

/// How long an answer of the store counts, which a tab in the background may read late.
const FRESH: Duration = Duration::from_secs(5);

/// What the work a shared project can't keep follows from: the log, what the host said on which
/// connection, whether that is its answer to everything, and whether the session is over.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Mark {
    log: (u64, usize),
    said: Said,
    link: Option<LinkId>,
    has_judged: bool,
    is_over: bool,
}

/// How far the work of a shared project is on its way into a copy.
#[derive(Default)]
pub struct Keeping {
    /// The project a look found nothing to keep in. A look reads the whole log.
    nothing_at: Option<Mark>,
    /// How often it looked.
    #[cfg(debug_driver)]
    pub looks: usize,
    /// When to try again after that failed, how long that is, and how often it did in a row.
    again: Option<(Instant, Duration)>,
    failures: u32,
    /// The attachments of the work the store took on a try that failed later.
    attachments: BTreeSet<AttachmentId>,
    /// What leaves the project once its copy is stored.
    written: Option<Written>,
    /// Copies the store doesn't hold any more, which this window may not know.
    gone: BTreeSet<PathBuf>,
}

impl Keeping {
    /// Whether it goes on by itself as time passes.
    pub const fn waits(&self) -> bool {
        self.again.is_some() || self.written.is_some()
    }

    fn try_later(&mut self) {
        let pause = KEEP_AGAIN * (1 << self.failures.min(6));
        let pause = pause.min(KEEP_AGAIN_AT_MOST);
        self.again = Some((Instant::now() + pause, pause));
        self.failures += 1;
    }

    /// Ends the pause before the next try, giving how long it was.
    #[cfg(debug_driver)]
    pub fn end_pause(&mut self) -> Option<Duration> {
        let (again, pause) = self.again.as_mut()?;
        *again = Instant::now();
        Some(*pause)
    }
}

struct Written {
    work: RefusedWork,
    /// `None` for work only its author sees, which needs none.
    copy: Option<OfflineCopy>,
    /// The connection the host refused it on, `None` once the session is over. On another one
    /// the work is looked at anew, since much may have changed until then.
    link: Option<LinkId>,
}

/// The project that keeps the work.
struct OfflineCopy {
    path: PathBuf,
    /// The log this app wrote there, unless another one wrote the copy before.
    log: Option<Revision>,
    /// The log as the store holds it, on its way since then.
    stored: Option<(Instant, Reading)>,
}

type Reading = Pin<Box<dyn Future<Output = std::io::Result<Vec<u8>>>>>;

/// Whether the store holds the copy.
enum Stored {
    Unknown,
    Yes,
    /// Somebody removed or renamed it.
    No,
    Unreadable,
}

impl App {
    /// Moves the changes the host of the project at `path` refused into a copy beside it, once the
    /// session is over also those that never arrived there.
    pub(crate) fn keep_offline_work(&mut self, path: &Path) {
        // Until then the project is written as somebody who may be gone the next moment.
        if !self.user.stored() {
            return;
        }
        let Some(mark) = self.mark(path) else {
            return;
        };
        let keeping = self.sessions.keeping.entry(path.to_path_buf()).or_default();
        keeping.written.take_if(|written| written.link != mark.link);
        let is_early = keeping
            .again
            .is_some_and(|(again, _)| Instant::now() < again);
        // Until the host answered nobody knows what it refuses.
        if is_early || keeping.nothing_at == Some(mark) || !(mark.has_judged || mark.is_over) {
            return;
        }
        if keeping.written.is_none() && !self.copy_offline_work(path) {
            return;
        }
        let stored = self.is_stored(path);
        let Some(keeping) = self.sessions.keeping.get_mut(path) else {
            return;
        };
        match stored {
            Stored::Unknown => {}
            Stored::Yes => self.leave_to_copy(path),
            Stored::No => {
                let written = keeping.written.take();
                let copy = written.and_then(|written| written.copy);
                keeping.gone.extend(copy.map(|copy| copy.path));
                keeping.try_later();
            }
            Stored::Unreadable => keeping.try_later(),
        }
    }

    /// Whether the store holds the copy written of the project at `path`, also when somebody drew
    /// in it. Only then the project may lose the work.
    fn is_stored(&mut self, path: &Path) -> Stored {
        let keeping = self.sessions.keeping.get_mut(path);
        let Some(written) = keeping.and_then(|keeping| keeping.written.as_mut()) else {
            return Stored::Unknown;
        };
        let Some(copy) = &mut written.copy else {
            return Stored::Yes;
        };
        let store = storage::fs::store();
        if store.busy() {
            copy.stored = None;
            return Stored::Unknown;
        }
        let (asked, reading) = copy.stored.get_or_insert_with(|| {
            let log = storage::layout::log_path(&copy.path);
            (Instant::now(), store.read_stored(log))
        });
        let Poll::Ready(log) = reading
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        else {
            return Stored::Unknown;
        };
        let is_fresh = asked.elapsed() < FRESH;
        copy.stored = None;
        if !is_fresh {
            return Stored::Unknown;
        }
        match log {
            Ok(log) => {
                let is_kept = Some(Revision::of(&log)) == copy.log
                    || Project::from_bytes(&log, &self.reg)
                        .is_ok_and(|there| written.work.is_kept_in(&there));
                if is_kept {
                    Stored::Yes
                } else {
                    Stored::No
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Stored::No,
            Err(e) => {
                log::error!("reading an offline copy failed: {e}");
                Stored::Unreadable
            }
        }
    }

    /// Writes the copy of the work the project at `path` can't keep, whose tabs stay as they are.
    /// Returns whether there is work to take out of the project.
    fn copy_offline_work(&mut self, path: &Path) -> bool {
        let Some(keeping) = self.sessions.keeping.get_mut(path) else {
            return false;
        };
        #[cfg(debug_driver)]
        {
            keeping.looks += 1;
        }
        let is_first_try = keeping.failures == 0;
        if self.stays_out(path).is_none() {
            self.settle(path);
            let nothing_at = self.mark(path);
            if let Some(keeping) = self.sessions.keeping.get_mut(path) {
                *keeping = Keeping {
                    nothing_at,
                    #[cfg(debug_driver)]
                    looks: keeping.looks,
                    ..Keeping::default()
                };
            }
            return false;
        }
        let is_shown = self.active_tab == ActiveTab::Document
            && self.tab().is_some_and(|tab| tab.path == path);
        if is_shown && is_first_try {
            // The camera it saves can build on the work, and the copy opens with it.
            self.in_present(|app| {
                app.with_workspace(WorkspaceState::leave);
                app.with_workspace(WorkspaceState::enter);
            });
        }
        let Some(work) = self.stays_out(path) else {
            return false;
        };
        let link = self.sessions.guest(path).and_then(|guest| guest.peer().1);
        let copy = work
            .changes_the_design()
            .then(|| self.write_offline_copy(path, &work))
            .transpose();
        let Some(keeping) = self.sessions.keeping.get_mut(path) else {
            return false;
        };
        match copy {
            Ok(copy) => {
                keeping.again = None;
                keeping.written = Some(Written { work, copy, link });
                true
            }
            Err(e) => {
                keeping.try_later();
                let name = workspace_kit::ui::library::project_name(path);
                self.report_file_error(format!(
                    "Your changes that stay out of the shared {name} could not be saved as a copy, retrying. Until then they stay in the project. {e}"
                ));
                false
            }
        }
    }

    /// Takes the work whose copy is stored out of the project at `path`.
    fn leave_to_copy(&mut self, path: &Path) {
        let why =
            "Your offline work stays in the shared project for now, since saving that failed.";
        let left = self.leave_branch(path, why);
        let Some(keeping) = self.sessions.keeping.get_mut(path) else {
            return;
        };
        let Some(left) = left else {
            keeping.try_later();
            return;
        };
        let Some(Written { work, copy, .. }) = keeping.written.take() else {
            return;
        };
        if !self.let_go(path, &work) {
            // More was drawn while the copy was written, or the host took some of it.
            if let Some(keeping) = self.sessions.keeping.get_mut(path) {
                keeping.try_later();
            }
            // The copy stays, since another window may have drawn in it, and a further one follows.
            self.enter_branch(path, left, left);
            return;
        }
        self.sessions.keeping.remove(path);
        if self.stays_out(path).is_none() {
            self.settle(path);
        }
        let opened = self.project_of(path);
        let opened = opened.map_or(left, |(project, _)| project.current_branch());
        self.enter_changed(path, left, opened);
        if let Some(copy) = copy {
            self.say_kept(path, &copy.path, &work);
        }
    }

    /// Counts nothing the project at `path` holds by now as waiting, once its session is over.
    fn settle(&mut self, path: &Path) {
        let guest = self.sessions.guests.get_mut(path);
        // A removed guest stays read only. Keep its receipts in case the old log
        // is still on disk after a failed save or a crash before autosave.
        if let Some(guest) = guest.filter(|guest| matches!(guest.stage(), Stage::Over(Over::Ended)))
        {
            guest.settle();
        }
    }

    fn mark(&self, path: &Path) -> Option<Mark> {
        let guest = self.sessions.guest(path)?;
        let (project, _) = self.project_of(path)?;
        let (peer, link) = guest.peer();
        Some(Mark {
            log: (project.times_dropped(), project.log_len()),
            said: peer.said(),
            link,
            has_judged: link.is_some_and(|link| peer.has_judged(link)),
            is_over: matches!(guest.stage(), Stage::Over(_)),
        })
    }

    /// The work the shared project at `path` can't keep.
    fn stays_out(&self, path: &Path) -> Option<RefusedWork> {
        let guest = self.sessions.guest(path)?;
        let (project, _) = self.project_of(path)?;
        if matches!(guest.stage(), Stage::Over(_)) {
            return never_arrived(guest, project);
        }
        let (peer, link) = guest.peer();
        peer.refused_work(link?, project)
    }

    /// Writes the copy that keeps `work` beside the project at `path`, or finds the one an app
    /// wrote that ended before it could let go of the work.
    fn write_offline_copy(
        &mut self,
        path: &Path,
        work: &RefusedWork,
    ) -> Result<OfflineCopy, storage::files::SaveError> {
        let store = storage::fs::store();
        let folder = path.parent().map_or_default(Path::to_path_buf);
        let name = workspace_kit::ui::library::project_name(path);
        let is_there = Cell::new(false);
        let gone = self.sessions.keeping.get(path);
        let gone = gone.map_or_else(BTreeSet::new, |keeping| keeping.gone.clone());
        let name = RefusedWork::copy_name(&name, |name| {
            let taken = folder.join(name);
            if !store.exists(&taken) {
                return false;
            }
            if gone.contains(&taken) {
                return true;
            }
            let log = store.read(&storage::layout::log_path(&taken));
            let there = log
                .ok()
                .and_then(|log| Project::from_bytes(&log, &self.reg).ok());
            is_there.set(there.is_some_and(|there| work.is_kept_in(&there)));
            !is_there.get()
        });
        let path_of_copy = folder.join(name);
        if !is_there.get() {
            if let Some(keeping) = self.sessions.keeping.get_mut(path) {
                // Autosave may not have stored an attachment added just before.
                storage::files::store_attachments(work.copy(), &mut keeping.attachments)?;
            }
        }
        let (project, _) = self
            .project_of(path)
            .expect("its work was just read from it");
        let log = if is_there.get() {
            // The app may have ended right after it wrote the log of the copy.
            if !store.exists(&storage::layout::withheld_path(&path_of_copy)) {
                session::keep_withheld_of_copy(path, project, &path_of_copy, work.copy())
                    .map_err(std::io::Error::other)?;
            }
            None
        } else {
            create_copy(path, project, &path_of_copy, work.copy(), &self.reg)?;
            let written = store.read(&storage::layout::log_path(&path_of_copy));
            written.ok().map(|written| Revision::of(&written))
        };
        if let Some(keeping) = self.sessions.keeping.get_mut(path) {
            keeping.gone.remove(&path_of_copy);
        }
        // Else a power cut could take the copy and leave the project without the work.
        store.sync_dir(&path_of_copy);
        store.sync_dir(&folder);
        Ok(OfflineCopy {
            path: path_of_copy,
            log,
            stored: None,
        })
    }

    /// Takes `work` out of the project at `path`, whose view shows it no longer then. Returns
    /// whether it is out.
    fn let_go(&mut self, path: &Path, work: &RefusedWork) -> bool {
        let Some(guest) = self.sessions.guests.get(path) else {
            return false;
        };
        let opened = parts(
            &mut self.project,
            &mut self.project_view,
            &mut self.autosave,
            &mut self.open_projects,
            path,
        );
        let Some((project, view, _)) = opened else {
            return false;
        };
        let is_over = matches!(guest.stage(), Stage::Over(_));
        let (peer, link) = guest.peer();
        let done = match link {
            _ if is_over => project.drop_refused(work),
            Some(link) => peer.let_go(link, project, work),
            None => return false,
        };
        if done.is_err() {
            return false;
        }
        *view = std::sync::Arc::new(
            project
                .create_view(&self.reg)
                .expect("modules of an open project are registered"),
        );
        true
    }

    /// Tells the user where their work is and why.
    fn say_kept(&mut self, path: &Path, copy: &Path, work: &RefusedWork) {
        self.note_opened(copy);
        let guest = self.sessions.guest(path);
        let host = guest.and_then(GuestSession::host);
        let host = host.map_or("the host", Name::as_str);
        let over = guest.and_then(|guest| match guest.stage() {
            Stage::Over(over) => Some(*over),
            _ => None,
        });
        let why = why(host, over, work);
        let name = workspace_kit::ui::library::project_name(copy);
        self.tell(format!(
            "Your offline work was saved in the separate project {name}, because {why}. It did not change the shared design."
        ));
    }
}

/// What the host of `guest` never took of `project` in a session that is over.
fn never_arrived(guest: &GuestSession, project: &Project) -> Option<RefusedWork> {
    let waited = guest.waited(project)?;
    let out = waited.missing.into_iter().chain(waited.refused);
    project
        .offline_work(out)
        .filter(RefusedWork::changes_the_design)
}

/// Why `work` stays out of the project of `host`, as the end of a sentence.
fn why(host: &str, over: Option<Over>, work: &RefusedWork) -> String {
    match over {
        Some(Over::Ended) => return format!("{host} ended the session before it arrived"),
        Some(Over::Removed) => return format!("{host} ended your access"),
        None => {}
    }
    let mut reasons = work.refused().values();
    // What builds on a refused change only follows it.
    match reasons.find(|reason| !matches!(reason, Denial::BuildsOn(_))) {
        Some(Denial::ViewOnly) => format!("{host} withdrew your editing access"),
        Some(Denial::Removed) => format!("{host} ended your access"),
        Some(Denial::OtherBranch) => "you can only edit your own branch".into(),
        Some(Denial::MergeTarget) => "you can't merge into this branch".into(),
        Some(Denial::SharedByBranches) => {
            "only someone who can edit every branch can change what all branches share".into()
        }
        _ => format!("{host}'s project could not take it"),
    }
}
