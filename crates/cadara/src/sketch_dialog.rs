//! The Sketch dialog: plane, offset, how defined the sketch is, and Cancel or Accept.

use crate::sketch_plane::PlanePick;
use crate::{App, Message};
use modeling_module::operation::sketch::{Sketch, SketchChange, SketchPlane};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::ModelingOperation;
use sketch_solver::{ConstraintState, SolveStatus};

/// A number with up to two decimals, trailing zeros trimmed.
pub fn format_number(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    let text = format!("{rounded:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_string()
}

impl App {
    pub(crate) fn sketch_dialog<'a>(&'a self, sketch: &Sketch) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, text};

        let mut body = column![].spacing(8);
        if self.plane_pick.is_some() {
            body = body.push(icara::prompt_line(
                "Pick a plane or a flat face in the view.",
                false,
            ));
        } else if let Some((prompt, blink)) = self.constraint_prompt(sketch) {
            body = body.push(icara::prompt_line(prompt, blink));
        }
        body = body.push(
            row![
                text("Plane").size(12).width(iced::Length::Fill),
                self.plane_chip(&sketch.plane)
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        );
        let offset_error = self.offset_error();
        let origin_plane = matches!(
            sketch.plane,
            SketchPlane::World(_) | SketchPlane::Offset { .. }
        );
        let mut offset =
            icara::value_field("Offset from plane", &self.offset_input, "mm").error(offset_error);
        if origin_plane && self.plane_pick.is_none() {
            offset = offset
                .on_input(Message::SketchOffsetInput)
                .on_submit(Message::CommitSketchOffset);
            body = body.push(offset);
        } else {
            body = body.push(icara::with_tip(
                offset,
                "Offsets work on origin planes. Use a Datum plane for other offsets.",
            ));
        }
        if self.plane_pick.is_none() && !sketch.entities.is_empty() {
            body = body.push(dof_line(sketch));
        }
        if self.plane_pick.is_none() {
            body = body.push(icara::checkbox(
                "Show all constraints",
                self.show_constraints,
                Message::ShowConstraints,
            ));
        }
        let accept = (self.plane_pick != Some(PlanePick::First) && offset_error.is_none())
            .then_some(Message::AcceptStep);
        body = body.push(icara::dialog_footer(
            ("Cancel", Some(Message::CancelStep)),
            ("Accept", accept),
        ));
        icara::dialog(&self.rename_draft, body)
            .width(icara::DIALOG_WIDTH)
            .into()
    }

    pub(crate) fn offset_error(&self) -> Option<&'static str> {
        crate::dialogs::parse_length(&self.offset_input)
            .is_none()
            .then_some("Enter a length, like 5 or 5 mm.")
    }

    /// Shows the drafted sketch's offset in the offset field.
    pub(crate) fn sync_offset_input(&mut self) {
        if let Some(ModelingOperation::Sketch(sketch)) = self.draft().map(|d| &d.step.operation) {
            self.offset_input = format_number(match sketch.plane {
                SketchPlane::Offset { distance, .. } => distance,
                _ => 0.0,
            });
        }
    }

    /// Moves an origin-plane sketch along its normal by the typed offset.
    pub(crate) fn commit_sketch_offset(&mut self) {
        let Some(distance) = crate::dialogs::parse_length(&self.offset_input) else {
            return;
        };
        let Some((step_id, sketch)) = self.active_sketch().filter(|(id, _)| self.drafting(*id))
        else {
            return;
        };
        let base = match sketch.plane {
            SketchPlane::World(base) | SketchPlane::Offset { base, .. } => base,
            SketchPlane::Datum(_) | SketchPlane::Face { .. } => return,
        };
        let plane = if distance == 0.0 {
            SketchPlane::World(base)
        } else {
            SketchPlane::Offset { base, distance }
        };
        if plane != sketch.plane {
            self.edit_sketch(step_id, vec![SketchChange::SetPlane(plane)]);
        }
        self.offset_input = format_number(distance);
    }
}

/// How far the sketch is defined, in `SolidWorks` wording.
fn dof_line<'a>(sketch: &Sketch) -> iced::Element<'a, Message> {
    use iced::widget::text;
    let solved = solve_sketch(sketch, None);
    match (solved.status, solved.state) {
        (SolveStatus::Converged, Some(ConstraintState::UnderConstrained { dof })) => {
            icara::with_tip(
                text(format!("Under defined: {dof} free")).size(12),
                format!(
                    "{dof} degrees of freedom left. Add dimensions or constraints to fix the sketch."
                ),
            )
        }
        (SolveStatus::Converged, Some(ConstraintState::FullyConstrained)) => {
            text("\u{2713} Fully defined").size(12).into()
        }
        _ => text("Over defined")
            .size(12)
            .color(icara::theme::DANGER)
            .into(),
    }
}
