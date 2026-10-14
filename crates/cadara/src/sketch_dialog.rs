//! The Sketch dialog: plane, offset, how defined the sketch is, and Cancel or Accept.

use crate::design_panel::StepMessage;
use crate::numbers::{Field, Input, Unit};
use crate::sketch::SketchMessage;
use crate::sketch_plane::PlanePick;
use crate::{App, Message};
use modeling_module::operation::sketch::{Sketch, SketchChange, SketchPlane};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::ModelingOperation;
use modeling_workspace::viewport::state::ModelingViewportState;
use sketch_solver::{ConstraintState, SolveStatus};

impl App {
    pub(crate) fn sketch_dialog<'a>(
        &'a self,
        step: uuid::Uuid,
        sketch: &Sketch,
    ) -> iced::Element<'a, Message> {
        use iced::widget::column;

        let prompt = if self.doc.part.plane_pick.is_some() {
            Some(icara::prompt_line(
                "Pick a plane or a flat face in the view.",
                false,
            ))
        } else {
            self.constraint_prompt(sketch)
                .map(|(prompt, blink)| icara::prompt_line(prompt, blink))
        };
        let gap = if prompt.is_some() { 8.0 } else { 0.0 };
        let mut body = column![self.plane_chip(&sketch.plane)].spacing(8);
        if let Some(notice) = self.draft_notice() {
            body = body.push(crate::dialogs::notice_line(&notice));
        }
        let warnings = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.step_warnings)
            .unwrap_or_default();
        for warning in warnings.iter().filter(|w| w.step == step) {
            body = body.push(crate::dialogs::warning_line(warning));
        }
        let offset_error = self.offset_error();
        let origin_plane = matches!(
            sketch.plane,
            SketchPlane::World(_) | SketchPlane::Offset { .. }
        );
        if origin_plane && self.doc.part.plane_pick.is_none() {
            body = body.push(self.number_field(
                Field::SketchOffset,
                "Offset from plane",
                &self.doc.part.offset_input,
                Some(Message::Sketch(SketchMessage::CommitSketchOffset)),
                None,
            ));
        } else {
            body = body.push(icara::tooltip(
                icara::value_field(
                    "Offset from plane",
                    &self.doc.part.offset_input,
                    self.units().length.suffix(),
                ),
                "Offsets work on origin planes. Use a Datum plane for other offsets.",
            ));
        }
        if self.doc.part.plane_pick.is_none() && !sketch.entities.is_empty() {
            body = body.push(dof_line(sketch));
        }
        if self.doc.part.plane_pick.is_none() {
            body = body.push(icara::checkbox(
                "Show all constraints",
                self.part_session.show_constraints,
                |show| Message::Sketch(SketchMessage::ShowConstraints(show)),
            ));
            body = body.push(icara::checkbox(
                "Slice the model at the sketch plane",
                self.part_session.sketch_slice,
                |slice| Message::Sketch(SketchMessage::SketchSlice(slice)),
            ));
        }
        let accept = (self.doc.part.plane_pick != Some(PlanePick::First) && offset_error.is_none())
            .then_some(Message::Step(StepMessage::AcceptStep));
        body = body.push(icara::dialog_footer(
            ("Cancel", Some(Message::Step(StepMessage::CancelStep))),
            ("Accept", accept),
        ));
        // An always present prompt slot keeps the offset field's widget state when the prompt comes or goes.
        let body = column![
            iced::widget::container(prompt).padding(iced::Padding::default().bottom(gap)),
            body
        ];
        icara::panel(&self.doc.part.rename_draft, body)
            .style(icara::theme::panel_translucent_style)
            .width(crate::design_panel::DIALOG_WIDTH)
            .into()
    }

    pub(crate) fn offset_error(&self) -> Option<String> {
        self.evaluate_field(Field::SketchOffset, &self.doc.part.offset_input)
            .err()
    }

    /// The drafted sketch's offset as its field shows it untyped: its expression, else its value.
    fn offset_text(&self) -> Option<String> {
        let step = &self.draft()?.step;
        let ModelingOperation::Sketch(sketch) = &step.operation else {
            return None;
        };
        Some(
            step.expressions
                .iter()
                .find(|(input, _)| *input == Input::SketchOffset)
                .map_or_else(
                    || {
                        self.value_text(
                            Unit::Millimeter,
                            match sketch.plane {
                                SketchPlane::Offset { distance, .. } => distance,
                                _ => 0.0,
                            },
                        )
                    },
                    |(_, expression)| expression.text.clone(),
                ),
        )
    }

    /// Shows the drafted sketch's offset in the offset field.
    pub(crate) fn sync_offset_input(&mut self) {
        if let Some(text) = self.offset_text() {
            self.doc.part.offset_input = text;
        }
    }

    /// Moves an origin-plane sketch along its normal by the typed offset.
    pub(crate) fn commit_sketch_offset(&mut self) {
        if self.offset_text().as_ref() == Some(&self.doc.part.offset_input) {
            return;
        }
        let Some(distance) = self.parse_field(Field::SketchOffset, &self.doc.part.offset_input)
        else {
            return;
        };
        let Some(step) = self.draft().map(|d| d.step.clone()) else {
            return;
        };
        let ModelingOperation::Sketch(sketch) = &step.operation else {
            return;
        };
        let Some(plane) = sketch.plane.with_offset(distance) else {
            return;
        };
        let expression = self.typed_expression(&self.doc.part.offset_input);
        if plane == sketch.plane {
            self.type_draft_expression(None, step.id, Input::SketchOffset, expression);
        } else {
            self.edit_sketch(step.id, vec![SketchChange::SetPlane(plane)]);
            self.set_step_expression(step.id, Input::SketchOffset, expression);
        }
        self.sync_offset_input();
    }
}

/// How far the sketch is defined, in `SolidWorks` wording.
fn dof_line<'a>(sketch: &Sketch) -> iced::Element<'a, Message> {
    use iced::widget::text;
    let solved = solve_sketch(sketch, None);
    match (solved.status, solved.state) {
        (SolveStatus::Converged, Some(ConstraintState::UnderConstrained { dof })) => {
            icara::tooltip(
                text(format!("Under defined: {dof} free")).size(icara::theme::TEXT_SMALL),
                format!(
                "{dof} degrees of freedom left. Add dimensions or constraints to fix the sketch."
            ),
            )
        }
        (SolveStatus::Converged, Some(ConstraintState::FullyConstrained)) => {
            text("\u{2713} Fully defined")
                .size(icara::theme::TEXT_SMALL)
                .into()
        }
        _ => text("Over defined")
            .size(icara::theme::TEXT_SMALL)
            .color(icara::theme::DANGER)
            .into(),
    }
}
