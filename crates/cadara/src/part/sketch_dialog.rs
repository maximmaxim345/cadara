//! The Sketch dialog: plane, offset, how defined the sketch is, and Cancel or Accept.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::design_panel::StepMessage;
use crate::part::numbers::{Field, Input, Unit};
use crate::part::sketch::SketchMessage;
use crate::part::sketch_plane::PlanePick;

use modeling_module::operation::sketch::{Sketch, SketchChange, SketchPlane};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::ModelingOperation;
use sketch_solver::{ConstraintState, SolveStatus};

impl PartWorkspace {
    pub(crate) fn sketch_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        step: uuid::Uuid,
        sketch: &Sketch,
    ) -> iced::Element<'a, Message> {
        use iced::widget::column;

        let prompt = if self.plane_pick.is_some() {
            Some(icara::prompt_line(
                "Pick a plane or a flat face in the view.",
                false,
            ))
        } else {
            self.constraint_prompt(cx, sketch)
                .map(|(prompt, blink)| icara::prompt_line(prompt, blink))
        };
        let gap = if prompt.is_some() { 8.0 } else { 0.0 };
        let held = (self.plane_pick != Some(PlanePick::First)).then_some(&sketch.plane);
        let mut body = column![column![
            self.plane_chip(cx, &sketch.plane),
            Self::origin_plane_buttons(held),
        ]
        .spacing(3)]
        .spacing(8);
        let offset_error = self.offset_error(cx);
        let origin_plane = matches!(
            sketch.plane,
            SketchPlane::World(_) | SketchPlane::Offset { .. }
        );
        if origin_plane && self.plane_pick.is_none() {
            body = body.push(self.number_field(
                cx,
                Field::SketchOffset,
                "Offset from plane",
                &self.offset_input,
                Some(Message::Sketch(SketchMessage::CommitSketchOffset)),
                None,
            ));
        } else {
            body = body.push(icara::tooltip(
                icara::value_field(
                    "Offset from plane",
                    &self.offset_input,
                    Self::units(cx).length.suffix(),
                ),
                "Offsets work on origin planes. Use a Datum plane for other offsets.",
            ));
        }
        if self.plane_pick.is_none() && !sketch.entities.is_empty() {
            body = body.push(dof_line(sketch));
        }
        if self.plane_pick.is_none() {
            body = body.push(icara::checkbox(
                "Show all constraints",
                cx.shared.show_constraints,
                |show| Message::Sketch(SketchMessage::ShowConstraints(show)),
            ));
            body = body.push(icara::checkbox(
                "Slice the model at the sketch plane",
                cx.shared.sketch_slice,
                |slice| Message::Sketch(SketchMessage::SketchSlice(slice)),
            ));
            #[cfg(target_arch = "wasm32")]
            let mac = crate::web::on_mac();
            #[cfg(not(target_arch = "wasm32"))]
            let mac = cfg!(target_os = "macos");
            let key = if mac { "Cmd" } else { "Ctrl" };
            body = body.push(icara::tooltip(
                icara::checkbox("Snap and add constraints", !cx.shared.snap_off, |snap| {
                    Message::Sketch(SketchMessage::Snap(snap))
                }),
                format!("Hold {key} to draw or drag one shape without snapping."),
            ));
        }
        let accept = (self.plane_pick != Some(PlanePick::First) && offset_error.is_none())
            .then_some(Message::Step(StepMessage::AcceptStep));
        body = body.push(icara::dialog_footer(
            ("Cancel", Some(Message::Step(StepMessage::CancelStep))),
            ("Accept", accept),
        ));
        // Always present prompt and status slots keep the offset field's widget state when they change.
        let body = column![
            iced::widget::container(prompt).padding(iced::Padding::default().bottom(gap)),
            Self::step(cx, step).map(|step| self.step_status(cx, &step)),
            body
        ];
        icara::panel(&self.rename_draft, body)
            .style(icara::theme::panel_translucent_style)
            .width(crate::DIALOG_WIDTH)
            .into()
    }

    pub(crate) fn offset_error(&self, cx: &ViewCx<'_>) -> Option<String> {
        self.evaluate_field(cx, Field::SketchOffset, &self.offset_input)
            .err()
    }

    /// The drafted sketch's offset as its field shows it untyped: its expression, else its value.
    fn offset_text(cx: &ViewCx<'_>) -> Option<String> {
        let step = &Self::draft(cx)?.step;
        let ModelingOperation::Sketch(sketch) = &step.operation else {
            return None;
        };
        Some(
            step.expressions
                .iter()
                .find(|(input, _)| *input == Input::SketchOffset)
                .map_or_else(
                    || {
                        Self::value_text(
                            cx,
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
    pub(crate) fn sync_offset_input(&mut self, cx: &ViewCx<'_>) {
        if let Some(text) = Self::offset_text(cx) {
            self.offset_input = text;
        }
    }

    /// Moves an origin-plane sketch along its normal by the typed offset.
    pub(crate) fn commit_sketch_offset(&mut self, cx: &mut Cx<'_>) {
        if Self::offset_text(&cx.read()).as_ref() == Some(&self.offset_input) {
            return;
        }
        let Some(distance) = self.parse_field(&cx.read(), Field::SketchOffset, &self.offset_input)
        else {
            return;
        };
        let Some(step) = Self::draft(&cx.read()).map(|d| d.step.clone()) else {
            return;
        };
        let ModelingOperation::Sketch(sketch) = &step.operation else {
            return;
        };
        let Some(plane) = sketch.plane.with_offset(distance) else {
            return;
        };
        let expression = Self::typed_expression(&cx.read(), &self.offset_input);
        if plane == sketch.plane {
            self.type_draft_expression(cx, None, step.id, Input::SketchOffset, expression);
        } else {
            Self::edit_sketch(cx, step.id, vec![SketchChange::SetPlane(plane)]);
            Self::set_step_expression(cx, step.id, Input::SketchOffset, expression);
        }
        self.sync_offset_input(&cx.read());
    }
}

/// The line of an under defined sketch with `dof` degrees of freedom.
pub fn not_fully_defined(dof: usize) -> String {
    format!("Not fully defined: {dof} free")
}

/// How far the sketch is defined.
fn dof_line<'a>(sketch: &Sketch) -> iced::Element<'a, Message> {
    use iced::widget::text;
    let solved = solve_sketch(sketch, None);
    match (solved.status, solved.state) {
        (SolveStatus::Converged, Some(ConstraintState::UnderConstrained { dof })) => {
            icara::tooltip(
                text(not_fully_defined(dof)).size(icara::theme::TEXT_SMALL),
                format!(
                    "The sketch can still move or resize in {dof} {}.\nAdd dimensions or \
                     constraints until it is fully defined.",
                    if dof == 1 { "way" } else { "ways" }
                ),
            )
        }
        (SolveStatus::Converged, Some(ConstraintState::FullyConstrained)) => iced::widget::row![
            icara::icon(icara::Icon::Check, 14.0, icara::theme::INK),
            text("Fully defined").size(icara::theme::TEXT_SMALL),
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center)
        .into(),
        _ => text("Over defined")
            .size(icara::theme::TEXT_SMALL)
            .color(icara::theme::DANGER)
            .into(),
    }
}
