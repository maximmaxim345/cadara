//! Work after every message: polls background work and lets the workspace catch up.

use crate::workspaces::WorkspaceState;
use crate::{ui, App, Message};

impl App {
    /// Polls background work, then lets the workspace on screen catch up.
    pub(crate) fn refresh(&mut self) -> iced::Task<Message> {
        self.poll_autosave();
        self.poll_thumbnails();
        self.close_stale_submenu();
        self.expand_hovered_folder();
        self.close_vanished_tabs();
        // The workspace on screen retains the cache itself, between its syncs.
        let Some(task) = self.with_workspace(WorkspaceState::refresh) else {
            self.model_cache.retain(&self.project_view);
            return iced::Task::none();
        };
        self.sync_retained_images();
        task.map(Message::Workspace)
    }

    /// Something waits for time to pass: an autosave, a menu or folder delay, or browser storage.
    pub(crate) fn waits_on_time(&self) -> bool {
        self.autosave
            .as_ref()
            .is_some_and(ui::files::Autosave::pending)
            || self
                .open_projects
                .iter()
                .any(|open| open.autosave.pending())
            || !self.loading_attachments.is_empty()
            || ui::storage::busy()
            || self
                .home
                .menu
                .as_ref()
                .is_some_and(|m| m.submenu_closes.is_some())
            || self
                .home
                .drag
                .as_ref()
                .is_some_and(|d| d.moved && d.over.is_some())
    }
}
