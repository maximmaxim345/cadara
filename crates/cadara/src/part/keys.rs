//! Keys the part workspace takes and how Escape backs out of it.

use crate::part::design_panel::StepMessage;
use crate::part::inserts::InsertMessage;
use crate::part::params::DraftMessage;
use crate::part::sketch::SketchMessage;
use crate::part::sketch_patterns::PatternMessage;
use crate::part::{design_panel, parameters};
use crate::{home, App, Message};
use modeling_module::session_data::{Draft, SessionChange, SketchTool};
use modeling_workspace::viewport::state::ModelingViewportState;

impl App {
    /// Handles the keys the delete confirm, another tab or a focused panel takes, `None` for the rest.
    pub(crate) fn gate(&mut self, message: &Message) -> Option<iced::Task<Message>> {
        let confirming_delete = self.doc.part.confirm_delete_step.is_some()
            && self.active_tab == home::ActiveTab::Document;
        let pattern_open =
            self.doc.part.sketch_pattern.is_some() && self.active_tab == home::ActiveTab::Document;
        match message {
            // The pattern dialog takes the sketch dialog's keys and footer while it is open.
            Message::Confirm | Message::Step(StepMessage::AcceptStep) if pattern_open => {
                self.update_sketch_pattern(PatternMessage::Accept);
                Some(iced::Task::none())
            }
            Message::Step(StepMessage::CancelStep) | Message::Undo if pattern_open => {
                self.update_sketch_pattern(PatternMessage::Cancel);
                Some(iced::Task::none())
            }
            Message::Escape if pattern_open => {
                if let Some(field) = self.doc.part.sketch_pattern.as_ref().and_then(|e| e.field) {
                    self.update_sketch_pattern(PatternMessage::Activate(field));
                } else if !self.pattern_changed() {
                    self.update_sketch_pattern(PatternMessage::Cancel);
                }
                Some(iced::Task::none())
            }
            Message::Redo | Message::Draft(DraftMessage::AddStep(_)) if pattern_open => {
                Some(iced::Task::none())
            }
            // The delete confirm is modal: Enter confirms, Esc cancels, other keys wait.
            Message::Confirm if confirming_delete => {
                Some(self.update_tree(&StepMessage::ConfirmDeleteStep))
            }
            Message::Escape if confirming_delete => {
                Some(self.update_tree(&StepMessage::CancelDeleteStep))
            }
            Message::Draft(DraftMessage::AddStep(_))
            | Message::Insert(InsertMessage::MoveInsert)
            | Message::ToggleMeasure
            | Message::Sketch(
                SketchMessage::ToolKey(_)
                | SketchMessage::DeleteSelection
                | SketchMessage::ToggleConstruction
                | SketchMessage::ToggleShowConstraints,
            )
            | Message::DimensionKey
            | Message::Step(StepMessage::TreeKey(_))
            | Message::Undo
            | Message::Redo
            | Message::Section(_)
                if confirming_delete =>
            {
                Some(iced::Task::none())
            }
            // Sketch and step keys act on the document on screen only.
            Message::Draft(DraftMessage::AddStep(_))
            | Message::Section(_)
            | Message::Insert(InsertMessage::MoveInsert)
            | Message::ToggleMeasure
            | Message::Sketch(
                SketchMessage::ToolKey(_)
                | SketchMessage::DeleteSelection
                | SketchMessage::ToggleConstruction
                | SketchMessage::ToggleShowConstraints,
            )
            | Message::Confirm
            | Message::DimensionKey
                if self.active_tab != home::ActiveTab::Document =>
            {
                Some(iced::Task::none())
            }
            Message::Step(StepMessage::TreeKey(_))
                if !self.doc.part.tree_focused
                    || self.doc.part.renaming.is_some()
                    || self.doc.doc_rename.is_some()
                    || self.active_tab != home::ActiveTab::Document =>
            {
                Some(iced::Task::none())
            }
            Message::Confirm | Message::Sketch(SketchMessage::DeleteSelection)
                if self.doc.part.tree_focused
                    && self.doc.part.tree_selected.is_some()
                    && self.doc.part.insert_picker.is_none()
                    && self.session().active_sketch.is_none()
                    && self.draft().is_none() =>
            {
                let key = if matches!(message, Message::Confirm) {
                    design_panel::TreeKey::Edit
                } else {
                    design_panel::TreeKey::Delete
                };
                Some(self.update_tree(&StepMessage::TreeKey(key)))
            }
            Message::Step(StepMessage::TreeKey(design_panel::TreeKey::Rename))
                if self.doc.part.params.selected.is_some() =>
            {
                let name = self.doc.part.params.selected.clone().unwrap_or_default();
                Some(self.update_parameters(parameters::ParamMessage::Edit(name)))
            }
            _ => None,
        }
    }

    /// Enter: commits the typed dimension, converts the ruler, inserts the picked document, else accepts the sketch.
    pub(crate) fn confirm(&mut self) -> iced::Task<Message> {
        if self.doc.part.dimension_edit.is_some() {
            self.commit_ruler(true);
        } else if self.ruler().is_some() {
            return self.convert_ruler();
        } else if self
            .doc
            .part
            .calibration
            .as_ref()
            .is_some_and(|c| c.distance.is_some())
        {
            self.apply_calibration();
        } else if self.doc.part.insert_picker.is_some() {
            if let Some((source, target)) = self
                .doc
                .part
                .insert_picker
                .as_ref()
                .and_then(|p| p.selected.clone())
            {
                self.update_inserts(&InsertMessage::PickInsertSource(source, target));
            }
        } else {
            let sketching = self
                .session()
                .active_sketch
                .is_some_and(|id| self.drafting(id));
            if sketching && self.doc.part.plane_pick.is_none() && self.offset_error().is_none() {
                self.accept_draft();
            }
        }
        iced::Task::none()
    }

    /// D: converts the ruler, else arms the Dimension constraint, ignored while a dimension is typed.
    pub(crate) fn dimension_key(&mut self) -> iced::Task<Message> {
        if self.doc.part.dimension_edit.is_none() {
            if self.ruler().is_some() {
                return self.convert_ruler();
            }
            self.press_constraint(modeling_module::session_data::ConstraintKind::Dimension);
        }
        iced::Task::none()
    }

    /// Escape backs out one level per press: the Export dialog or Measure
    /// panel closes (its picks first), a drawing tool ends, then selections
    /// clear, then an active pick field stops, then an unchanged draft or the
    /// open dialog closes. Only Cancel discards a changed draft.
    pub(crate) fn escape(&mut self) {
        if self.export.take().is_some() || self.doc.part.insert_picker.take().is_some() {
            return;
        }
        if self.doc.part.measure.is_some() {
            self.escape_measure();
            return;
        }
        if self.doc.part.calibration.is_some() {
            self.end_calibration();
            return;
        }
        if self.drop_ruler_edit() {
            return;
        }
        if self.doc.part.plane_pick.is_some() {
            self.leave_plane_pick();
            return;
        }
        if self.clear_constraint_picks() {
            return;
        }
        let session = self.session();
        let sketching = session.active_sketch.is_some();
        if sketching && session.active_tool != SketchTool::Select {
            self.commit_session(SessionChange::SetTool(SketchTool::Select));
            return;
        }
        let drafting = session.draft.is_some();
        let changed = session.draft.as_ref().is_some_and(Draft::has_changes);
        // The picks of an active field or a dialog are the draft's inputs, not a selection.
        let model_picks = !drafting && self.doc.part.active_field.is_none();
        let has_selection = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| {
                (sketching && !s.sketch_selection.is_empty())
                    || (model_picks
                        && (!s.selected.is_empty()
                            || s.selected_part.is_some()
                            || s.selected_sketch.is_some()
                            || !s.picked_regions.is_empty()))
            });
        if has_selection
            || self.doc.part.selected_constraint.is_some()
            || self.doc.part.body_selected.is_some()
        {
            if model_picks {
                self.release_fields();
            }
            self.doc.part.body_selected = None;
            self.doc
                .viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.sketch_selection.clear();
                });
            self.doc.part.selected_constraint = None;
            return;
        }
        if self.doc.part.active_field.is_some() {
            self.deactivate_field();
        } else if drafting {
            if !changed {
                self.cancel_draft();
            }
        } else {
            self.doc.part.pending_step = None;
            self.doc.part.selected_step = None;
        }
    }
}
