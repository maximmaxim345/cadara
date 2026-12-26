//! The second direction of a linear Pattern.

use crate::params::DraftMessage;
use crate::selection::{other_world_axis, PickField};
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::body::BodyId;
use modeling_module::number::Number;
use modeling_module::operation::pattern::{
    fitted_second, Axis, AxisRef, Pattern, PatternSource, SecondDirection,
};
use modeling_module::operation::ModelingOperation;
use workspace::Read;

type Panel<'a> = iced::widget::Column<'a, Message>;

impl PartWorkspace {
    /// The numbers of a linear pattern and its second direction below its checkbox.
    pub(crate) fn linear_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        panel: Panel<'a>,
        operation: &ModelingOperation,
        second: bool,
    ) -> Panel<'a> {
        let numbers = |numbers: [Number; 2]| {
            numbers
                .into_iter()
                .fold(iced::widget::column![].spacing(4), |fields, number| {
                    fields.push(self.step_number_field(cx, operation, number))
                })
        };
        let panel = panel
            .push(numbers([Number::Count, Number::Spacing]))
            .push(icara::checkbox("Second direction", second, |on| {
                Message::Draft(DraftMessage::SetSecondDirection(on))
            }));
        if !second {
            return panel;
        }
        panel
            .push(self.flip_field(
                cx,
                PickField::SecondAxis,
                operation,
                DraftMessage::FlipSecondAxis,
            ))
            .push(numbers([Number::SecondCount, Number::SecondSpacing]))
    }

    /// Gives the drafted linear pattern a second direction that fits its features, or takes it off.
    pub(crate) fn set_second_direction(&mut self, cx: &mut Cx<'_>, on: bool) {
        let second =
            Self::draft(&cx.read())
                .filter(|_| on)
                .and_then(|draft| match &draft.item.operation {
                    ModelingOperation::Pattern(pattern) => {
                        Self::second_direction(&cx.read(), pattern)
                    }
                    _ => None,
                });
        if on != second.is_some() {
            return;
        }
        self.dialog.batch.end();
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Pattern(Pattern::Linear { second: slot, .. }) = op {
                *slot = second;
            }
        });
        self.dialog.batch.end();
        if !on && self.active_field == Some(PickField::SecondAxis) {
            self.deactivate_field(cx);
        }
        self.load_numbers();
    }

    /// The second direction a linear `pattern` starts with: two rows across the first direction, in
    /// the plane its features were drawn on.
    pub(crate) fn second_direction(cx: &ViewCx<'_>, pattern: &Pattern) -> Option<SecondDirection> {
        const ROWS: u32 = 2;
        let Pattern::Linear {
            source,
            direction,
            spacing,
            ..
        } = pattern
        else {
            return None;
        };
        let built = Self::model_in_view(cx);
        let fitted = match source {
            PatternSource::Features(steps) => {
                let body = built.body_of_steps(steps).unwrap_or(&built.shape);
                built
                    .axis_line(direction)
                    .zip(body.exact_box())
                    .zip(built.steps_bounds(steps))
                    .map(|(((_, first), body), feature)| {
                        let normal = steps
                            .first()
                            .and_then(|step| Self::placement_normal(cx, &built, *step));
                        fitted_second(body, feature, normal, first, ROWS, Self::rounding(cx))
                    })
            }
            PatternSource::Bodies { bodies, .. } => {
                let across = other_world_axis(Some(direction));
                Self::spacing_of_bodies(cx, bodies, &across).map(|apart| (across, apart))
            }
        };
        let (direction, spacing) =
            fitted.unwrap_or_else(|| (other_world_axis(Some(direction)), spacing.abs()));
        Some(SecondDirection {
            direction,
            count: ROWS,
            spacing,
        })
    }

    /// Fits the second direction of `pattern` to its first features again, keeping an axis picked on the model.
    pub(crate) fn refit_second_direction(cx: &ViewCx<'_>, pattern: &mut Pattern) {
        let on_origin = pattern
            .second()
            .is_some_and(|second| matches!(second.direction.reference, AxisRef::World(_)));
        if !on_origin {
            return;
        }
        let fitted = Self::second_direction(cx, pattern);
        if let Some((second, fitted)) = pattern.second_mut().zip(fitted) {
            second.direction = fitted.direction;
            second.spacing = fitted.spacing;
        }
    }

    /// How far apart copies of `bodies` along `direction` leave a gap of at least half their size,
    /// in whole millimeters or twentieths of an inch.
    pub(crate) fn spacing_of_bodies(
        cx: &ViewCx<'_>,
        bodies: &[BodyId],
        direction: &Axis,
    ) -> Option<f64> {
        let built = Self::model_in_view(cx);
        let (_, direction) = built.axis_line(direction)?;
        let (min, max): ([f64; 3], [f64; 3]) = bodies
            .iter()
            .filter_map(|id| built.bodies.iter().find(|b| b.id == *id))
            .filter_map(|b| b.shape.exact_box())
            .reduce(|(a_min, a_max), (b_min, b_max)| {
                (
                    std::array::from_fn(|i| a_min[i].min(b_min[i])),
                    std::array::from_fn(|i| a_max[i].max(b_max[i])),
                )
            })?;
        let size: f64 = (0..3).map(|i| (max[i] - min[i]) * direction[i].abs()).sum();
        let gapped = size * 1.5;
        // Slack for bounding boxes padded by tolerance.
        let whole = Self::rounding(cx).size(1.0, 0.05);
        Some(if gapped >= whole {
            ((gapped - 1e-3) / whole).ceil() * whole
        } else {
            gapped
        })
    }
}
