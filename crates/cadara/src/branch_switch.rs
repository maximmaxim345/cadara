//! Creating, switching and merging the branches of an open project
//! (`docs/specs/branches.md`). The branch row of History asks for each of them,
//! a merge through its review (`crate::history_mode`), which writes it.
//!
//! A switch moves every tab of the project to the branch: each tab leaves, so
//! its camera stays saved on the branch it showed, the drafts of the branch
//! left are written to the recovery file and stay parked in the project, and
//! the tabs are made again from the branch's view, with the drafts and Undo
//! kept there. Each tab keeps the camera it had (`docs/specs/branches.md`
//! section 3). A tab whose data the branch lacks closes and comes back on
//! switching back, with the camera last saved on that branch.

use crate::{home, project_io::OpenProject, tabs::Tab, App};
use modeling_workspace::viewport::state::ModelingViewportState;
use project::Branch;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use workspace_kit::kinds::WorkspaceState;

/// Branch actions on the project of the tab on screen, else the one the Projects page shows.
#[derive(Debug, Clone)]
#[cfg_attr(not(debug_driver), allow(dead_code))]
pub enum BranchMessage {
    /// Creates a branch with this name from the open branch at its newest point and switches to it.
    New(String),
    /// Switches to the branch with this name.
    Switch(String),
    /// Merges the branch with this name into the open branch without a review, for the debug
    /// driver.
    Merge(String),
    /// Gives the branch with the first name the second one.
    Rename(String, String),
    /// Deletes the branch with this name.
    Delete(String),
}

/// A point of a branch, where a new branch starts.
#[derive(Debug, Clone, Copy)]
pub struct ForkPoint {
    pub from: project::BranchId,
    pub key: project::LogKey,
}

/// The project, view and autosave of the open project at `path`.
pub fn parts<'a>(
    project: &'a mut project::Project,
    view: &'a mut Arc<project::ProjectView>,
    autosave: &'a mut Option<storage::files::Autosave>,
    open: &'a mut [OpenProject],
    path: &Path,
) -> Option<(
    &'a mut project::Project,
    &'a mut Arc<project::ProjectView>,
    &'a mut storage::files::Autosave,
)> {
    if autosave.as_ref().is_some_and(|a| a.path() == path) {
        return Some((project, view, autosave.as_mut()?));
    }
    let open = open.iter_mut().find(|p| p.autosave.path() == path)?;
    Some((&mut open.project, &mut open.view, &mut open.autosave))
}

/// What tells the user that another window deleted the open branch `gone`.
fn shows_now(gone: &str, shown: &str) -> String {
    format!("{gone} was deleted there, so the project shows {shown} now.")
}

/// Why the project stays on its branch.
const NOT_SAVED: &str = "The project stays on this branch, since saving it failed.";

impl App {
    pub(crate) fn update_branches(&mut self, message: &BranchMessage) {
        let Some(path) = self.branch_project() else {
            return;
        };
        let result = match message {
            BranchMessage::New(name) => self.new_branch(&path, name, None),
            BranchMessage::Switch(name) => self
                .branch_named(&path, name)
                .map(|branch| self.switch_branch_of(&path, branch)),
            BranchMessage::Merge(name) => self
                .branch_named(&path, name)
                .and_then(|from| self.merge_into_open(&path, from)),
            BranchMessage::Rename(name, to) => self
                .branch_named(&path, name)
                .and_then(|branch| self.rename_branch(&path, branch, to)),
            BranchMessage::Delete(name) => self
                .branch_named(&path, name)
                .and_then(|branch| self.delete_branch(&path, branch)),
        };
        if let Err(e) = result {
            self.report_file_error(e);
        }
    }

    /// The folder of the project the branch actions act on, opened when needed.
    fn branch_project(&mut self) -> Option<PathBuf> {
        let path = match self.active_tab {
            home::ActiveTab::Document => self.tab()?.path.clone(),
            home::ActiveTab::Projects => self.home_view.project_path()?.to_path_buf(),
        };
        self.ensure_open(&path).then_some(path)
    }

    /// The name of the open branch of the project at `path`, `None` while it has only one branch.
    pub(crate) fn open_branch_name(&self, path: &Path) -> Option<String> {
        let (project, view) = self.project_of(path)?;
        let list = project.branch_list_in(view)?;
        let open = project.current_branch();
        let main = project::BranchId::main();
        let other = |id: &project::BranchId| *id != main && !list.deleted.contains(id);
        let several = open != main
            || list.lines.keys().any(other)
            || (!list.deleted.is_empty() && self.kept_a_deleted_branch(path));
        several.then(|| list.name(open).unwrap_or("Main").to_owned())
    }

    /// The branch of the project at `path` named `name`, ignoring case, the first in the list
    /// when branches made at the same time on two peers share it.
    fn branch_named(&self, path: &Path, name: &str) -> Result<project::BranchId, String> {
        let (project, _) = self
            .project_of(path)
            .ok_or_else(|| "The project is not open.".to_string())?;
        let branches = project
            .branches(&self.reg)
            .expect("modules of an open project are registered");
        branches
            .iter()
            .find(|b| b.name.to_lowercase() == name.trim().to_lowercase())
            .map(|b| b.id)
            .ok_or_else(|| format!("This project has no branch named {name}."))
    }

    /// Creates a branch named `name` from `at`, the open branch at its newest point while
    /// `None`, and moves every tab of the project to it. The start stays when leaving finds that
    /// another window deleted that branch.
    pub(crate) fn new_branch(
        &mut self,
        path: &Path,
        name: &str,
        at: Option<ForkPoint>,
    ) -> Result<(), String> {
        let branch = project::BranchId::new();
        self.starting_branch = Some(name.trim().to_string());
        let left = self.leave_branch(path, NOT_SAVED);
        self.starting_branch = None;
        let Some(left) = left else {
            return Ok(());
        };
        let (project, view, _) = parts(
            &mut self.project,
            &mut self.project_view,
            &mut self.autosave,
            &mut self.open_projects,
            path,
        )
        .ok_or_else(|| "The project is not open.".to_string())?;
        let created = match at {
            Some(ForkPoint { from, key }) => {
                let taken = project.heads_at(key);
                project.create_branch_at(branch, name, from, taken, &self.reg)
            }
            None => project.create_branch(branch, name, &self.reg),
        };
        *view = Arc::new(
            project
                .create_view(&self.reg)
                .expect("modules of an open project are registered"),
        );
        let opened = project.current_branch();
        self.enter_branch(path, left, opened);
        // Leaving kept a deleted branch open to start this one from it.
        if self.gone_branches(path).contains(&left) {
            self.follow_deleted_branches(path);
        }
        created.map_err(|e| e.to_string())
    }

    /// Names `branch` of the project at `path` `name`.
    pub(crate) fn rename_branch(
        &mut self,
        path: &Path,
        branch: project::BranchId,
        name: &str,
    ) -> Result<(), String> {
        let reg = self.reg.clone();
        self.change_list(path, |project| {
            project
                .rename_branch(branch, name, &reg)
                .map_err(|e| e.to_string())
        })
    }

    /// Deletes `branch` of the project at `path` with the drafts kept on it.
    pub(crate) fn delete_branch(
        &mut self,
        path: &Path,
        branch: project::BranchId,
    ) -> Result<(), String> {
        let reg = self.reg.clone();
        self.change_list(path, |project| {
            project
                .delete_branch(branch, &reg)
                .map_err(|e| e.to_string())
        })?;
        self.forget_deleted_branches(path, &[]);
        crate::thumbnails::remove_of_branch(path, branch);
        Ok(())
    }

    /// Runs `change` on the branch list of the project at `path`.
    fn change_list(
        &mut self,
        path: &Path,
        change: impl FnOnce(&mut project::Project) -> Result<(), String>,
    ) -> Result<(), String> {
        let (project, view, _) = parts(
            &mut self.project,
            &mut self.project_view,
            &mut self.autosave,
            &mut self.open_projects,
            path,
        )
        .ok_or_else(|| "The project is not open.".to_string())?;
        change(project)?;
        *view = Arc::new(
            project
                .create_view(&self.reg)
                .expect("modules of an open project are registered"),
        );
        Ok(())
    }

    /// Drops what this window keeps for the deleted branches of the project at `path`: their
    /// drafts and the tabs to open again on them. The branches of `spared` keep theirs.
    fn forget_deleted_branches(&mut self, path: &Path, spared: &[project::BranchId]) {
        let Some((project, _, autosave)) = parts(
            &mut self.project,
            &mut self.project_view,
            &mut self.autosave,
            &mut self.open_projects,
            path,
        ) else {
            return;
        };
        let branches = project
            .branches(&self.reg)
            .expect("modules of an open project are registered");
        let open = project.current_branch();
        let keep = |branch| {
            branch == open || spared.contains(&branch) || branches.iter().any(|b| b.id == branch)
        };
        project.keep_parked(keep);
        autosave.keep_drafts_on(keep);
        self.preview_guards.keep_branches(path, keep);
        self.closed_by_switch
            .retain(|(folder, branch), _| folder != path || keep(*branch));
    }

    /// Follows the branches of the project at `path` after joining the log of another window,
    /// which may have deleted some. Each on which this window has a draft, open or kept, comes
    /// back, so no draft is lost. Without one the tabs leave a deleted open branch for the one it
    /// started from, or for the one [`Self::new_branch`] is starting. Returns what to tell the user.
    pub(crate) fn follow_deleted_branches(&mut self, path: &Path) -> Option<String> {
        let (project, view) = self.project_of(path)?;
        let branches = project.branches(&self.reg).ok()?;
        let open = project.current_branch();
        let listed = |branch: project::BranchId| branches.iter().any(|b| b.id == branch);
        let list = project.branch_list(&self.reg).ok()??;
        let mut drafted: Vec<project::BranchId> = self
            .autosaves()
            .filter(|autosave| autosave.path() == path)
            .flat_map(|autosave| autosave.kept().iter().map(|draft| draft.branch))
            .filter(|branch| *branch != open)
            .collect();
        if crate::workspaces::shell_drafts(view, open).is_ok_and(|d| !d.is_empty()) {
            drafted.push(open);
        }
        drafted.retain(|branch| !listed(*branch));
        drafted.sort_unstable();
        drafted.dedup();
        let leaves = (!listed(open) && !drafted.contains(&open))
            .then(|| {
                let parent = list.lines.get(&open).and_then(|line| line.parent);
                let parent = branches.iter().find(|b| Some(b.id) == parent);
                parent.or_else(|| branches.first()).cloned()
            })
            .flatten();
        let mut told: Vec<String> = drafted
            .iter()
            .map(|branch| {
                let name = list.name(*branch).unwrap_or("Main");
                self.bring_back(path, *branch, name, *branch == open, "there")
            })
            .collect();
        let name = list.name(open).unwrap_or("Main");
        if let (Some(_), Some(starting)) = (&leaves, &self.starting_branch) {
            told.push(shows_now(name, starting));
        } else if let Some(next) = leaves {
            self.switch_branch_of(path, next.id);
            let left = self
                .project_of(path)
                .is_some_and(|(project, _)| project.current_branch() == next.id);
            told.push(if left {
                shows_now(name, &next.name)
            } else {
                format!("{name} was deleted there. This window still shows it, since saving the project failed.")
            });
        }
        self.forget_deleted_branches(path, &drafted);
        (!told.is_empty()).then(|| told.join(" "))
    }

    /// The branches the join of another window's log brought back to the project at `path`, which
    /// were `gone` before, as the notice of the join tells of them.
    pub(crate) fn tell_returned_branches(
        &self,
        path: &Path,
        gone: &[project::BranchId],
    ) -> Vec<String> {
        let Some(branches) = self
            .project_of(path)
            .and_then(|(project, _)| project.branches(&self.reg).ok())
        else {
            return Vec::new();
        };
        let drafts = storage::recovery::read(path, &self.reg).unwrap_or_default();
        branches
            .iter()
            .filter(|branch| gone.contains(&branch.id))
            .map(|Branch { id, name, .. }| {
                if drafts.iter().any(|draft| draft.branch == *id) {
                    format!(
                        "{name} is back, since another window has a draft on it. Delete it there."
                    )
                } else {
                    format!("{name} is back, since another window changed it.")
                }
            })
            .collect()
    }

    /// The branches of the project at `path` that were deleted and are off its list.
    pub(crate) fn gone_branches(&self, path: &Path) -> Vec<project::BranchId> {
        let Some((project, _)) = self.project_of(path) else {
            return Vec::new();
        };
        let list = project.branch_list(&self.reg).ok().flatten();
        let deleted = list.unwrap_or_default().deleted;
        if deleted.is_empty() {
            return Vec::new();
        }
        let listed = project.branches(&self.reg).unwrap_or_default();
        deleted
            .into_iter()
            .filter(|branch| !listed.iter().any(|b| b.id == *branch))
            .collect()
    }

    /// Lists the deleted `branch` of the project at `path` again for the draft this window has on
    /// it, and says so, `place` being where it was deleted.
    fn bring_back(
        &mut self,
        path: &Path,
        branch: project::BranchId,
        name: &str,
        open: bool,
        place: &str,
    ) -> String {
        let reg = self.reg.clone();
        let mut listed = String::new();
        let kept = self.change_list(path, |project| {
            listed = project
                .keep_branch(branch, &reg)
                .map_err(|e| e.to_string())?;
            Ok(())
        });
        if let Err(e) = kept {
            log::error!("keeping a deleted branch with a draft failed: {e}");
            return format!(
                "{name} was deleted {place} and could not be kept for the draft on it. {e}"
            );
        }
        let autosave = parts(
            &mut self.project,
            &mut self.project_view,
            &mut self.autosave,
            &mut self.open_projects,
            path,
        );
        if let Some((_, _, autosave)) = autosave {
            autosave.write_drafts_again();
        }
        let draft = if open {
            "has an open draft"
        } else {
            "keeps a draft"
        };
        let stays = if listed == name {
            "stays".to_string()
        } else {
            format!("stays as {listed}")
        };
        format!("{name} was deleted {place}, and {stays} since this window {draft} on it.")
    }

    /// Moves every tab of the project at `path` to `branch`.
    pub(crate) fn switch_branch_of(&mut self, path: &Path, branch: project::BranchId) {
        if self
            .project_of(path)
            .is_some_and(|(project, _)| project.current_branch() == branch)
        {
            return;
        }
        let Some(left) = self.leave_branch(path, NOT_SAVED) else {
            return;
        };
        // Leaving may have taken in the log of another window, which deleted the branch.
        let listed = self.project_of(path).is_some_and(|(project, _)| {
            let branches = project.branches(&self.reg);
            branches.is_ok_and(|branches| branches.iter().any(|b| b.id == branch))
        });
        if !listed {
            self.enter_branch(path, left, left);
            self.report_file_error("This branch was deleted in another window.".into());
            return;
        }
        if let Some((project, view, _)) = parts(
            &mut self.project,
            &mut self.project_view,
            &mut self.autosave,
            &mut self.open_projects,
            path,
        ) {
            project.open_branch(branch);
            *view = Arc::new(
                project
                    .create_view(&self.reg)
                    .expect("modules of an open project are registered"),
            );
        }
        self.enter_branch(path, left, branch);
    }

    /// Takes every tab of the project at `path` out of History, lets the one on screen leave and
    /// writes the project with the drafts of its open branch, which it returns. `stays` tells the
    /// user what doesn't happen when that fails.
    ///
    /// A failed write leaves the project on its branch, `None`: autosave writes only the drafts
    /// of the open branch again, so those of a branch left unwritten would miss their last edits.
    /// A write held back for the log of another window first takes that in, which may have
    /// deleted a branch. A deleted branch still open, since saving failed, comes back when it
    /// has a draft.
    pub(crate) fn leave_branch(&mut self, path: &Path, stays: &str) -> Option<project::BranchId> {
        self.list_open_draft(path);
        for _ in 0..crate::project_io::MAX_JOINS {
            let left = self.leave_and_write(path, stays)?;
            let held =
                |autosave: &storage::files::Autosave| autosave.path() == path && autosave.held();
            if !self.autosaves().any(held) {
                return Some(left);
            }
            self.enter_branch(path, left, left);
            if !self.receive_saves() {
                break;
            }
        }
        self.leave_and_write(path, stays)
    }

    /// Lists the open branch of the project at `path` again when it was deleted and has a draft,
    /// which no list would lead to once the branch is left.
    fn list_open_draft(&mut self, path: &Path) {
        let gone = self.gone_branches(path);
        let Some((project, view)) = self.project_of(path) else {
            return;
        };
        let open = project.current_branch();
        if !gone.contains(&open)
            || crate::workspaces::shell_drafts(view, open).is_ok_and(|drafts| drafts.is_empty())
        {
            return;
        }
        let list = project.branch_list(&self.reg).ok().flatten();
        let name = list.as_ref().and_then(|list| list.name(open));
        let name = name.unwrap_or("Main").to_string();
        let told = self.bring_back(path, open, &name, true, "in another window");
        self.report_error_on(told, crate::project_io::ErrorOn::Notice);
    }

    /// One try of [`Self::leave_branch`].
    fn leave_and_write(&mut self, path: &Path, stays: &str) -> Option<project::BranchId> {
        for index in 0..self.tabs.len() {
            let tab = &self.tabs[index];
            if tab.path != path || tab.history.is_none() {
                continue;
            }
            self.close_history(index);
            if let Some(view) = self.project_view_of(path).cloned() {
                self.tabs[index].viewport.update(view);
            }
        }
        let shown = self.active_tab == home::ActiveTab::Document
            && self.tab().is_some_and(|tab| tab.path == path);
        if shown {
            self.with_workspace(WorkspaceState::leave);
        }
        let (project, view, autosave) = parts(
            &mut self.project,
            &mut self.project_view,
            &mut self.autosave,
            &mut self.open_projects,
            path,
        )?;
        let flushed = autosave.flush(project, view, &self.reg);
        let left = project.current_branch();
        if let Err(e) = flushed {
            log::error!("autosave before a switch of branch failed: {e}");
            self.report_error_on(format!("{stays} {e}"), crate::project_io::ErrorOn::Saving);
            if shown {
                self.with_workspace(WorkspaceState::enter);
            }
            return None;
        }
        self.end_save_error();
        Some(left)
    }

    /// Makes the tabs of the project at `path` again from the view of `opened`, closing those
    /// whose data it lacks until `left` opens again and reopening those `opened` closed. Editing
    /// a part in place ends, a draft stays with the part.
    pub(crate) fn enter_branch(
        &mut self,
        path: &Path,
        left: project::BranchId,
        opened: project::BranchId,
    ) {
        if left == opened {
            self.preview_guards.open_branch(path, opened);
            if self.active_tab == home::ActiveTab::Document
                && self.tab().is_some_and(|tab| tab.path == path)
            {
                self.with_workspace(WorkspaceState::enter);
            }
            return;
        }
        self.enter_changed(path, left, opened);
    }

    /// Like [`App::enter_branch`], also where the project changed on the same branch.
    pub(crate) fn enter_changed(
        &mut self,
        path: &Path,
        left: project::BranchId,
        opened: project::BranchId,
    ) {
        self.preview_guards.open_branch(path, opened);
        let (Some(view), Some(cache)) = (
            self.project_view_of(path).cloned(),
            self.model_cache_of(path).cloned(),
        ) else {
            return;
        };
        let shown = self.active_tab == home::ActiveTab::Document
            && self.tab().is_some_and(|tab| tab.path == path);
        let active = self
            .active_doc
            .map(|i| (self.tabs[i].path.clone(), self.tabs[i].home().1));
        self.reopen_tabs(path, left, opened, &view, &cache);
        let had_active = active.is_some();
        self.active_doc = active
            .and_then(|(p, data)| self.tabs.iter().position(|t| t.path == p && t.data == data));
        if self.active_doc.is_none() {
            if let Some(first) = self.tabs.iter().position(|t| t.path == path) {
                self.active_doc = Some(first);
            } else if had_active {
                self.show_no_document();
                self.navigate(home::HomeView::Project {
                    path: path.to_path_buf(),
                    folder: None,
                });
            }
        }
        self.tab_strip.reveal(self.active_doc, self.tabs.len());
        if shown && self.active_doc.is_some() {
            self.with_workspace(WorkspaceState::enter);
        }
        for tab in &mut self.tabs {
            if tab.path == path {
                tab.viewport.update(view.clone());
            }
        }
        self.sync_retained_images();
        self.thumbnails.forget(|project| project == path);
        if self.active_tab == home::ActiveTab::Projects {
            self.refresh_forgotten_thumbnails();
        }
        if let Some(data) = self
            .active_doc
            .map(|index| &self.tabs[index])
            .filter(|tab| tab.path == path)
            .map(|tab| tab.data)
        {
            self.refresh_missing_thumbnail(path, data);
        }
    }

    /// Opens the tabs of the project at `path` again from `view`. Those whose data `opened` lacks
    /// close until `left` is open again, and those that closed so on `opened` come back.
    fn reopen_tabs(
        &mut self,
        path: &Path,
        left: project::BranchId,
        opened: project::BranchId,
        view: &Arc<project::ProjectView>,
        cache: &Arc<model_cache::ModelCache>,
    ) {
        let kinds = crate::workspaces::kinds();
        let mut closed = Vec::new();
        let mut index = 0;
        while index < self.tabs.len() {
            let tab = &self.tabs[index];
            if tab.path != path {
                index += 1;
                continue;
            }
            // A tab that edits a part in place goes back to its assembly and that camera.
            let (document, data) = tab.home();
            let viewport = tab.host.as_ref().map_or(&tab.viewport, |h| &h.viewport);
            if let Some(host) = &tab.host {
                cache.release_hosting(host.at.around, &host.at.way, host.at.host);
            }
            let kept = viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.saved_view())
                .or(tab.kept_view);
            let made = view
                .module_of(data)
                .and_then(|_| Tab::new(&kinds, path, view, cache, document, data));
            if let Some(mut made) = made {
                made.kept_view = kept;
                made.notice = self.tabs[index].notice.take();
                self.tabs[index] = made;
                index += 1;
            } else {
                closed.push((document, data));
                self.tabs.remove(index);
            }
        }
        if !closed.is_empty() {
            self.closed_by_switch
                .entry((path.to_path_buf(), left))
                .or_default()
                .extend(closed);
        }
        let back = self
            .closed_by_switch
            .remove(&(path.to_path_buf(), opened))
            .unwrap_or_default();
        for (document, data) in back {
            let open = self.tabs.iter().any(|t| t.path == path && t.data == data);
            if open || view.module_of(data).is_none() {
                continue;
            }
            if let Some(tab) = Tab::new(&kinds, path, view, cache, document, data) {
                self.tabs.push(tab);
            }
        }
    }

    /// Shows the camera the tab on screen kept across a switch of branch once its view exists,
    /// after its workspace showed the camera saved on the branch.
    pub(crate) fn show_kept_view(&mut self) {
        let Some(tab) = self.tab_mut() else {
            return;
        };
        let Some(kept) = tab.kept_view else {
            return;
        };
        let shown = tab
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.restore_view(&kept, Vec::new());
            });
        if shown.is_some() {
            tab.kept_view = None;
        }
    }

    /// Merges `from` into the open branch of the project at `path` at the newest point of both,
    /// one step of the project's Undo.
    fn merge_into_open(&mut self, path: &Path, from: project::BranchId) -> Result<(), String> {
        let (project, view, _) = parts(
            &mut self.project,
            &mut self.project_view,
            &mut self.autosave,
            &mut self.open_projects,
            path,
        )
        .ok_or_else(|| "The project is not open.".to_string())?;
        let into = project.current_branch();
        let taken = project.heads();
        project
            .merge_branch_at(from, into, taken)
            .map_err(|e| e.to_string())?;
        *view = Arc::new(
            project
                .create_view(&self.reg)
                .expect("modules of an open project are registered"),
        );
        self.close_vanished_tabs();
        Ok(())
    }
}
