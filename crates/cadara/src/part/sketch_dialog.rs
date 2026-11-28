//! The Sketch dialog: plane, offset, how defined the sketch is, and Cancel or Accept.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::constraint_tool::ConstraintMessage;
use crate::part::design_panel::StepMessage;
use crate::part::numbers::{Field, Input, Unit};
use crate::part::sketch::SketchMessage;
use crate::part::sketch_plane::PlanePick;

use modeling_module::operation::sketch::{Sketch, SketchChange};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::step_error::{SketchError, WalkError};
use modeling_workspace::viewport::ruler;
use modeling_workspace::viewport::state::ModelingViewportState;
use sketch_solver::{ConstraintState, SolveStatus};

impl PartWorkspace {
    pub(crate) fn sketch_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        step: uuid::Uuid,
        sketch: &Sketch,
    ) -> icara::Dialog<'a, Message> {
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
        let mut body = column![self.plane_chip(cx, &sketch.plane)].spacing(8);
        let offset_error = self.offset_error(cx);
        if self.plane_pick.is_none() {
            body = body.push(self.number_field(
                cx,
                Field::SketchOffset,
                "Offset",
                &self.offset_input,
                Some(Message::Sketch(SketchMessage::CommitSketchOffset)),
                None,
            ));
        }
        if self.plane_pick.is_none() && !sketch.entities.is_empty() {
            body = body.push(self.dof_line(sketch));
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
        // Always present prompt and status slots keep the offset field's widget state when they change.
        let body = column![
            iced::widget::container(prompt).padding(iced::Padding::default().bottom(gap)),
            Self::step(cx, step).map(|step| self.sketch_status(cx, &step, sketch)),
            body
        ];
        icara::Dialog::new(&self.rename_draft, body).footer(icara::dialog_footer(
            ("Cancel", Some(Message::Step(StepMessage::CancelStep))),
            ("Accept", accept),
        ))
    }

    /// The step's status block, naming the constraints that over define the sketch in place of its unsolved error.
    fn sketch_status(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
        sketch: &Sketch,
    ) -> iced::Element<'static, Message> {
        let conflicts = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.sketch_conflicts.clone());
        if conflicts.is_empty() {
            return self.step_status(cx, step);
        }
        let pills = conflicts.iter().map(|id| {
            let dimension = sketch
                .constraints
                .iter()
                .any(|(i, c)| i == id && ruler::of_stored(sketch, *id, c).is_some());
            let select = if dimension {
                ConstraintMessage::SelectDimension(*id)
            } else {
                ConstraintMessage::SelectConstraint(*id)
            };
            iced::widget::mouse_area(icara::alert_pill_button(
                Self::conflict_name(cx, step.id, sketch, *id),
                Some(Message::Constraint(select)),
            ))
            .on_enter(Message::Sketch(SketchMessage::HoverGlyph(Some(*id))))
            .on_exit(Message::Sketch(SketchMessage::HoverGlyph(None)))
            .into()
        });
        let conflict = icara::StatusLine::error(
            "These constraints over define the sketch. Remove or change one:",
        )
        .below(
            iced::widget::row(pills)
                .spacing(4)
                .wrap()
                .vertical_spacing(4),
        );
        let lines = self.status_lines(cx, step, |error| {
            matches!(
                error,
                WalkError::Sketch(SketchError::Unsolved | SketchError::ProjectionsUnsolved)
            )
        });
        icara::status_block(std::iter::once(conflict).chain(lines))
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
                    || Self::value_text(cx, Unit::Millimeter, sketch.plane.offset()),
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

    /// Moves the sketch along its plane's normal by the typed offset.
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
        let plane = sketch.plane.with_offset(distance);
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

pub type SolvedState = Option<(Sketch, SolveStatus, Option<ConstraintState>)>;

impl PartWorkspace {
    /// How far the sketch is defined, solving it again only once it changed.
    fn dof_line<'a>(&self, sketch: &Sketch) -> iced::Element<'a, Message> {
        let mut solved = self.solved_sketch.borrow_mut();
        let (status, state) = match &*solved {
            Some((shown, status, state)) if shown == sketch => (*status, *state),
            _ => {
                let fresh = solve_sketch(sketch, None);
                *solved = Some((sketch.clone(), fresh.status, fresh.state));
                (fresh.status, fresh.state)
            }
        };
        dof_line(status, state)
    }
}

fn dof_line<'a>(status: SolveStatus, state: Option<ConstraintState>) -> iced::Element<'a, Message> {
    use iced::widget::text;
    match (status, state) {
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
