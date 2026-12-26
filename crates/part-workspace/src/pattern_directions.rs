//! The second direction of a linear Pattern.

use crate::params::DraftMessage;
use crate::selection::{sets_direction, PickField};
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::body::BodyId;
use modeling_module::number::Number;
use modeling_module::operation::pattern::{
    fitted_second, fitted_spacing, Axis, AxisRef, Pattern, PatternSource, SecondDirection,
    WorldAxis,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::session_data::DraftOrigin;
use workspace::Read;

/// Whether `a` and `b` run along the same line in `built`, either way.
fn same_line(built: &BuiltModel, a: &Axis, b: &Axis) -> bool {
    let run = |axis| built.axis_line(axis).map(|(_, along)| along);
    run(a).zip(run(b)).is_some_and(|(a, b)| {
        let across = glam::DVec3::from(a).cross(glam::DVec3::from(b));
        across.length_squared() < 1e-12
    })
}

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
        self.axes_picked[1] = false;
        self.direction_set[1] = false;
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
        let (direction, apart) = Self::across(cx, source, direction, ROWS);
        Some(SecondDirection {
            direction,
            count: ROWS,
            spacing: apart.unwrap_or_else(|| spacing.abs()),
        })
    }

    /// The origin axis across `held` in the plane the features of `source` were drawn on, and how
    /// far apart `count` copies along it fit, `None` while nothing is picked.
    fn across(
        cx: &ViewCx<'_>,
        source: &PatternSource,
        held: &Axis,
        count: u32,
    ) -> (Axis, Option<f64>) {
        let built = Self::model_in_view(cx);
        let other = [WorldAxis::Y, WorldAxis::X]
            .map(Axis::world)
            .into_iter()
            .find(|axis| !same_line(&built, axis, held))
            .unwrap_or_else(|| Axis::world(WorldAxis::X));
        let steps = match source {
            PatternSource::Features(steps) => steps,
            PatternSource::Bodies { bodies, .. } => {
                let apart = Self::spacing_of_bodies(cx, bodies, &other);
                return (other, apart);
            }
        };
        let body = built.body_of_steps(steps).unwrap_or(&built.shape);
        let sized = built
            .axis_line(held)
            .zip(body.exact_box())
            .zip(built.steps_bounds(steps));
        let Some((((_, held), body), feature)) = sized else {
            return (other, None);
        };
        let normal = steps
            .first()
            .and_then(|step| Self::placement_normal(cx, &built, *step));
        let (axis, apart) = fitted_second(body, feature, normal, held, count, Self::rounding(cx));
        (axis, Some(apart))
    }

    /// Notes that the user picked the direction in `field` of the linear pattern `operation`. The
    /// other direction moves to another origin axis when it lies on the same line, unless the user
    /// picked it too or it lies on the model. Returns whether it moved.
    pub(crate) fn pick_direction(
        &mut self,
        cx: &ViewCx<'_>,
        field: PickField,
        operation: &mut ModelingOperation,
    ) -> bool {
        if !sets_direction(field, operation) {
            return false;
        }
        let second_picked = field == PickField::SecondAxis;
        self.axes_picked[usize::from(second_picked)] = true;
        self.direction_set[usize::from(second_picked)] = true;
        let ModelingOperation::Pattern(pattern) = operation else {
            return false;
        };
        let Pattern::Linear {
            source,
            direction,
            count,
            spacing,
            second: Some(second),
        } = pattern
        else {
            return false;
        };
        let (held, moved, count, spacing, number) = if second_picked {
            let held = &second.direction;
            (held, direction, *count, spacing, Number::Spacing)
        } else {
            let (moved, spacing) = (&mut second.direction, &mut second.spacing);
            (
                &*direction,
                moved,
                second.count,
                spacing,
                Number::SecondSpacing,
            )
        };
        if self.axes_picked[usize::from(!second_picked)]
            || !matches!(moved.reference, AxisRef::World(_))
            || !same_line(&Self::model_in_view(cx), held, moved)
        {
            return false;
        }
        let (axis, apart) = Self::across(cx, source, held, count);
        *moved = axis;
        let fits = !self.numbers_edited.contains(&number)
            && Self::draft(cx).is_some_and(|draft| matches!(draft.origin, DraftOrigin::New(_)));
        if let Some(apart) = apart.filter(|_| fits) {
            *spacing = apart;
        }
        true
    }

    /// The origin axis a cleared direction `field` of the drafted linear pattern goes back to, one
    /// the other direction doesn't lie on. `None` for any other field.
    pub(crate) fn cleared_direction(&mut self, cx: &ViewCx<'_>, field: PickField) -> Option<Axis> {
        let draft = Self::draft(cx)?;
        let ModelingOperation::Pattern(pattern) = &draft.item.operation else {
            return None;
        };
        let Pattern::Linear {
            source,
            direction,
            second,
            ..
        } = pattern
        else {
            return None;
        };
        let second_cleared = match field {
            PickField::Axis => false,
            PickField::SecondAxis => true,
            _ => return None,
        };
        self.axes_picked[usize::from(second_cleared)] = false;
        self.direction_set[usize::from(second_cleared)] = false;
        if second_cleared {
            return Some(Self::across(cx, source, direction, 2).0);
        }
        let start = Axis::world(WorldAxis::X);
        let held = second.as_ref().map(|second| &second.direction);
        let taken = held.filter(|held| same_line(&Self::model_in_view(cx), held, &start));
        Some(taken.map_or(start, |held| Self::across(cx, source, held, 2).0))
    }

    /// Fits `operation` to what was picked first. A linear pattern keeps each direction the user
    /// picked or flipped and spaces its copies along it.
    pub(crate) fn fit_directions(
        &self,
        cx: &ViewCx<'_>,
        built: &BuiltModel,
        operation: &mut ModelingOperation,
    ) {
        let [first_kept, second_kept] = self.direction_set;
        if !first_kept {
            Self::size_to_first_pick(cx, built, operation);
        }
        let ModelingOperation::Pattern(Pattern::Linear {
            source,
            direction,
            count,
            spacing,
            second,
        }) = operation
        else {
            return;
        };
        let fit = |slot: &mut f64, apart: Option<f64>| {
            if let Some(apart) = apart {
                *slot = apart;
            }
        };
        let on_origin = |axis: &Axis| matches!(axis.reference, AxisRef::World(_));
        if first_kept {
            fit(spacing, Self::spacing_along(cx, source, direction, *count));
        }
        let Some(second) = second else {
            return;
        };
        if !second_kept && on_origin(&second.direction) {
            let (axis, apart) = Self::across(cx, source, direction, second.count);
            second.direction = axis;
            fit(&mut second.spacing, apart);
            return;
        }
        if !first_kept && on_origin(direction) && same_line(built, direction, &second.direction) {
            let (axis, apart) = Self::across(cx, source, &second.direction, *count);
            *direction = axis;
            fit(spacing, apart);
        }
        let apart = Self::spacing_along(cx, source, &second.direction, second.count);
        fit(&mut second.spacing, apart);
    }

    /// How far apart `count` copies of `source` along `direction` fit, `None` while nothing is picked.
    fn spacing_along(
        cx: &ViewCx<'_>,
        source: &PatternSource,
        direction: &Axis,
        count: u32,
    ) -> Option<f64> {
        let steps = match source {
            PatternSource::Features(steps) => steps,
            PatternSource::Bodies { bodies, .. } => {
                return Self::spacing_of_bodies(cx, bodies, direction);
            }
        };
        let built = Self::model_in_view(cx);
        let body = built.body_of_steps(steps).unwrap_or(&built.shape);
        let (_, along) = built.axis_line(direction)?;
        Some(fitted_spacing(
            body.exact_box()?,
            built.steps_bounds(steps)?,
            along,
            count,
            Self::rounding(cx),
        ))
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
