//! The Sketch dialog: plane, offset, how defined the sketch is, and Cancel or Finish.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::constraint_tool::ConstraintMessage;
use crate::design_panel::StepMessage;
use crate::numbers::{Field, Input, Unit};
use crate::params::DraftMessage;
use crate::sketch::SketchMessage;
use crate::sketch_plane::PlanePick;

use modeling_module::operation::sketch::{Point2D, Sketch, SketchChange, SketchPlane};
use modeling_module::operation::sketch_solve::{
    sketch_definition, solve_sketch, TOO_LARGE_TO_SOLVE,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::step_error::{SketchError, WalkError};
use modeling_workspace::viewport::ruler;
use modeling_workspace::viewport::sketch_mode::entity_strokes;
use modeling_workspace::viewport::sketch_overlay::FREEDOM_MARK_REACH;
use modeling_workspace::viewport::state::ModelingViewportState;
use sketch_solver::{ConstraintState, SolveStatus};

impl PartWorkspace {
    #[allow(clippy::too_many_lines)]
    pub(crate) fn sketch_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        step: uuid::Uuid,
        sketch: &Sketch,
    ) -> icara::Dialog<'a, Message> {
        use iced::widget::column;

        let prompt = if self.plane_pick.is_some() {
            let prompt = if self.drawing.is_some() {
                "Pick a plane or a flat face for the drawing."
            } else {
                "Pick a plane or a flat face in the view."
            };
            Some(icara::prompt_line(prompt, false))
        } else {
            self.constraint_prompt(cx, sketch)
                .map(|(prompt, blink)| icara::prompt_line(prompt, blink))
        };
        let chipped = cx.layout.chip.is_some();
        let open = self.open_sketch_note(cx);
        let (prompt, note) = if chipped {
            let open = open.map(|open| icara::prompt_line(open, false));
            (None, prompt.or(open))
        } else {
            (prompt, None)
        };
        let plane = column![self.plane_chip(cx, &sketch.plane)].spacing(3);
        let plane = plane.push(self.plane_pick.map(|pick| {
            Self::origin_plane_buttons(
                (pick == PlanePick::Change).then_some(&sketch.plane),
                DraftMessage::SetPlane,
            )
        }));
        let mut body = column![plane].spacing(8);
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
        if self.plane_pick.is_none() && !chipped {
            body = body.push(self.dof_line(sketch));
        }
        if self.plane_pick.is_none() {
            body = body.push(self.sketch_options(cx, sketch));
        }
        let accept = (self.plane_pick != Some(PlanePick::First)
            && offset_error.is_none()
            && !self.dimension_unreadable(cx))
        .then_some(Message::Step(StepMessage::AcceptStep));
        let step_id = step;
        let step = Self::step(cx, step);
        // An always present status slot keeps the offset field's widget state when it changes.
        let body = column![
            step.as_ref()
                .map(|step| self.sketch_status(cx, step, sketch)),
            body
        ];
        let cancel = Message::Step(StepMessage::CancelStep);
        let hint = self.number_hints(
            cx,
            [(
                Field::SketchOffset,
                "Offset",
                Some(self.offset_input.clone()),
            )],
        );
        if !chipped {
            // A floating dialog keeps the prompt's line while no tool prompts, so arming one moves no button.
            let floating = matches!(cx.layout.dialog, workspace::DialogPlace::Float { .. });
            let prompt: Option<iced::Element<'a, Message>> = match (prompt, open) {
                (Some(prompt), _) => Some(prompt.into()),
                (None, Some(open)) => Some(icara::status_block([icara::StatusLine::info(open)])),
                (None, None) => floating.then(|| icara::prompt_line("\u{a0}", false).into()),
            };
            let hint = match (prompt, hint) {
                (Some(prompt), Some(hint)) => Some(column![prompt, hint].spacing(4).into()),
                (prompt, hint) => prompt.or(hint),
            };
            return icara::Dialog::new(&self.rename_draft, body)
                .hint(hint)
                .hold(&step_id)
                .actions(("Cancel", Some(cancel)), ("Finish", accept));
        }
        let warning = offset_error.is_some()
            || step.as_ref().is_some_and(|step| {
                !Self::sketch_conflicts(cx).is_empty()
                    || !self.status_lines(cx, step, |_| false).is_empty()
            });
        let detail = (self.plane_pick != Some(PlanePick::First))
            .then(|| format!("on {}", Self::chip_plane_label(cx, &sketch.plane)));
        icara::Dialog::new(&self.rename_draft, body)
            .hint(hint)
            .chip(icara::DialogChip {
                icon: icara::Icon::Sketch,
                detail,
                warning,
                note: note.map(Into::into),
                discard: "Cancel sketch",
                on_discard: cancel,
            })
    }

    /// The checkboxes of the sketch dialog: what the sketch shows and whether drawing snaps.
    fn sketch_options<'a>(
        &self,
        cx: &ViewCx<'a>,
        sketch: &Sketch,
    ) -> iced::widget::Column<'a, Message> {
        let key = icara::modifiers::primary_name();
        iced::widget::column![
            self.show_free_box(cx, sketch),
            icara::checkbox("Show all constraints", cx.shared.show_constraints, |show| {
                Message::Sketch(SketchMessage::ShowConstraints(show))
            }),
            icara::checkbox(
                "Slice the model at the sketch plane",
                cx.shared.sketch_slice,
                |slice| Message::Sketch(SketchMessage::SketchSlice(slice)),
            ),
            icara::tooltip(
                icara::checkbox("Snap and add constraints", !cx.shared.snap_off, |snap| {
                    Message::Sketch(SketchMessage::Snap(snap))
                }),
                if icara::pointer::words_for_finger() {
                    "Zoom in to place a point beside a snap without turning this off.".to_owned()
                } else {
                    format!("Hold {key} to draw or drag one shape without snapping.")
                },
            ),
        ]
        .spacing(8)
    }

    /// The constraints that over define the drafted sketch.
    fn sketch_conflicts(cx: &ViewCx<'_>) -> Vec<uuid::Uuid> {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.outbox.sketch_conflicts.clone())
    }

    /// What the sketch sits on, short for its chip: `XY` for an origin plane.
    fn chip_plane_label(cx: &ViewCx<'_>, plane: &SketchPlane) -> String {
        match plane.base() {
            SketchPlane::World(plane) => format!("{plane:?}"),
            base => Self::sketch_plane_label(cx, base),
        }
    }

    /// The step's status block, naming the constraints that over define the sketch in place of its unsolved error.
    fn sketch_status(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
        sketch: &Sketch,
    ) -> iced::Element<'static, Message> {
        let conflicts = Self::sketch_conflicts(cx);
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
            .on_enter(Message::Sketch(SketchMessage::HoverGlyph(*id)))
            .on_exit(Message::Sketch(SketchMessage::LeaveGlyph(*id)))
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
                WalkError::Sketch(
                    SketchError::Unsolved
                        | SketchError::ProjectionsUnsolved
                        | SketchError::MergeContradicts
                )
            )
        });
        icara::status_block(
            std::iter::once(conflict)
                .chain(lines)
                .chain(self.note_lines(cx, step)),
        )
    }

    pub(crate) fn offset_error(&self, cx: &ViewCx<'_>) -> Option<String> {
        self.evaluate_field(cx, Field::SketchOffset, &self.offset_input)
            .err()
    }

    /// The drafted sketch's offset as its field shows it untyped: its expression, else its value.
    pub(crate) fn offset_text(cx: &ViewCx<'_>) -> Option<String> {
        let step = &Self::draft(cx)?.item;
        let ModelingOperation::Sketch(sketch) = &step.operation else {
            return None;
        };
        Some(
            step.expressions
                .iter()
                .find(|(input, _)| *input == Input::SketchOffset)
                .map_or_else(
                    || Self::value_text(cx, Unit::Millimeter, sketch.plane.offset()),
                    |(_, expression)| Self::formula_text(cx, expression, Unit::Millimeter),
                ),
        )
    }

    /// Shows the drafted sketch's offset in the offset field.
    pub(crate) fn sync_offset_input(&mut self, cx: &ViewCx<'_>) {
        if let Some(text) = Self::offset_text(cx) {
            self.offset_input = text;
        }
    }

    /// Enter in the Offset field: keeps the typed offset and leaves the field, unless the text does not evaluate.
    pub(crate) fn commit_sketch_offset(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if self.keep_sketch_offset(cx) {
            crate::value_box::unfocus()
        } else {
            iced::Task::none()
        }
    }

    /// Keeps the typed offset and ends the typing. Returns whether the text evaluates.
    pub(crate) fn keep_sketch_offset(&mut self, cx: &mut Cx<'_>) -> bool {
        if self
            .parse_field(&cx.read(), Field::SketchOffset, &self.offset_input)
            .is_none()
        {
            return false;
        }
        self.apply_sketch_offset(cx);
        self.params.typing = None;
        true
    }

    /// Moves the sketch along its plane's normal by the typed offset, when it evaluates.
    pub(crate) fn apply_sketch_offset(&mut self, cx: &mut Cx<'_>) {
        if Self::offset_text(&cx.read()).as_ref() == Some(&self.offset_input) {
            return;
        }
        let Some(distance) = self.parse_field(&cx.read(), Field::SketchOffset, &self.offset_input)
        else {
            return;
        };
        let Some(step) = Self::draft(&cx.read()).map(|d| d.item.clone()) else {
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
            Self::edit_sketch(cx, step.id, vec![SketchChange::SetOffset(distance)]);
            Self::set_step_expression(cx, step.id, Input::SketchOffset, expression);
        }
        self.sync_offset_input(&cx.read());
    }
}

/// The line of an under defined sketch with `dof` degrees of freedom.
pub fn not_fully_defined(dof: usize) -> String {
    let missing = if dof == 1 {
        "size or place is"
    } else {
        "sizes or places are"
    };
    format!("{dof} {missing} still free")
}

/// The line of a sketch without freedom.
pub const FULLY_DEFINED: &str = "Fully defined, nothing can move";

/// Size of the check mark of a fully defined sketch.
const DOF_ICON: f32 = 14.0;

pub type SolvedState = Option<(Sketch, SolveStatus, Option<ConstraintState>)>;

impl PartWorkspace {
    /// How far the sketch is defined, solving it again only once it changed, on a line of the same height in every state.
    fn dof_line<'a>(&self, sketch: &Sketch) -> iced::Element<'a, Message> {
        let line = if sketch.entities.is_empty() && sketch.points.is_empty() {
            iced::widget::text("Nothing drawn yet")
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DIMMED_INK)
                .into()
        } else {
            let (status, state) = self.definition(sketch);
            dof_line(status, state)
        };
        iced::widget::container(line)
            .center_y(icara::density::line(icara::theme::TEXT_SMALL).max(DOF_ICON))
            .into()
    }

    /// How far the sketch solves and is defined, solving it again only once it changed.
    pub(crate) fn definition(&self, sketch: &Sketch) -> (SolveStatus, Option<ConstraintState>) {
        let mut solved = self.solved_sketch.borrow_mut();
        match &*solved {
            Some((shown, status, state)) if shown == sketch => (*status, *state),
            _ => {
                let fresh = solve_sketch(sketch, None);
                *solved = Some((sketch.clone(), fresh.status, fresh.state));
                (fresh.status, fresh.state)
            }
        }
    }

    /// The box that shows the free points and curves, greyed while nothing is free.
    fn show_free_box<'a>(&self, cx: &ViewCx<'_>, sketch: &Sketch) -> iced::Element<'a, Message> {
        let free = !(sketch.entities.is_empty() && sketch.points.is_empty())
            && matches!(
                self.definition(sketch),
                (
                    SolveStatus::Converged,
                    Some(ConstraintState::UnderConstrained { .. })
                )
            );
        icara::checkbox_maybe(
            "Show what is still free",
            Self::showing_free(cx),
            free.then_some(|_| Message::Sketch(SketchMessage::ToggleShowFree)),
        )
    }

    /// Whether the free points and curves of the edited sketch show.
    pub(crate) fn showing_free(cx: &ViewCx<'_>) -> bool {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.tools.show_free)
    }

    /// Shows the free points and curves of the edited sketch, panning them into view, or stops showing them.
    pub(crate) fn toggle_show_free(cx: &ViewCx<'_>) {
        let shown = Self::showing_free(cx);
        let focus = if shown {
            Vec::new()
        } else {
            Self::free_focus(cx)
        };
        if !shown && focus.is_empty() {
            return;
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.tools.show_free = !shown);
        if !focus.is_empty() {
            Self::request_sketch_focus(cx, focus);
        }
    }

    /// Where the free points and curves of the edited sketch lie in the world, the points with room for their marks.
    fn free_focus(cx: &ViewCx<'_>) -> Vec<glam::Vec3> {
        let Some((_, sketch)) = Self::active_sketch(cx) else {
            return Vec::new();
        };
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return Vec::new();
        };
        let Some(frame) = state.view.last_sketch_frame.clone() else {
            return Vec::new();
        };
        let reach = f64::from(
            state
                .view
                .camera
                .world_per_pixel(state.inbox.view_size.height)
                * FREEDOM_MARK_REACH,
        );
        let definition = sketch_definition(&sketch);
        let free_points = definition
            .free_points
            .iter()
            .filter_map(|id| sketch.point_position(*id))
            .flat_map(|p| {
                [(reach, 0.0), (-reach, 0.0), (0.0, reach), (0.0, -reach)]
                    .map(|(x, y)| Point2D::new(p.x + x, p.y + y))
            });
        let free_curves = sketch
            .entities
            .iter()
            .filter(|(id, _)| definition.conflicts.is_empty() && !definition.defined.contains(id))
            .flat_map(|(id, _)| entity_strokes(&sketch, *id, &[], &[], &**cx.view))
            .flatten();
        #[allow(clippy::cast_possible_truncation)]
        free_points
            .chain(free_curves)
            .map(|p| {
                let world = frame.lift(p);
                glam::Vec3::new(world.x() as f32, world.y() as f32, world.z() as f32)
            })
            .collect()
    }
}

/// Why a sketch dialog that leaves the sketch with `status` can't be accepted, `None` when it solves.
pub const fn unsolved(status: SolveStatus) -> Option<&'static str> {
    match status {
        SolveStatus::Converged => None,
        SolveStatus::Inconsistent => Some("This would over define the sketch."),
        SolveStatus::TooLarge => Some(TOO_LARGE_TO_SOLVE),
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
            icara::icon(icara::Icon::Check, DOF_ICON, icara::theme::INK),
            text(FULLY_DEFINED).size(icara::theme::TEXT_SMALL),
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center)
        .into(),
        (SolveStatus::Converged, None) => icara::tooltip(
            text("Solved").size(icara::theme::TEXT_SMALL),
            "The sketch is too large to tell what is still free.".to_string(),
        ),
        (SolveStatus::TooLarge, _) => icara::tooltip(
            text("Too large to solve")
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DANGER),
            "The curves stay where they are. Split the sketch into several.".to_string(),
        ),
        _ => text("Over defined")
            .size(icara::theme::TEXT_SMALL)
            .color(icara::theme::DANGER)
            .into(),
    }
}
