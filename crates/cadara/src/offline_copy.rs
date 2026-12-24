//! Keeps the work that stays out of a shared project in a project of its own
//! (`docs/specs/sessions.md` section 6).
//!
//! The copy is written first. Only then the shared project lets go of the work, so a crash in
//! between leaves it in both, and the next try finds the copy by its id.

use crate::branch_switch::parts;
use crate::App;
use iced::time::{Duration, Instant};
use project::{Denial, Project, RefusedWork};
use session::{GuestSession, Name, Over, Stage};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use sync::Said;

/// How long to wait after a copy could not be written.
const KEEP_AGAIN: Duration = Duration::from_secs(5);

/// What the work a shared project can't keep follows from: the log, what the host said and
/// whether that is its answer to everything, and whether the session is over.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Mark {
    log: (u64, usize),
    said: Said,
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
}

impl App {
    /// Moves the changes the host of the project at `path` refused into a copy beside it, once the
    /// session is over also those that never arrived there.
    pub(crate) fn keep_offline_work(&mut self, path: &Path) {
        let again = self.sessions.keep_again.get(path);
        if again.is_some_and(|again| Instant::now() < *again) {
            return;
        }
        let Some(mark) = self.mark(path) else {
            return;
        };
        let keeping = self.sessions.keeping.entry(path.to_path_buf()).or_default();
        if keeping.nothing_at == Some(mark) {
            return;
        }
        #[cfg(debug_driver)]
        {
            keeping.looks += 1;
        }
        if self.stays_out(path).is_none() {
            self.sessions.keep_again.remove(path);
            let guest = self.sessions.guests.get_mut(path);
            if let Some(guest) = guest.filter(|guest| matches!(guest.stage(), Stage::Over(_))) {
                guest.settle();
            }
            let nothing_at = self.mark(path);
            if let Some(keeping) = self.sessions.keeping.get_mut(path) {
                keeping.nothing_at = nothing_at;
            }
            return;
        }
        // The camera it saves can build on the refused work.
        let Some(left) = self.leave_branch(path) else {
            self.keep_later(path);
            return;
        };
        let kept = self.stays_out(path).map(|work| {
            let copy = work
                .changes_the_design()
                .then(|| self.write_offline_copy(path, &work));
            let copy = copy.transpose()?;
            let left_out = self.let_go(path, &work);
            Ok::<_, storage::files::SaveError>((work, copy, left_out))
        });
        let opened = self.project_of(path);
        let opened = opened.map_or(left, |(project, _)| project.current_branch());
        self.enter_changed(path, left, opened);
        match kept {
            Some(Ok((work, copy, true))) => {
                self.sessions.keep_again.remove(path);
                if let Some(copy) = copy {
                    self.say_kept(path, &copy, &work);
                }
            }
            Some(Err(e)) => {
                self.keep_later(path);
                let name = workspace_kit::ui::library::project_name(path);
                self.report_file_error(format!(
                    "Your changes that stay out of the shared {name} could not be saved as a copy, retrying. Until then they stay in the project. {e}"
                ));
            }
            // More was written meanwhile, or the host took some of it.
            Some(Ok((.., false))) => self.keep_later(path),
            None => {}
        }
    }

    fn keep_later(&mut self, path: &Path) {
        let again = Instant::now() + KEEP_AGAIN;
        self.sessions.keep_again.insert(path.to_path_buf(), again);
    }

    fn mark(&self, path: &Path) -> Option<Mark> {
        let guest = self.sessions.guest(path)?;
        let (project, _) = self.project_of(path)?;
        let (peer, link) = guest.peer();
        Some(Mark {
            log: (project.times_dropped(), project.log_len()),
            said: peer.said(),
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
        &self,
        path: &Path,
        work: &RefusedWork,
    ) -> Result<PathBuf, storage::files::SaveError> {
        let folder = path.parent().map_or_default(Path::to_path_buf);
        let name = workspace_kit::ui::library::project_name(path);
        let is_there = Cell::new(false);
        let name = RefusedWork::copy_name(&name, |name| {
            let taken = folder.join(name);
            if !storage::fs::store().exists(&taken) {
                return false;
            }
            let log = storage::fs::store().read(&storage::layout::log_path(&taken));
            let there = log
                .ok()
                .and_then(|log| Project::from_bytes(&log, &self.reg).ok());
            is_there.set(there.is_some_and(|there| work.is_kept_in(&there)));
            !is_there.get()
        });
        let copy = folder.join(name);
        if !is_there.get() {
            // Autosave may not have stored an attachment added just before.
            storage::files::store_attachments(work.copy(), &mut BTreeSet::new())?;
            storage::files::create_project_folder(&copy, work.copy(), &self.reg)?;
        }
        Ok(copy)
    }

    /// Takes `work` out of the project at `path`, whose view shows it no longer then. Returns
    /// whether it is out.
    fn let_go(&mut self, path: &Path, work: &RefusedWork) -> bool {
        let Some(guest) = self.sessions.guests.get_mut(path) else {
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
        if is_over {
            guest.settle();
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
    // The reason isn't told of these.
    let out = out.map(|key| (key, Denial::Removed)).collect();
    project
        .refused_work(&out)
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
