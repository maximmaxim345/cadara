//! Undo and redo of the document on screen.

use crate::part::selection::PickField;
use crate::{home, App};
use modeling_module::session_data::{SessionChange, SketchTool};
use std::sync::Arc;

/// Why Undo does nothing in a sketch without edits of its own.
pub const SKETCH_UNDO_TIP: &str =
    "Nothing to undo in this sketch. Finish it to undo earlier changes";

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
        if self.doc.doc_rename.is_none() {
            self.undo_redo(undo);
        }
    }

    /// Steps the change log one entry back or forward.
    pub(crate) fn undo_redo(&mut self, undo: bool) {
        if self.draft().is_some() {
            if undo && self.sketch_undo_empty() {
                self.notify(SKETCH_UNDO_TIP.into());
                return;
            }
            self.drop_ruler_edit();
            if self.armed_constraint().is_some() {
                self.commit_session(SessionChange::SetTool(SketchTool::Select));
            }
            let before = self.draft().map(|d| d.step.clone());
            self.commit_session(if undo {
                SessionChange::UndoDraft
            } else {
                SessionChange::RedoDraft
            });
            self.doc.part.draft_batch = None;
            let changed = self.draft().map(|d| &d.step) != before.as_ref();
            if changed
                && self.end_preview_hold()
                && !self
                    .doc
                    .part
                    .active_field
                    .is_some_and(PickField::picks_model)
            {
                self.commit_session(SessionChange::SetDraftPreview(true));
            }
            if let Some(name) = self.draft().map(|d| d.step.name.clone()) {
                self.doc.part.rename_draft = name;
            }
            self.load_numbers();
            self.sync_offset_input();
            if let Some(field) = self.doc.part.active_field {
                self.activate_field(field);
            }
            return;
        }
        let before = self.steps();
        if undo {
            self.project.undo_in(self.doc.data_uuid);
        } else {
            self.project.redo_in(self.doc.data_uuid);
        }
        self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
        self.close_vanished_tabs();
        self.carry_rollback_over(&before);
        // Undo can remove the sketch being edited: leave sketch mode
        // instead of editing a step that no longer exists.
        if let Some(active) = self.session().active_sketch {
            if !self.steps().iter().any(|s| s.id == active) {
                self.commit_session(SessionChange::LeaveSketch);
            }
        }
        // The selected step can vanish the same way, taking its dialog.
        if let Some(selected) = self.doc.part.selected_step {
            if !self.steps().iter().any(|s| s.id == selected) {
                self.doc.part.selected_step = None;
                self.doc.part.pending_step = None;
            }
        }
    }

    /// Whether the sketch being edited has no edits of its own to undo.
    pub(crate) fn sketch_undo_empty(&self) -> bool {
        self.session()
            .active_sketch
            .is_some_and(|id| self.drafting(id))
            && self.draft().is_some_and(|d| d.history.is_empty())
    }

    /// Keeps the steps the bar rolled back rolled back after the steps changed from `before`.
    pub(crate) fn carry_rollback_over(
        &mut self,
        before: &[modeling_module::persistent_data::Step],
    ) {
        let (rollback, removed) = self.session().carried_over(before, &self.steps());
        if rollback != self.session().rollback {
            self.commit_session(SessionChange::SetRollback(rollback));
        }
        if removed != self.session().removed_rolled_back {
            self.commit_session(SessionChange::SetRemovedRolledBack(removed));
        }
    }
}
