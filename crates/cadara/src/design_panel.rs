//! The Design panel: the step timeline with its cursor.

use crate::ui;
use crate::{step_glyph, step_kind};
use crate::{App, Message, StepKind};
use icara::{RailMark, RowState};
use modeling_module::operation::joint::JointKind;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, Step};
use modeling_module::session_data::{Rollback, SessionChange};
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

/// Gap between the left column and the window edge.
pub const COLUMN_MARGIN: f32 = 16.0;
/// Left edge of feature dialogs, right of the left column.
pub const DIALOG_LEFT: f32 = COLUMN_MARGIN + icara::SIDE_PANEL_WIDTH + 12.0;

/// Steps shown with an eye: reference geometry rather than bodies.
const fn has_eye(kind: StepKind) -> bool {
    matches!(kind, StepKind::Sketch | StepKind::Datum)
}

/// The timeline glyph of a step, per joint kind for joints.
const fn row_glyph(operation: &ModelingOperation) -> &'static str {
    match operation {
        ModelingOperation::Insert(_) => "\u{2295}",
        ModelingOperation::Joint(joint) => match joint.kind {
            JointKind::Rigid => "\u{229e}",
            JointKind::Revolute => "\u{27f2}",
            JointKind::Slider => "\u{21c6}",
        },
        operation => step_glyph(step_kind(operation)),
    }
}

impl App {
    #[allow(clippy::too_many_lines)]
    pub(crate) fn update_tree(&mut self, message: &Message) {
        let confirmed = match message {
            Message::ConfirmDeleteStep => self.confirm_delete_step.take(),
            Message::CancelDeleteStep => {
                self.confirm_delete_step = None;
                return;
            }
            _ => None,
        };
        let message = if let Some(id) = confirmed {
            self.tree_selected = Some(id);
            &Message::DeleteStep
        } else {
            message
        };
        if confirmed.is_none() && self.refuses_restructure(message) {
            return;
        }
        let drafting = self.draft().is_some();
        let restructure = matches!(
            message,
            Message::MoveStepUp | Message::MoveStepDown | Message::DeleteStep
        );
        // The open dialog keeps the tree fixed until accepted or cancelled.
        if drafting
            && (restructure
                || matches!(
                    message,
                    Message::SelectRow(_)
                        | Message::ClearRowSelection
                        | Message::EditStep(_)
                        | Message::CursorDrag(_)
                ))
        {
            return;
        }
        match message {
            Message::SelectRow(id) => {
                self.insert_picker = None;
                self.reorder_notice = None;
                self.tree_selected = Some(*id);
                self.rename_draft = self
                    .steps()
                    .iter()
                    .find(|s| s.id == *id)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
            }
            Message::ClearRowSelection => {
                self.reorder_notice = None;
                self.tree_selected = None;
            }
            Message::EditStep(id) => self.edit_step_from_tree(*id),
            Message::CursorDrag(gap) => {
                let steps = self.steps();
                let rollback = match *gap {
                    0 => Rollback::Start,
                    n if n >= steps.len() => Rollback::End,
                    n => Rollback::After(steps[n - 1].id),
                };
                if self.session().rollback != rollback {
                    self.commit_session(SessionChange::SetRollback(rollback));
                }
            }
            Message::MoveStepUp | Message::MoveStepDown => {
                let steps = self.steps();
                let Some(index) = steps.iter().position(|s| Some(s.id) == self.tree_selected)
                else {
                    return;
                };
                let target = if matches!(message, Message::MoveStepUp) {
                    ui::tree::reorder_up_target(&steps, index)
                } else {
                    ui::tree::reorder_down_target(&steps, index)
                };
                if let Some(before) = target {
                    self.commit_tx(ModelingTransaction::Reorder(
                        modeling_module::persistent_data::Reorder {
                            id: steps[index].id,
                            before,
                        },
                    ));
                }
            }
            Message::DeleteStep => {
                if let Some(id) = self.tree_selected.take() {
                    // Deleting the sketch being edited also leaves sketch mode.
                    if self.session().active_sketch == Some(id) {
                        self.commit(|data, cb| {
                            data.apply_session(SessionChange::LeaveSketch, cb);
                        });
                    }
                    let joints = self.joints_using(id);
                    self.commit(|data, cb| {
                        for id in std::iter::once(id).chain(joints) {
                            data.apply_persistent(
                                ModelingTransaction::Delete(
                                    modeling_module::persistent_data::Delete { id },
                                ),
                                cb,
                            );
                        }
                    });
                }
            }
            Message::Escape => self.escape(),
            Message::AcceptStep if drafting => self.accept_draft(),
            Message::CancelStep if drafting => self.cancel_draft(),
            // Without a draft, Accept keeps the step and closes its dialog. Cancel deletes a
            // still-pending step, otherwise it just closes.
            Message::AcceptStep => {
                self.pending_step = None;
                self.selected_step = None;
            }
            Message::CancelStep => {
                if self.pending_step.take() == self.selected_step {
                    if let Some(id) = self.selected_step.take() {
                        self.commit_tx(ModelingTransaction::Delete(
                            modeling_module::persistent_data::Delete { id },
                        ));
                    }
                }
                self.selected_step = None;
            }
            _ => {}
        }
    }

    /// Opens a step for editing: a sketch in sketch mode, other kinds in their draft dialog.
    fn edit_step_from_tree(&mut self, id: Uuid) {
        let Some(step) = self.steps().into_iter().find(|s| s.id == id) else {
            return;
        };
        self.insert_picker = None;
        self.tree_selected = Some(id);
        self.value_input.clear();
        if matches!(step.operation, ModelingOperation::Sketch(_)) {
            self.enter_sketch(id);
        } else {
            self.open_edit_draft(step);
        }
    }

    /// Refuses moving a joint above its insert and asks before deleting an insert joints use.
    fn refuses_restructure(&mut self, message: &Message) -> bool {
        let steps = self.steps();
        let Some(index) = steps.iter().position(|s| Some(s.id) == self.tree_selected) else {
            return false;
        };
        match message {
            Message::MoveStepUp | Message::MoveStepDown => {
                let up = matches!(message, Message::MoveStepUp);
                self.reorder_notice = self.joint_order_notice(&steps, index, up);
                self.reorder_notice.is_some()
            }
            Message::DeleteStep if !self.joints_using(steps[index].id).is_empty() => {
                self.confirm_delete_step = Some(steps[index].id);
                true
            }
            _ => false,
        }
    }

    /// Renames the selected step, or the open draft until it is accepted.
    pub(crate) fn commit_rename(&mut self) {
        if self.rename_draft.is_empty() {
            return;
        }
        if self.draft().is_some() {
            self.commit_session(SessionChange::RenameDraft(self.rename_draft.clone()));
        } else if let Some(id) = self.tree_selected {
            self.commit_tx(ModelingTransaction::Rename(
                modeling_module::persistent_data::Rename {
                    id,
                    new_name: self.rename_draft.clone(),
                },
            ));
        }
    }

    pub(crate) fn design_panel(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, scrollable, text};

        let mut body = column![scrollable(self.timeline()).width(iced::Length::Fill)];
        if let Some(step) = self
            .tree_selected
            .filter(|_| self.draft().is_none())
            .and_then(|id| self.steps().into_iter().find(|s| s.id == id))
        {
            body = body.push(Self::step_controls(&step));
            if let Some(notice) = &self.reorder_notice {
                body = body.push(
                    text(notice.clone())
                        .size(12)
                        .color(icara::theme::DISABLED_INK),
                );
            }
            body = body.push(
                iced::widget::text_input(&self.step_title(&step), &self.rename_draft)
                    .on_input(Message::RenameDraft)
                    .on_submit(Message::CommitRename)
                    .size(13),
            );
        }
        icara::collapsible_panel(
            "Design",
            self.design_collapsed,
            Message::ToggleDesignPanel,
            container(body.spacing(4)).max_height(self.design_max_height()),
        )
        .style(icara::theme::panel_translucent_style)
        .width(iced::Length::Fill)
        .into()
    }

    /// Design grows with its content up to 55% of the left column.
    fn design_max_height(&self) -> f32 {
        let column = self.viewport.bounds().height - crate::PANEL_TOP - COLUMN_MARGIN;
        (column * 0.55).max(120.0)
    }

    /// The steps on the rail, with the cursor between them or the open
    /// draft in its place.
    fn timeline(&self) -> iced::Element<'_, Message> {
        use iced::widget::{row, space, text};

        let session = self.session();
        let draft = session.draft.clone();
        let step_errors = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.step_errors)
            .unwrap_or_default();
        let mut steps = self.steps();
        if let Some(draft) = &draft {
            draft.splice_into(&mut steps);
        }
        let draft_index = draft
            .as_ref()
            .and_then(|d| steps.iter().position(|s| s.id == d.step.id));
        let cursor = match session.rollback {
            Rollback::Start => 0,
            Rollback::After(id) => steps
                .iter()
                .position(|s| s.id == id)
                .map_or(steps.len(), |i| i + 1),
            Rollback::End => steps.len(),
        };
        let cursor_row = || -> (iced::Element<'_, Message>, RailMark) {
            (
                row![space().width(iced::Length::Fill), text("\u{283f}").size(15)]
                    .height(24)
                    .padding(iced::Padding {
                        right: 8.0,
                        ..iced::Padding::ZERO
                    })
                    .align_y(iced::Alignment::Center)
                    .into(),
                RailMark::Cursor,
            )
        };
        let mut rows = Vec::with_capacity(steps.len() + 1);
        for (i, step) in steps.iter().enumerate() {
            if draft_index.is_none() && i == cursor {
                rows.push(cursor_row());
            }
            let mark = match draft_index {
                Some(d) if i == d => RailMark::Draft,
                Some(d) if i < d => RailMark::Active,
                None if i < cursor => RailMark::Active,
                _ => RailMark::RolledBack,
            };
            let error = step_errors
                .iter()
                .find(|e| e.step == step.id)
                .map(|e| e.message.clone());
            rows.push((self.step_row(step, mark, draft.is_some(), error), mark));
        }
        if steps.is_empty() {
            rows.push(cursor_row());
            rows.push((
                iced::widget::container(
                    text("Create a sketch to start")
                        .size(14)
                        .color(icara::theme::DISABLED_INK),
                )
                .padding([6, 6])
                .into(),
                RailMark::RolledBack,
            ));
        } else if draft_index.is_none() && cursor == steps.len() {
            rows.push(cursor_row());
        }
        let mut timeline = icara::timeline(rows);
        if draft.is_none() && !steps.is_empty() {
            timeline = timeline.on_cursor_drag(Message::CursorDrag);
        }
        let body = iced::widget::mouse_area(timeline).on_press(Message::ClearRowSelection);
        match draft {
            Some(draft) => icara::tooltip(
                body,
                format!("Finish or cancel {} first", self.step_title(&draft.step)),
            ),
            None => body.into(),
        }
    }

    /// One timeline row: glyph, name, and an eye for reference geometry.
    fn step_row(
        &self,
        step: &Step,
        mark: RailMark,
        drafting: bool,
        error: Option<String>,
    ) -> iced::Element<'_, Message> {
        let kind = step_kind(&step.operation);
        let state = match mark {
            RailMark::Draft => RowState::Draft,
            RailMark::RolledBack | RailMark::Cursor => RowState::RolledBack,
            RailMark::Active if drafting => RowState::Disabled,
            RailMark::Active => RowState::Normal,
        };
        let eye = (has_eye(kind) && mark != RailMark::Draft).then(|| {
            let hidden = self.session().hidden_steps.contains(&step.id);
            icara::eye_toggle(
                hidden,
                (mark == RailMark::Active).then_some(Message::ToggleStepVisibility(step.id)),
            )
        });
        let mut row = icara::tree_row(
            icara::RowIcon::Text(row_glyph(&step.operation)),
            self.step_title(step),
            eye,
            state,
            error.is_some(),
        )
        .selected(!drafting && self.tree_selected == Some(step.id));
        if !drafting {
            row = row
                .on_press(Message::SelectRow(step.id))
                .on_double_click(Message::EditStep(step.id));
        }
        match error {
            Some(error) => icara::tooltip(row, error),
            None => row.into(),
        }
    }

    /// Reorder, delete, and edit controls under the timeline.
    pub(crate) fn step_controls<'a>(step: &Step) -> iced::Element<'a, Message> {
        use iced::widget::row;

        let mut controls = row![
            icara::pill_button("up", Some(Message::MoveStepUp)),
            icara::pill_button("down", Some(Message::MoveStepDown)),
            icara::pill_button("x", Some(Message::DeleteStep)),
        ]
        .spacing(3);
        if matches!(step.operation, ModelingOperation::Sketch(_)) {
            controls = controls.push(icara::pill_button(
                "Edit sketch",
                Some(Message::EnterSketch(step.id)),
            ));
        }
        controls.into()
    }
}
