//! The design tree panel and its rollback bar.

use crate::ui;
use crate::{step_glyph, step_kind};
use crate::{App, Message, StepKind};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::{DraftOrigin, Rollback, SessionChange};
use modeling_workspace::viewport::state::ModelingViewportState;

impl App {
    /// Rollback-bar drag lifecycle: press the handle, hover rows to move
    /// the bar live, release anywhere to drop it.
    pub(crate) fn update_rollback(&mut self, message: &Message) {
        match message {
            Message::RollbackDragStart => self.dragging_rollback = self.draft().is_none(),
            Message::RollbackDragEnd => self.dragging_rollback = false,
            Message::RollbackHover(rollback)
                if self.dragging_rollback && self.session().rollback != *rollback =>
            {
                let rollback = *rollback;
                self.commit(|data, cb| {
                    data.apply_session(SessionChange::SetRollback(rollback), cb);
                });
            }
            _ => {}
        }
    }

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
            self.selected_step = Some(id);
            &Message::DeleteStep
        } else {
            message
        };
        if confirmed.is_none() && self.refuses_restructure(message) {
            return;
        }
        let mut draft = self.draft();
        let restructure = matches!(
            message,
            Message::MoveStepUp | Message::MoveStepDown | Message::DeleteStep
        );
        // Moving or deleting an edited step drops the edit first.
        if let Some(edited) = draft
            .as_ref()
            .filter(|d| restructure && matches!(d.origin, DraftOrigin::Edit { .. }))
            .map(|d| d.step.id)
        {
            self.cancel_draft();
            self.selected_step = Some(edited);
            draft = None;
        }
        // The open dialog keeps the tree fixed until accepted or cancelled.
        if draft.is_some() && (restructure || matches!(message, Message::SelectStep(_))) {
            return;
        }
        match message {
            Message::SelectStep(id) => {
                self.insert_picker = false;
                self.reorder_notice = None;
                if self.selected_step != Some(*id) {
                    self.value_input.clear();
                }
                self.selected_step = Some(*id);
                self.rename_draft = self
                    .steps()
                    .iter()
                    .find(|s| s.id == *id)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                if let Some(step) = self
                    .steps()
                    .into_iter()
                    .find(|s| s.id == *id && crate::draft::opens_on_select(&s.operation))
                {
                    self.open_edit_draft(step);
                }
            }
            Message::MoveStepUp | Message::MoveStepDown => {
                let steps = self.steps();
                let Some(index) = steps.iter().position(|s| Some(s.id) == self.selected_step)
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
                if let Some(id) = self.selected_step.take() {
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
            Message::AcceptStep if draft.is_some() => self.accept_draft(),
            Message::CancelStep if draft.is_some() => self.cancel_draft(),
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

    /// Refuses moving a joint above its insert and asks before deleting an insert joints use.
    fn refuses_restructure(&mut self, message: &Message) -> bool {
        let steps = self.steps();
        let Some(index) = steps.iter().position(|s| Some(s.id) == self.selected_step) else {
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
        } else if let Some(id) = self.selected_step {
            self.commit_tx(ModelingTransaction::Rename(
                modeling_module::persistent_data::Rename {
                    id,
                    new_name: self.rename_draft.clone(),
                },
            ));
        }
    }

    pub(crate) fn design_panel(&self) -> iced::Element<'_, Message> {
        use iced::widget::{row, scrollable};

        // Timeline rail beside the steps, per the mockups.
        let body = scrollable(
            iced::widget::mouse_area(
                row![
                    iced::widget::rule::vertical(2),
                    self.tree_rows().width(iced::Length::Fill)
                ]
                .spacing(6),
            )
            .on_release(Message::RollbackDragEnd),
        )
        .width(iced::Length::Fill);
        icara::collapsible_panel(
            "Design",
            self.design_collapsed,
            Message::ToggleDesignPanel,
            body,
        )
        .width(250)
        .into()
    }

    /// Step entries with the rollback bar woven between them. Steps past
    /// the bar are not built: their rows render inert and greyed.
    pub(crate) fn tree_rows(&self) -> iced::widget::Column<'_, Message> {
        use iced::widget::{column, text, text_input};

        let step_errors = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.step_errors)
            .unwrap_or_default();
        let session = self.session();
        // An open dialog builds up to its step, so the bar shows there.
        let rollback = session
            .draft
            .as_ref()
            .map_or(session.rollback, |d| Rollback::After(d.step.id));
        let dragging = self.dragging_rollback;
        let mut steps = self.steps();
        if let Some(draft) = &session.draft {
            draft.splice_into(&mut steps);
        }
        let new_draft = session
            .draft
            .as_ref()
            .filter(|d| matches!(d.origin, DraftOrigin::New { .. }))
            .map(|d| d.step.id);
        let mut list = column![].spacing(3);
        if steps.is_empty() {
            return list.push(text("No steps yet").size(13));
        }
        list = list.push(rollback_hover_target(
            dragging,
            text("\u{25cf}").size(9).into(),
            Rollback::Start,
        ));
        let mut past_bar = rollback == Rollback::Start;
        if past_bar {
            list = list.push(rollback_marker());
        }
        for step in steps {
            let selected = Some(step.id) == self.selected_step;
            let warn = step_errors.iter().any(|e| e.step == step.id);
            let row = if new_draft == Some(step.id) {
                icara::pending_entry(format!(
                    "{} {}",
                    step_glyph(step_kind(&step.operation)),
                    self.step_title(&step)
                ))
                .width(iced::Length::Fill)
                .into()
            } else {
                self.step_row(&step, selected, warn, past_bar)
            };
            list = list.push(rollback_hover_target(
                dragging,
                row,
                Rollback::After(step.id),
            ));
            if rollback == Rollback::After(step.id) {
                list = list.push(rollback_marker());
                past_bar = true;
            }
            if selected && new_draft.is_none() {
                list = list.push(Self::step_controls(&step));
                if let Some(notice) = &self.reorder_notice {
                    list = list.push(
                        text(notice.clone())
                            .size(12)
                            .color(icara::theme::DISABLED_INK),
                    );
                }
                list = list.push(
                    text_input(&self.step_title(&step), &self.rename_draft)
                        .on_input(Message::RenameDraft)
                        .on_submit(Message::CommitRename)
                        .size(13),
                );
            }
        }
        if rollback == Rollback::End {
            list = list.push(rollback_marker());
        }
        list
    }

    /// One tree entry: glyph, name, error mark, and an eye for steps
    /// that can hide.
    pub(crate) fn step_row(
        &self,
        step: &modeling_module::persistent_data::Step,
        selected: bool,
        warn: bool,
        past_bar: bool,
    ) -> iced::Element<'_, Message> {
        use iced::widget::row;

        let kind = step_kind(&step.operation);
        let entry = icara::tool_button(
            format!(
                "{} {}{}",
                step_glyph(kind),
                self.step_title(step),
                if warn { " !" } else { "" }
            ),
            selected,
            (!past_bar).then_some(Message::SelectStep(step.id)),
        )
        .width(iced::Length::Fill);
        if matches!(kind, StepKind::Sketch | StepKind::Datum) {
            let hidden = self.session().hidden_steps.contains(&step.id);
            row![
                entry,
                icara::icon_button(
                    if hidden { "\u{2298}" } else { "\u{2299}" },
                    (!past_bar).then_some(Message::ToggleStepVisibility(step.id)),
                ),
            ]
            .spacing(2)
            .align_y(iced::Alignment::Center)
            .into()
        } else {
            entry.into()
        }
    }

    /// Reorder, delete, and edit controls under the selected entry.
    pub(crate) fn step_controls<'a>(
        step: &modeling_module::persistent_data::Step,
    ) -> iced::Element<'a, Message> {
        use iced::widget::row;

        let mut controls = row![
            icara::pill_button("up", Some(Message::MoveStepUp)),
            icara::pill_button("down", Some(Message::MoveStepDown)),
            icara::pill_button("x", Some(Message::DeleteStep)),
        ]
        .spacing(3);
        if matches!(
            step.operation,
            modeling_module::operation::ModelingOperation::Sketch(_)
        ) {
            controls = controls.push(icara::pill_button(
                "Edit sketch",
                Some(Message::EnterSketch(step.id)),
            ));
        }
        controls.into()
    }
}

/// Rollback marker row: the rail arrow plus the six-dot drag handle.
pub fn rollback_marker<'a>() -> iced::Element<'a, Message> {
    iced::widget::row![
        iced::widget::text("\u{21b3}").size(15),
        iced::widget::space().width(iced::Length::Fill),
        iced::widget::mouse_area(iced::widget::text("\u{283f}").size(15))
            .on_press(Message::RollbackDragStart)
            .on_release(Message::RollbackDragEnd)
            .interaction(iced::mouse::Interaction::Grab),
    ]
    .spacing(4)
    .align_y(iced::Alignment::Center)
    .into()
}

/// While the handle drags, tree rows become drop targets that move the
/// bar live.
pub fn rollback_hover_target(
    dragging: bool,
    element: iced::Element<'_, Message>,
    at: Rollback,
) -> iced::Element<'_, Message> {
    if dragging {
        iced::widget::mouse_area(element)
            .on_enter(Message::RollbackHover(at))
            .into()
    } else {
        element
    }
}
