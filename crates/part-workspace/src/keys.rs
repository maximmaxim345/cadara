//! Keys the part workspace takes and how Escape backs out of it.

use crate::{Cx, Message, PartWorkspace};
use workspace::Read;
use workspace_kit::analysis::SectionEscape;
use workspace_kit::history::KEEPS_CHANGES;
use workspace_kit::ui::numbers::{starts_number, typed_character};

use crate::constraint_tool::ConstraintMessage;
use crate::design_panel::StepMessage;
use crate::flat_pattern::FlatMessage;
use crate::loft_sections::LoftMessage;
use crate::material_dialog::MaterialMessage;
use crate::numbers::NumberMessage;
use crate::params::DraftMessage;
use crate::parts_panel::PanelMessage;
use crate::row_selection::RowSelection;
use crate::sketch::SketchMessage;
use crate::sketch_fillets::FilletMessage;
use crate::sketch_patterns::PatternMessage;
use crate::sketch_polygons::PolygonMessage;
use crate::sketch_texts::TextMessage;
use crate::sketch_transforms::{TransformField, TransformMessage};
use crate::step_kind::StepKind;
use crate::suggestions::Suggest;
use crate::tool_fit::ToolFit;
use crate::toolbar::{step_key, CREATE_TOOLS};
use crate::{design_panel, parameters};
use modeling_module::body::PartId;
use modeling_module::operation::ModelingOperation;
use modeling_module::session_data::{ConstraintKind, Draft, SessionChange, SketchTool};
use modeling_workspace::viewport::state::ModelingViewportState;

/// Whether a tool or constraint pressed with `message` works on the sketch selection made before it.
///
/// Dimension starts anew, as the value field it closes just dimensioned that selection.
const fn reads_selection(message: &Message) -> bool {
    match message {
        Message::Constraint(ConstraintMessage::ConstraintButton(kind))
        | Message::Sketch(
            SketchMessage::ToolButton(SketchTool::Constrain(kind))
            | SketchMessage::SetTool(SketchTool::Constrain(kind)),
        ) => !matches!(kind, ConstraintKind::Dimension),
        Message::Sketch(SketchMessage::ToggleConstruction)
        | Message::Suggest(Suggest::Constrain(..))
        | Message::SketchPattern(PatternMessage::Open(_))
        | Message::SketchFillet(FilletMessage::Open(_))
        | Message::SketchTransform(TransformMessage::Open) => true,
        _ => false,
    }
}

impl PartWorkspace {
    /// Handles the keys the list of the Size field, the delete confirm, the pattern dialog or a focused panel takes, `None` for the rest.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn gate(
        &mut self,
        cx: &mut Cx<'_>,
        message: &Message,
    ) -> Option<iced::Task<Message>> {
        if self.export_takes(&cx.read(), message) {
            return Some(iced::Task::none());
        }
        if let Some(task) = self.size_list_key(cx, message) {
            return Some(task);
        }
        let confirming_delete = self.confirms_delete();
        if !confirming_delete && self.material_key(cx, message) {
            return Some(iced::Task::none());
        }
        let pattern_open = Self::pattern_draft(&cx.read()).is_some();
        let polygon_open = Self::polygon_draft(&cx.read()).is_some();
        let fillet_open = Self::fillet_draft(&cx.read()).is_some();
        if Self::transform_draft(&cx.read()).is_some() {
            if let Some(task) = self.transform_gate(cx, message) {
                return Some(task);
            }
        }
        if let Some(task) = self.gate_drawing(cx, message) {
            return Some(task);
        }
        if Self::sketch_dialog_open(&cx.read()) && arms_or_edits(message) {
            return Some(iced::Task::none());
        }
        let text_open = Self::text_draft(&cx.read()).is_some();
        match message {
            // The delete confirms are modal: Esc cancels, Enter confirms, other keys wait.
            Message::Confirm if self.confirm_delete_steps.is_some() => {
                Some(self.update_tree(cx, &StepMessage::ConfirmDeleteStep))
            }
            Message::Confirm if confirming_delete => {
                Some(self.update_parameters(cx, parameters::ParamMessage::ConfirmDelete))
            }
            Message::Confirm | Message::Step(StepMessage::AcceptStep) if text_open => {
                Some(self.update_sketch_text(cx, TextMessage::Accept))
            }
            Message::Step(StepMessage::CancelStep) if text_open => {
                Some(self.update_sketch_text(cx, TextMessage::Cancel))
            }
            // Letters typed beside the text field arm no tool.
            Message::Draft(DraftMessage::AddStep(_))
            | Message::DimensionKey
            | Message::Sketch(
                SketchMessage::ToolKey(_)
                | SketchMessage::DeleteSelection
                | SketchMessage::ToggleConstruction,
            ) if text_open => Some(iced::Task::none()),
            Message::Confirm | Message::Step(StepMessage::AcceptStep) if polygon_open => {
                self.update_sketch_polygon(cx, PolygonMessage::Accept);
                Some(iced::Task::none())
            }
            Message::Step(StepMessage::CancelStep) if polygon_open => {
                self.update_sketch_polygon(cx, PolygonMessage::Cancel);
                Some(iced::Task::none())
            }
            Message::Draft(DraftMessage::AddStep(_)) if polygon_open => Some(iced::Task::none()),
            Message::Confirm if fillet_open => Some(self.submit_fillet(cx)),
            Message::Step(StepMessage::AcceptStep) if fillet_open => {
                self.update_sketch_fillet(cx, FilletMessage::Accept);
                Some(iced::Task::none())
            }
            Message::Step(StepMessage::CancelStep) if fillet_open => {
                self.update_sketch_fillet(cx, FilletMessage::Cancel);
                Some(iced::Task::none())
            }
            Message::Draft(DraftMessage::AddStep(_)) if fillet_open => Some(iced::Task::none()),
            // The pattern dialog takes the sketch dialog's keys and footer while it is open.
            Message::Confirm | Message::Step(StepMessage::AcceptStep) if pattern_open => {
                self.update_sketch_pattern(cx, PatternMessage::Accept);
                Some(iced::Task::none())
            }
            Message::Step(StepMessage::CancelStep) if pattern_open => {
                self.update_sketch_pattern(cx, PatternMessage::Cancel);
                Some(iced::Task::none())
            }
            Message::Draft(DraftMessage::AddStep(_)) if pattern_open => Some(iced::Task::none()),
            Message::Draft(DraftMessage::AddStep(_))
            | Message::Sketch(
                SketchMessage::ToolKey(_)
                | SketchMessage::DeleteSelection
                | SketchMessage::ToggleConstruction
                | SketchMessage::ToggleShowConstraints,
            )
            | Message::DimensionKey
            | Message::StepKey(_)
            | Message::Step(StepMessage::TreeKey(_))
            | Message::Loft(LoftMessage::ShiftSelected(_))
            | Message::Analysis(
                workspace_kit::analysis::AnalysisMessage::Section(_)
                | workspace_kit::analysis::AnalysisMessage::ToggleMeasure,
            ) if confirming_delete => Some(iced::Task::none()),
            // A text field lets the arrow keys through.
            Message::Step(StepMessage::TreeKey(
                design_panel::TreeKey::Up | design_panel::TreeKey::Down,
            ))
            | Message::Loft(LoftMessage::ShiftSelected(_))
                if self.types_text() || self.params.confirm_delete.is_some() =>
            {
                Some(iced::Task::none())
            }
            Message::Step(StepMessage::TreeKey(
                key @ (design_panel::TreeKey::Up | design_panel::TreeKey::Down),
            )) if Self::lists_sections(&cx.read()) => {
                let later = *key == design_panel::TreeKey::Down;
                Some(self.step_section_row(&cx.read(), later))
            }
            Message::Step(StepMessage::TreeKey(design_panel::TreeKey::Rename))
                if !self.tree_focused && self.renaming.is_none() && self.views.selected() =>
            {
                Some(self.update_views(cx, workspace_kit::views::ViewsMessage::RenameSelected))
            }
            Message::Step(StepMessage::TreeKey(design_panel::TreeKey::Rename))
                if self.params.selected.is_some() && self.renaming.is_none() =>
            {
                let name = self.params.selected.clone().unwrap_or_default();
                Some(self.update_parameters(cx, parameters::ParamMessage::Edit(name)))
            }
            Message::Step(StepMessage::TreeKey(
                key @ (design_panel::TreeKey::Rename | design_panel::TreeKey::ToggleVisibility),
            )) if !self.tree_focused && self.renaming.is_none() => {
                Some(self.selected_part_key(cx, *key))
            }
            Message::Step(StepMessage::TreeKey(_))
                if !self.tree_focused || self.renaming.is_some() =>
            {
                Some(iced::Task::none())
            }
            Message::Confirm | Message::Sketch(SketchMessage::DeleteSelection)
                if self.tree_focused
                    && (!matches!(message, Message::Confirm)
                        || icara::focus::shown().is_none())
                    && !self.rows.ids(&Self::steps(&cx.read())).is_empty()
                    && Self::session(&cx.read()).active_sketch.is_none()
                    && Self::draft(&cx.read()).is_none() =>
            {
                // Enter and Delete on a row edit it, which History refuses.
                if cx.refuses(false) {
                    return Some(iced::Task::none());
                }
                let key = if matches!(message, Message::Confirm) {
                    design_panel::TreeKey::Edit
                } else {
                    design_panel::TreeKey::Delete
                };
                Some(self.update_tree(cx, &StepMessage::TreeKey(key)))
            }
            Message::Confirm | Message::Step(StepMessage::AcceptStep)
                if self.flat_pattern.is_some() =>
            {
                self.update_flat_pattern(cx, FlatMessage::Accept);
                Some(iced::Task::none())
            }
            Message::Step(StepMessage::CancelStep) if self.flat_pattern.is_some() => {
                self.update_flat_pattern(cx, FlatMessage::Cancel);
                Some(iced::Task::none())
            }
            _ => self.leave_value_field(cx, message),
        }
    }

    /// Whether a text field of the page is open, a name, a parameter or a number.
    const fn types_text(&self) -> bool {
        self.renaming.is_some()
            || self.params.edit.is_some()
            || self.number_edit.is_some()
            || self.focused_number.is_some()
    }

    /// Counts a tool or constraint pressed with `message`, in the toolbar, the gallery or the bar
    /// or by its key, as a click away from the open value field. Holding text it can't read the
    /// field keeps the keys and `message` ends here, `None` lets it go on.
    fn leave_value_field(
        &mut self,
        cx: &mut Cx<'_>,
        message: &Message,
    ) -> Option<iced::Task<Message>> {
        let presses_tool = matches!(
            message,
            Message::Sketch(
                SketchMessage::ToolButton(_)
                    | SketchMessage::ToolKey(_)
                    | SketchMessage::SetTool(_)
                    | SketchMessage::ToggleConstruction
                    | SketchMessage::Done,
            ) | Message::Constraint(ConstraintMessage::ConstraintButton(_))
                | Message::Suggest(Suggest::Constrain(..))
                | Message::Select
                | Message::Analysis(workspace_kit::analysis::AnalysisMessage::BoxSelect)
                | Message::SketchPattern(PatternMessage::Open(_))
                | Message::SketchFillet(FilletMessage::Open(_))
                | Message::SketchTransform(TransformMessage::Open)
        );
        if !presses_tool || self.dimension_edit.is_none() {
            return None;
        }
        let selection = Self::sketch_picks(&cx.read()).0;
        if !self.finish_dimension_edit(cx) {
            return Some(self.keep_dimension_keyboard());
        }
        if reads_selection(message) {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.tools.sketch_selection = selection;
                });
        }
        None
    }

    /// Enter, Accept and Cancel for the open Material dialog, `false` for the rest.
    fn material_key(&mut self, cx: &mut Cx<'_>, message: &Message) -> bool {
        let Some(dialog) = &self.material else {
            return false;
        };
        let deleting = dialog.deleting().is_some();
        let message = match message {
            Message::Confirm if deleting => MaterialMessage::ConfirmDelete,
            Message::Confirm if self.overlay_open(&cx.read()) => return true,
            Message::Confirm | Message::Step(StepMessage::AcceptStep) => MaterialMessage::Accept,
            Message::Step(StepMessage::CancelStep) => MaterialMessage::Cancel,
            _ => return false,
        };
        self.update_material(cx, message);
        true
    }

    /// The keys and buttons the open move dialog takes or holds back, `None` for the rest.
    fn transform_gate(
        &mut self,
        cx: &mut Cx<'_>,
        message: &Message,
    ) -> Option<iced::Task<Message>> {
        match message {
            Message::Confirm => return Some(self.submit_transform(cx)),
            Message::Step(StepMessage::AcceptStep) => {
                self.update_sketch_transform(cx, TransformMessage::Accept);
            }
            Message::Step(StepMessage::CancelStep) => {
                self.update_sketch_transform(cx, TransformMessage::Cancel);
            }
            Message::Draft(DraftMessage::AddStep(_)) => {}
            Message::DimensionKey
            | Message::Constraint(_)
            | Message::Sketch(
                SketchMessage::ToolKey(_)
                | SketchMessage::ToolButton(_)
                | SketchMessage::ConvertRuler
                | SketchMessage::DeleteLostProjections(_)
                | SketchMessage::DeleteSelection
                | SketchMessage::ToggleConstruction,
            ) => self.notify("Finish the move first.".into()),
            _ => return None,
        }
        Some(iced::Task::none())
    }

    /// Whether the question before deleting a step or a parameter shows.
    pub(crate) const fn confirms_delete(&self) -> bool {
        self.confirm_delete_steps.is_some() || self.params.confirm_delete.is_some()
    }

    /// F2 and H on the row selected in the Parts panel.
    fn selected_part_key(
        &mut self,
        cx: &mut Cx<'_>,
        key: design_panel::TreeKey,
    ) -> iced::Task<Message> {
        let Some(part) = self.body_selected.clone().map(PartId::Body) else {
            return iced::Task::none();
        };
        if key == design_panel::TreeKey::Rename {
            let target = design_panel::RenameTarget::Part(part);
            return self.update_tree(cx, &StepMessage::StartRename(target));
        }
        self.update_panels(cx, PanelMessage::TogglePartVisibility(part));
        iced::Task::none()
    }

    /// Typing in sketch mode that no value takes: says what to do.
    pub(crate) fn drop_sketch_typing(&mut self, cx: &crate::ViewCx<'_>) {
        let sketching = Self::session(cx)
            .active_sketch
            .is_some_and(|id| Self::drafting(cx, id));
        if !sketching
            || self.dimension_edit.is_some()
            || self.plane_pick.is_some()
            || self.calibration.is_some()
            || Self::pattern_draft(cx).is_some()
            || Self::polygon_draft(cx).is_some()
            || Self::fillet_draft(cx).is_some()
            || Self::transform_draft(cx).is_some()
            || Self::text_draft(cx).is_some()
            || self.open_drawing().is_some()
        {
            return;
        }
        let hint = if Self::ruler(cx).is_some() {
            "Press D to dimension the selection"
        } else if Self::armed_constraint(cx) == Some(ConstraintKind::Dimension) {
            "Pick what to dimension first"
        } else {
            "Press D, then pick what to dimension"
        };
        self.notify(hint.into());
    }

    /// Enter: commits the typed dimension, converts the ruler, else accepts the step dialog, never the sketch.
    pub(crate) fn confirm(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        // A value box that grew out of the view no longer takes the Enter that keeps its number.
        if self.number_edit.is_some() {
            return self.submit_number(cx);
        }
        if let Some(task) = self.place_drawn(&cx.read()) {
            return task;
        }
        let drew_line = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.tools.tool_state.chain_end().is_some());
        if Self::end_line_chain(&cx.read()) {
            if drew_line {
                self.hand_back_tool(cx, true);
            }
            return iced::Task::none();
        }
        if self.dimension_edit.is_some() {
            self.commit_ruler(cx, true);
        } else if Self::ruler(&cx.read()).is_some() {
            return self.convert_ruler(cx);
        } else if self
            .calibration
            .as_ref()
            .is_some_and(|c| c.distance.is_some())
        {
            self.apply_calibration(cx);
        } else if self.calibration.is_none()
            && Self::draft(&cx.read())
                .is_some_and(|d| !matches!(d.item.operation, ModelingOperation::Sketch(_)))
        {
            self.accept_draft(cx);
        }
        iced::Task::none()
    }

    /// The character of a key press that types a formula into a number instead of being a shortcut:
    /// any one while a number is typed into, a letter, `(` or `=` for the outlined number of a
    /// dialog, and for the size of a shape being drawn a letter only when it begins the name of
    /// a parameter.
    pub(crate) fn typed_into_number(
        &self,
        cx: &crate::ViewCx<'_>,
        key: &iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<String> {
        let text = typed_character(key, modifiers)?;
        // A digit keeps its own way, which also says what to do when nothing takes it.
        let takes =
            !starts_number(&text) && !icara::focus::covered() && self.number_takes(cx, &text);
        takes.then_some(text)
    }

    /// Whether a number on screen takes the character `text`, which isn't the start of a number.
    fn number_takes(&self, cx: &crate::ViewCx<'_>, text: &str) -> bool {
        if self.overlay_open(cx) || self.confirms_delete() || self.material.is_some() {
            return false;
        }
        if self.typing_formula() {
            return true;
        }
        if !icara::focus::starts_formula(text) {
            return false;
        }
        self.outlines_number(cx)
            || (Self::draws_sized(cx)
                && (matches!(text, "(" | "=")
                    || Self::scope_parameters(cx)
                        .iter()
                        .any(|p| p.name.to_lowercase().starts_with(&text.to_lowercase()))))
    }

    /// Tells the view whether F types into a number instead of framing the model.
    pub(crate) fn sync_fit_key(&self, cx: &crate::ViewCx<'_>) {
        let typed = self.number_takes(cx, "f");
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.fit_key_types = typed);
    }

    /// Whether a number a key opened for typing holds text, before or while its field has the focus.
    const fn typing_formula(&self) -> bool {
        self.number_edit.is_some()
            || self.pattern_edit.is_some()
            || self.fillet_typing.is_some()
            || self.transform_typing.is_some()
            || self.polygon_typing.is_some()
            || self.typing_draw_size()
    }

    /// Whether the open dialog shows a number outlined for typing.
    fn outlines_number(&self, cx: &crate::ViewCx<'_>) -> bool {
        self.typing_target(cx).is_some()
            || self.pattern_typing_target(cx).is_some()
            || Self::polygon_draft(cx).is_some()
            || Self::fillet_draft(cx).is_some()
            || Self::transform_draft(cx).is_some()
            || self
                .calibration
                .as_ref()
                .is_some_and(|c| c.distance.is_some())
    }

    /// Whether a menu, the pick list or the list of the Size field is open over the draft.
    pub(crate) fn overlay_open(&self, cx: &crate::ViewCx<'_>) -> bool {
        self.menu.is_some()
            || self.size_list.is_some()
            || cx
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .is_some_and(|s| s.tools.pick_list.is_some())
    }

    /// D: converts the ruler, else arms the Dimension constraint, ignored while a dimension is typed.
    pub(crate) fn dimension_key(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if self.dimension_edit.is_none() {
            if Self::ruler(&cx.read()).is_some() {
                return self.convert_ruler(cx);
            }
            self.press_constraint(cx, ConstraintKind::Dimension);
        }
        iced::Task::none()
    }

    /// Opens the step of `kind` like its button, or says what the document lacks for it.
    pub(crate) fn step_key(&mut self, cx: &mut Cx<'_>, kind: StepKind) -> iced::Task<Message> {
        let view = cx.read();
        if Self::draft(&view).is_some()
            || self.overlay_open(&view)
            || self.params.confirm_delete.is_some()
        {
            return iced::Task::none();
        }
        let lacks = self
            .tool_fits(&view)
            .into_iter()
            .find_map(|(tool, fit)| match fit {
                ToolFit::Invalid(why) if tool == kind => Some(why),
                _ => None,
            });
        if let Some(why) = lacks {
            self.notify(why.into());
            return iced::Task::none();
        }
        self.analysis.close_section_menu();
        self.handle(cx, Message::Draft(DraftMessage::AddStep(kind)))
    }

    /// Esc: the pick list, a box selection, the Export dialog, the Delete parameter question and a comment take it, then typing, a point or curve drag, the pattern dialog and the delete confirm, then it ends a parameter edit, Section, a menu or a rename, else [`Self::back_out`]. `false` when nothing took it.
    pub(crate) fn escape_key(&mut self, cx: &mut Cx<'_>) -> bool {
        if workspace_kit::pick_list::close(cx.viewport) || self.size_list.take().is_some() {
            return true;
        }
        if workspace_kit::box_select::cancel_box(cx.viewport)
            || (self.export.is_some() && self.analysis.close_view_menu())
            || crate::export::ExportDialog::escape(&mut self.export)
            || self.params.confirm_delete.take().is_some()
        {
            return true;
        }
        if self.escape_comment(&cx.read())
            || self.menu.take().is_some()
            || self.analysis.close_section_menu()
            || self.analysis.close_view_menu()
            || self.views.close_menu()
        {
            return true;
        }
        if self.number_edit.is_some()
            || self.pattern_edit.is_some()
            || self.fillet_typing.is_some()
            || self.transform_typing.is_some()
            || self.text_typing.is_some()
        {
            self.cancel_typing(cx);
            return true;
        }
        if self.cancel_draw_size(&cx.read()) {
            return true;
        }
        if self.cancel_value_drag(cx) || self.cancel_transform_drag(cx) {
            return true;
        }
        let cancelled = cx
            .viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::cancel_sketch_drag)
            .unwrap_or(false);
        if cancelled {
            return true;
        }
        if self.escape_drawing(cx) {
            return true;
        }
        if Self::fillet_draft(&cx.read()).is_some() {
            if self.fillet_picking && Self::fillet_holds_corners(&cx.read()) {
                self.update_sketch_fillet(cx, FilletMessage::Activate);
            } else if Self::fillet_changed(&cx.read()) {
                self.notify(KEEPS_CHANGES.into());
            } else {
                self.update_sketch_fillet(cx, FilletMessage::Cancel);
            }
        } else if Self::transform_draft(&cx.read()).is_some() {
            if self.transform_field == Some(TransformField::Center) {
                self.transform_field = Some(TransformField::Picks);
            } else if Self::transform_changed(&cx.read()) {
                self.notify(KEEPS_CHANGES.into());
            } else {
                self.update_sketch_transform(cx, TransformMessage::Cancel);
            }
        } else if Self::pattern_draft(&cx.read()).is_some() {
            if let Some(field) = self.pattern_field_filled(&cx.read()) {
                self.update_sketch_pattern(cx, PatternMessage::Activate(field));
            } else if Self::pattern_changed(&cx.read()) {
                self.notify(KEEPS_CHANGES.into());
            } else {
                self.update_sketch_pattern(cx, PatternMessage::Cancel);
            }
        } else if Self::text_draft(&cx.read()).is_some() {
            if Self::text_changed(&cx.read()) {
                self.notify(KEEPS_CHANGES.into());
            } else {
                self.cancel_text(cx);
            }
        } else if Self::polygon_draft(&cx.read()).is_some() {
            if Self::polygon_changed(&cx.read()) {
                self.notify(KEEPS_CHANGES.into());
            } else {
                self.update_sketch_polygon(cx, PolygonMessage::Cancel);
            }
        } else if self.confirm_delete_steps.is_some() {
            let _ = self.update_tree(cx, &StepMessage::CancelDeleteStep);
        } else if self.params.edit.is_some() {
            self.params.edit = None;
        } else if self.params.selected.is_some() {
            self.clear_parameter_selection();
        } else if !self.views.cancel_rename() {
            match self.analysis.escape_section(cx.viewport) {
                SectionEscape::KeptChanges => self.notify(KEEPS_CHANGES.into()),
                SectionEscape::BackedOut => {}
                SectionEscape::NotOpen => {
                    if self.renaming.take().is_none() && !self.escape_material(&cx.read()) {
                        return self.back_out(cx);
                    }
                }
            }
        }
        true
    }

    /// Escape backs out one level per press: the Measure
    /// panel closes (its picks first), the Interference panel closes (its
    /// selected row first), a running line chain ends, a drawing
    /// tool ends, then selections clear, then the free sketch geometry stops
    /// showing, then an active pick field stops, then an unchanged draft or
    /// the open dialog closes. Only Cancel
    /// discards a changed draft, which Esc says. `false` when there was none of them.
    #[allow(clippy::too_many_lines, reason = "one check per level")]
    pub(crate) fn back_out(&mut self, cx: &mut Cx<'_>) -> bool {
        if self.escape_flat_pattern(&cx.read()) {
            return true;
        }
        if self.analysis.escape_measure(cx.viewport) {
            if !self.analysis.measuring() {
                self.release_fields(&cx.read());
            }
            return true;
        }
        if self.interfering(&cx.read()) && self.analysis.escape_interference(cx.viewport) {
            return true;
        }
        if self.calibration.is_some() {
            self.end_calibration(&cx.read());
            return true;
        }
        if self.drop_ruler_edit(&cx.read()) {
            return true;
        }
        if self.plane_pick.is_some() {
            self.leave_plane_pick(cx);
            return true;
        }
        if Self::clear_constraint_picks(&cx.read()) {
            return true;
        }
        if Self::end_line_chain(&cx.read()) {
            return true;
        }
        let session = Self::session(&cx.read());
        let sketching = session.active_sketch.is_some();
        if sketching && session.active_tool != SketchTool::Select {
            Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
            return true;
        }
        if workspace_kit::box_select::end_box_next(cx.viewport) {
            return true;
        }
        let drafting = session.draft.is_some();
        let changed =
            session.draft.as_ref().is_some_and(Draft::has_changes) || self.new_file.is_some();
        if !drafting && self.picked_image.take().is_some() {
            return true;
        }
        // The picks of an active field or a dialog are the draft's inputs, not a selection.
        let model_picks = !drafting && self.active_field.is_none();
        let has_selection = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| {
                (sketching && !s.tools.sketch_selection.is_empty())
                    || (model_picks
                        && (!s.view.selected.is_empty()
                            || !s.view.selected_datums.is_empty()
                            || s.view.selected_sketch.is_some()
                            || (self.origin_planes && s.inbox.held_plane.is_some())
                            || !s.view.picked_regions.is_empty()
                            || !s.view.picked_curves.is_empty()))
            });
        let row_selected = model_picks
            && (self.rows.more() || !self.rows.ids(&Self::steps(&cx.read())).is_empty());
        if has_selection
            || row_selected
            || self.selected_constraint.is_some()
            || self.body_selected.is_some()
        {
            if model_picks {
                self.release_fields(&cx.read());
                self.rows = RowSelection::default();
            }
            self.body_selected = None;
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.tools.sketch_selection.clear();
                });
            self.selected_constraint = None;
            return true;
        }
        if sketching && Self::showing_free(&cx.read()) {
            Self::toggle_show_free(&cx.read());
            return true;
        }
        if self.active_field.is_some() {
            self.deactivate_field(cx);
        } else if changed {
            let chipped = matches!(
                Self::dialog_layout(&cx.read()).dialog,
                workspace::DialogPlace::Chip { .. }
            );
            self.notify(if chipped {
                format!(
                    "Open {} and press Cancel sketch to discard the changes",
                    self.rename_draft
                )
            } else {
                KEEPS_CHANGES.into()
            });
        } else if drafting {
            self.cancel_keeping(cx);
        } else {
            return self.selected_step.take().is_some();
        }
        true
    }
}

/// Whether `message` arms a tool of the sketch, changes the selected curves or works on a constraint.
const fn arms_or_edits(message: &Message) -> bool {
    match message {
        Message::Sketch(SketchMessage::SetTool(tool)) => !matches!(tool, SketchTool::Select),
        Message::Sketch(
            SketchMessage::ToolKey(_)
            | SketchMessage::ToolButton(_)
            | SketchMessage::ToggleConstruction
            | SketchMessage::DeleteSelection,
        )
        | Message::Constraint(_)
        | Message::DimensionKey => true,
        _ => false,
    }
}

/// The step whose tool the key `letter` opens, pressed with `shift` or without.
fn step_of(letter: &str, shift: bool) -> Option<StepKind> {
    CREATE_TOOLS.into_iter().map(|(_, kind)| kind).find(|kind| {
        step_key(*kind).is_some_and(|key| {
            let shifted = key.strip_prefix("Shift+");
            shifted.is_some() == shift && shifted.unwrap_or(key).eq_ignore_ascii_case(letter)
        })
    })
}

/// The part's message bound to a key press no widget captured, `sketching` while a sketch is open.
pub fn shortcut(
    key: &iced::keyboard::Key,
    modifiers: iced::keyboard::Modifiers,
    sketching: bool,
) -> Option<Message> {
    use iced::keyboard::{key::Named, Key};
    let primary = icara::modifiers::primary_held(modifiers);
    let plain = !primary && !modifiers.alt() && !modifiers.shift();
    if let Key::Character(c) = key.as_ref() {
        let step = step_of(c, modifiers.shift());
        if let Some(kind) = step.filter(|_| !primary && !modifiers.alt() && !sketching) {
            return Some(Message::StepKey(kind));
        }
    }
    match key.as_ref() {
        Key::Named(Named::Enter) => Some(Message::Confirm),
        Key::Named(Named::Tab) => icara::modifiers::tab_direction(modifiers)
            .map(|direction| Message::Number(NumberMessage::TabKey(direction))),
        Key::Character(c) if !primary && !modifiers.alt() && starts_number(c) => {
            Some(Message::Number(NumberMessage::TypeKey(c.to_string())))
        }
        Key::Character(c) if modifiers.shift() && !primary && c.eq_ignore_ascii_case("c") => {
            Some(Message::Sketch(SketchMessage::ToggleShowConstraints))
        }
        Key::Named(Named::Delete | Named::Backspace) if plain => {
            Some(Message::Sketch(SketchMessage::DeleteSelection))
        }
        _ if design_panel::tree_key(key, modifiers).is_some() => {
            design_panel::tree_key(key, modifiers)
                .map(|key| Message::Step(StepMessage::TreeKey(key)))
        }
        Key::Named(arrow @ (Named::ArrowUp | Named::ArrowDown))
            if modifiers.alt() && !primary && !modifiers.shift() =>
        {
            Some(Message::Loft(LoftMessage::ShiftSelected(
                arrow == Named::ArrowDown,
            )))
        }
        _ if workspace_kit::analysis::shortcut(key, modifiers).is_some() => {
            workspace_kit::analysis::shortcut(key, modifiers).map(Message::Analysis)
        }
        Key::Character(c) if plain => {
            let tool = match c.to_ascii_lowercase().as_str() {
                "l" => SketchTool::Line,
                "r" => SketchTool::Rectangle,
                "c" => SketchTool::Circle,
                "a" => SketchTool::Arc,
                "t" => SketchTool::Trim,
                "e" => SketchTool::Extend,
                "p" => SketchTool::Project,
                "n" => SketchTool::Point,
                "x" => return Some(Message::Sketch(SketchMessage::ToggleConstruction)),
                "d" => return Some(Message::DimensionKey),
                _ => return None,
            };
            Some(Message::Sketch(SketchMessage::ToolKey(tool)))
        }
        _ => None,
    }
}
