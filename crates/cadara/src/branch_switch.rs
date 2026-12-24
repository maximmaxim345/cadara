//! Creating, switching and merging the branches of an open project
//! (`docs/specs/branches.md`), which only the debug driver reaches until the
//! branch list of plan step 26 shows them.
//!
//! A switch moves every tab of the project to the branch: each tab leaves, so
//! its camera stays saved on the branch it showed, the drafts of the branch
//! left are written to the recovery file and stay parked in the project, and
//! the tabs are made again from the branch's view, with the drafts and Undo
//! kept there. Each tab keeps the camera it had (`docs/specs/branches.md` open
//! point 10). A tab whose data the branch lacks closes and comes back on
//! switching back, with the camera last saved on that branch.

use crate::{home, project_io::OpenProject, tabs::Tab, App};
use modeling_workspace::viewport::state::ModelingViewportState;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use workspace_kit::kinds::WorkspaceState;

/// Branch actions on the project of the tab on screen, else the one the Projects page shows.
#[derive(Debug, Clone)]
pub enum BranchMessage {
    /// Creates a branch with this name from the open branch at its newest point and switches to it.
    New(String),
    /// Switches to the branch with this name.
    Switch(String),
    /// Merges the branch with this name into the open branch.
    Merge(String),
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

/// Why the project stays on its branch.
const NOT_SAVED: &str = "The project stays on this branch, since saving it failed.";

impl App {
    pub(crate) fn update_branches(&mut self, message: &BranchMessage) {
        let Some(path) = self.branch_project() else {
            return;
        };
        let result = match message {
            BranchMessage::New(name) => self.new_branch(&path, name),
            BranchMessage::Switch(name) => self
                .branch_named(&path, name)
                .map(|branch| self.switch_branch_of(&path, branch)),
            BranchMessage::Merge(name) => self
                .branch_named(&path, name)
                .and_then(|from| self.merge_into_open(&path, from)),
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

    fn new_branch(&mut self, path: &Path, name: &str) -> Result<(), String> {
        let branch = project::BranchId::new();
        let Some(left) = self.leave_branch(path, NOT_SAVED) else {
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
        let created = project.create_branch(branch, name, &self.reg);
        *view = Arc::new(
            project
                .create_view(&self.reg)
                .expect("modules of an open project are registered"),
        );
        let opened = project.current_branch();
        self.enter_branch(path, left, opened);
        created.map_err(|e| e.to_string())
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
    pub(crate) fn leave_branch(&mut self, path: &Path, stays: &str) -> Option<project::BranchId> {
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
        let kinds = crate::workspaces::kinds();
        let shown = self.active_tab == home::ActiveTab::Document
            && self.tab().is_some_and(|tab| tab.path == path);
        let active = self
            .active_doc
            .map(|i| (self.tabs[i].path.clone(), self.tabs[i].home().1));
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
                cache.release_hosting(host.data, host.instance);
            }
            let kept = viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.saved_view())
                .or(tab.kept_view);
            let made = view
                .module_of(data)
                .and_then(|_| Tab::new(&kinds, path, &view, &cache, document, data));
            if let Some(mut made) = made {
                made.kept_view = kept;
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
            if let Some(tab) = Tab::new(&kinds, path, &view, &cache, document, data) {
                self.tabs.push(tab);
            }
        }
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
