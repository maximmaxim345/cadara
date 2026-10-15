//! Undo and redo of the document on screen.

use crate::{home, App};

impl App {
    /// Undo or Redo of the project the Projects tab shows, else of the document on screen.
    pub(crate) fn route_undo_redo(&mut self, undo: bool) {
        if self.active_tab != home::ActiveTab::Document {
            if let Some(path) = self
                .home_view
                .project_path()
                .map(std::path::Path::to_path_buf)
            {
                self.undo_redo_project(&path, undo);
            }
            return;
        }
        // Undo belongs to the document title while it is being typed.
        if self.tab().is_some_and(|tab| tab.doc_rename.is_some()) {
            return;
        }
        self.with_workspace(|workspace, lend| workspace.undo(lend, !undo));
        self.close_vanished_tabs();
    }
}
