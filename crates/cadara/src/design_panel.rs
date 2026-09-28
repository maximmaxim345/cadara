//! The design tree panel and its rollback bar.

use crate::ui;
use crate::{step_glyph, step_kind};
use crate::{App, Message, StepKind};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::{Rollback, SessionChange};
use modeling_workspace::viewport::state::ModelingViewportState;

impl App {
    /// Rollback-bar drag lifecycle: press the handle, hover rows to move
    /// the bar live, release anywhere to drop it.
    pub(crate) fn update_rollback(&mut self, message: &Message) {
        match message {
            Message::RollbackDragStart => self.dragging_rollback = true,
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

    pub(crate) fn update_tree(&mut self, message: &Message) {
        match message {
            Message::SelectStep(id) => {
                // Selecting another step ends a pick aimed at the old one.
                if self.edge_pick_for.is_some_and(|p| p != *id)
                    || self.region_pick_for.is_some_and(|p| p != *id)
                {
                    self.finish_pick();
                }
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
                    // A pick aimed at the deleted step dies with it.
                    if self.edge_pick_for == Some(id) || self.region_pick_for == Some(id) {
                        self.cancel_pick();
                    }
                    // Deleting the sketch being edited also leaves sketch mode.
                    if self.session().active_sketch == Some(id) {
                        self.commit(|data, cb| {
                            data.apply_session(SessionChange::LeaveSketch, cb);
                        });
                    }
                    self.commit_tx(ModelingTransaction::Delete(
                        modeling_module::persistent_data::Delete { id },
                    ));
                }
            }
            Message::Escape => self.escape(),
            // Accept keeps the step and closes its dialog. Cancel deletes a
            // still-pending step, otherwise it just closes.
            Message::AcceptStep => {
                if self.region_pick_for.is_some() || self.edge_pick_for.is_some() {
                    self.finish_pick();
                }
                self.pending_step = None;
                self.selected_step = None;
            }
            Message::CancelStep => {
                self.cancel_pick();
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
        let rollback = self.session().rollback;
        let dragging = self.dragging_rollback;
        let mut list = column![].spacing(3);
        if self.steps().is_empty() {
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
        for step in self.steps() {
            let selected = Some(step.id) == self.selected_step;
            let warn = step_errors.iter().any(|e| e.step == step.id);
            list = list.push(rollback_hover_target(
                dragging,
                self.step_row(&step, selected, warn, past_bar),
                Rollback::After(step.id),
            ));
            if rollback == Rollback::After(step.id) {
                list = list.push(rollback_marker());
                past_bar = true;
            }
            if selected {
                list = list.push(Self::step_controls(&step));
                list = list.push(
                    text_input("name", &self.rename_draft)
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
                step.name,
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
