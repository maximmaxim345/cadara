//! The inputs of the Pattern dialog: what it copies, where the copies go, how a new Pattern starts from
//! the part and how a linear one fits what it copies.

use super::inputs::{repicked_axis, words};
use super::kind::{FirstPick, Kind, Takes};
use super::sizes::{default_depth, Rounding};
use crate::body::BodyId;
use crate::built_model::BuiltModel;
use crate::inputs::ProjectInputs;
use crate::operation::pattern::{
    fitted_linear, fitted_second, fitted_spacing, Axis, AxisRef, Pattern, PatternSource,
    SecondDirection, WorldAxis,
};
use crate::operation::sketch::{Plane, ResolvedFrame, SketchPlane};
use crate::operation::ModelingOperation;
use crate::persistent_data::Step;
use std::borrow::Cow;
use std::f64::consts::TAU;
use uuid::Uuid;

/// The types of a pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternKind {
    Mirror,
    Linear,
    Circular,
}

/// What a pattern copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternObjects {
    Features,
    Bodies,
}

/// An input of a Pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternInput {
    Features,
    Bodies,
    /// The plane of a mirror.
    Plane,
    /// The direction of a linear pattern.
    Direction,
    SecondDirection,
    /// The axis of a circular pattern.
    Axis,
}

impl PatternInput {
    /// The sentence asking for this input's picks.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Features => words::inputs_pattern_features(),
            Self::Bodies => words::inputs_pattern_bodies(),
            Self::Plane => words::inputs_plane(),
            Self::Direction => words::inputs_pattern_direction(),
            Self::SecondDirection => words::inputs_pattern_second_direction(),
            Self::Axis => words::inputs_pattern_axis(),
        }
    }
}

/// The inputs `pattern` has, in the order it asks for them. Only its source can be empty.
#[must_use]
pub fn inputs(pattern: &Pattern) -> Vec<PatternInput> {
    let mut inputs = vec![
        match pattern.source() {
            PatternSource::Features(_) => PatternInput::Features,
            PatternSource::Bodies { .. } => PatternInput::Bodies,
        },
        match pattern {
            Pattern::Mirror { .. } => PatternInput::Plane,
            Pattern::Linear { .. } => PatternInput::Direction,
            Pattern::Circular { .. } => PatternInput::Axis,
        },
    ];
    inputs.extend(pattern.second().map(|_| PatternInput::SecondDirection));
    inputs
}

/// The first input `pattern` still needs before Accept.
#[must_use]
pub const fn missing(pattern: &Pattern) -> Option<PatternInput> {
    match pattern.source() {
        PatternSource::Features(steps) if steps.is_empty() => Some(PatternInput::Features),
        PatternSource::Bodies { bodies, .. } if bodies.is_empty() => Some(PatternInput::Bodies),
        _ => None,
    }
}

/// A linear pattern of `source` before its picks size it. Its copies lie twice the size of the newest
/// sketch of `steps` apart, which leaves a gap between them.
#[must_use]
pub fn linear(
    source: PatternSource,
    steps: &[Step],
    inputs: &dyn ProjectInputs,
    rounding: Rounding,
) -> Pattern {
    let sketch = steps.iter().rev().find_map(|step| match &step.operation {
        ModelingOperation::Sketch(sketch) => Some(sketch),
        _ => None,
    });
    let half = sketch.map(|sketch| default_depth(sketch, inputs, rounding));
    let spacing = half.map_or_else(|| rounding.radius(), |half| half * 4.0);
    along(source, WorldAxis::X, 3, spacing)
}

/// `count` copies of `source`, the original one of them, `spacing` apart along `direction`.
#[must_use]
pub const fn along(
    source: PatternSource,
    direction: WorldAxis,
    count: u32,
    spacing: f64,
) -> Pattern {
    Pattern::Linear {
        source,
        direction: Axis::world(direction),
        count,
        spacing,
        second: None,
    }
}

/// `count` copies of `source`, the original one of them, spread over `angle` around `axis`.
#[must_use]
pub const fn around(source: PatternSource, axis: WorldAxis, count: u32, angle: f64) -> Pattern {
    Pattern::Circular {
        source,
        axis: Axis::world(axis),
        count,
        angle,
    }
}

/// A circular pattern of `source`: four copies all around the Z axis.
#[must_use]
pub const fn circular(source: PatternSource) -> Pattern {
    around(source, WorldAxis::Z, 4, TAU)
}

/// The other half of `source`, across the YZ plane.
#[must_use]
pub const fn mirrored(source: PatternSource) -> Pattern {
    Pattern::Mirror {
        source,
        plane: SketchPlane::World(Plane::YZ),
    }
}

/// Switches the type, keeping what is copied. `linear` is the pattern [`linear()`] gives, which one
/// that becomes linear starts as.
pub fn set_kind(pattern: &mut Pattern, kind: PatternKind, mut linear: Pattern) {
    let source = pattern.source().clone();
    *pattern = match (kind, &*pattern) {
        (PatternKind::Mirror, Pattern::Mirror { .. })
        | (PatternKind::Linear, Pattern::Linear { .. })
        | (PatternKind::Circular, Pattern::Circular { .. }) => return,
        (PatternKind::Mirror, _) => mirrored(source),
        (PatternKind::Linear, _) => {
            *linear.source_mut() = source;
            linear
        }
        (PatternKind::Circular, _) => circular(source),
    };
}

/// Switches what is copied, which empties the source, and whether that changed anything.
pub fn set_objects(pattern: &mut Pattern, objects: PatternObjects) -> bool {
    *pattern.source_mut() = match (objects, pattern.source()) {
        (PatternObjects::Features, PatternSource::Features(_))
        | (PatternObjects::Bodies, PatternSource::Bodies { .. }) => return false,
        (PatternObjects::Features, _) => PatternSource::default(),
        (PatternObjects::Bodies, _) => PatternSource::Bodies {
            bodies: Vec::new(),
            new_body: false,
        },
    };
    true
}

/// Copies the features of `steps`. Those it copies already keep their order, new ones follow.
pub fn take_features(pattern: &mut Pattern, mut steps: Vec<Uuid>) {
    let held = pattern.source_steps();
    steps.sort_by_key(|step| held.iter().position(|h| h == step).unwrap_or(usize::MAX));
    *pattern.source_mut() = PatternSource::Features(steps);
}

/// Mirrors across `plane`.
pub fn take_plane(pattern: &mut Pattern, plane: SketchPlane) {
    if let Pattern::Mirror { plane: held, .. } = pattern {
        *held = plane;
    }
}

/// Puts `reference`, picked in `model`, into the direction or axis `input`, with Flip off when that is
/// another axis.
pub fn take_axis(
    pattern: &mut Pattern,
    input: PatternInput,
    reference: AxisRef,
    model: &BuiltModel,
) {
    let held = match (input, pattern) {
        (PatternInput::Direction, Pattern::Linear { direction, .. }) => direction,
        (PatternInput::Axis, Pattern::Circular { axis, .. }) => axis,
        (
            PatternInput::SecondDirection,
            Pattern::Linear {
                second: Some(second),
                ..
            },
        ) => &mut second.direction,
        _ => return,
    };
    *held = repicked_axis(Some(held), reference, model);
}

/// Empties `input`.
///
/// A plane, an axis and the directions go back to those a new pattern starts with. Two directions must
/// not lie on each other, and [`Fit::cleared_direction`] says where one goes beside the other.
pub fn clear(pattern: &mut Pattern, input: PatternInput) {
    match (input, pattern) {
        (PatternInput::Features, pattern) => {
            *pattern.source_mut() = PatternSource::Features(Vec::new());
        }
        (PatternInput::Bodies, pattern) => {
            if let PatternSource::Bodies { bodies, .. } = pattern.source_mut() {
                bodies.clear();
            }
        }
        (PatternInput::Plane, Pattern::Mirror { plane, .. }) => {
            *plane = SketchPlane::World(Plane::YZ);
        }
        (PatternInput::Direction, Pattern::Linear { direction, .. }) => {
            *direction = Axis::world(WorldAxis::X);
        }
        (PatternInput::SecondDirection, pattern) => {
            if let Some(second) = pattern.second_mut() {
                second.direction = Axis::world(WorldAxis::Y);
            }
        }
        (PatternInput::Axis, Pattern::Circular { axis, .. }) => *axis = Axis::world(WorldAxis::Z),
        _ => {}
    }
}

/// What the directions and distances of a linear pattern are fitted to.
#[derive(Clone, Copy)]
pub struct Fit<'a> {
    /// The model that holds what is copied.
    pub model: &'a BuiltModel,
    /// The committed steps of the part, without the open draft.
    pub steps: &'a [Step],
    pub rounding: Rounding,
}

/// Whether `a` and `b` run along the same line in `model`, either way.
fn same_line(model: &BuiltModel, a: &Axis, b: &Axis) -> bool {
    let run = |axis| model.axis_line(axis).map(|(_, along)| along);
    run(a).zip(run(b)).is_some_and(|(a, b)| {
        let across = nalgebra::Vector3::from(a).cross(&nalgebra::Vector3::from(b));
        across.norm_squared() < 1e-12
    })
}

const fn is_world(axis: &Axis) -> bool {
    matches!(axis.reference, AxisRef::World(_))
}

/// Puts `value` into `slot` if there is one.
fn put<T>(slot: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *slot = value;
    }
}

impl Fit<'_> {
    /// Fits a new linear `pattern` to what it copies: its distance, and along an origin axis its
    /// direction too.
    pub fn size_to_source(&self, pattern: &mut Pattern) {
        let Pattern::Linear {
            source,
            direction,
            count,
            spacing,
            ..
        } = pattern
        else {
            return;
        };
        let steps = match source {
            PatternSource::Features(steps) => steps,
            PatternSource::Bodies { bodies, .. } => {
                put(spacing, self.spacing_of_bodies(bodies, direction));
                return;
            }
        };
        let body = self.model.body_of_steps(steps).unwrap_or(&self.model.shape);
        let (Some(body), Some(feature)) = (body.exact_box(), self.model.steps_bounds(steps)) else {
            return;
        };
        let normal = steps.first().and_then(|step| self.placement_normal(*step));
        let (fitted, apart) = fitted_linear(body, feature, normal, *count, self.rounding);
        // An origin axis follows the fit, an axis picked on the model stays.
        if is_world(direction) {
            *direction = fitted;
        }
        *spacing = apart;
    }

    /// Fits a new linear `pattern` to what it copies, keeping each direction `set` by the user and
    /// spacing the copies along it.
    pub fn size_directions(&self, pattern: &mut Pattern, set: [bool; 2]) {
        let [first_kept, second_kept] = set;
        if !first_kept {
            self.size_to_source(pattern);
        }
        let Pattern::Linear {
            source,
            direction,
            count,
            spacing,
            second,
        } = pattern
        else {
            return;
        };
        if first_kept {
            put(spacing, self.spacing_along(source, direction, *count));
        }
        let Some(second) = second else {
            return;
        };
        if !second_kept && is_world(&second.direction) {
            let (axis, apart) = self.across(source, direction, second.count);
            second.direction = axis;
            put(&mut second.spacing, apart);
            return;
        }
        if !first_kept && is_world(direction) && same_line(self.model, direction, &second.direction)
        {
            let (axis, apart) = self.across(source, &second.direction, *count);
            *direction = axis;
            put(spacing, apart);
        }
        let apart = self.spacing_along(source, &second.direction, second.count);
        put(&mut second.spacing, apart);
    }

    /// Moves the other direction of `pattern` to another origin axis when the direction `picked` was
    /// just put on its line, and returns whether it did.
    ///
    /// `other_picked` keeps one the user picked too,
    /// and one on the model stays as well. Its distance follows unless `keeps_spacing`.
    pub fn part_directions(
        &self,
        pattern: &mut Pattern,
        picked: PatternInput,
        other_picked: bool,
        keeps_spacing: bool,
    ) -> bool {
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
        let (held, moved, count, spacing) = if picked == PatternInput::SecondDirection {
            (&second.direction, direction, *count, spacing)
        } else {
            let (moved, spacing) = (&mut second.direction, &mut second.spacing);
            (&*direction, moved, second.count, spacing)
        };
        if other_picked || !is_world(moved) || !same_line(self.model, held, moved) {
            return false;
        }
        let (axis, apart) = self.across(source, held, count);
        *moved = axis;
        put(spacing, apart.filter(|_| !keeps_spacing));
        true
    }

    /// The second direction a linear `pattern` starts with: two rows across the first direction, in
    /// the plane its features were drawn on.
    #[must_use]
    pub fn second_direction(&self, pattern: &Pattern) -> Option<SecondDirection> {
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
        let (direction, apart) = self.across(source, direction, ROWS);
        Some(SecondDirection {
            direction,
            count: ROWS,
            spacing: apart.unwrap_or_else(|| spacing.abs()),
        })
    }

    /// The origin axis the cleared direction `input` of a linear `pattern` goes back to, one the other
    /// direction doesn't lie on. `None` for any other input.
    #[must_use]
    pub fn cleared_direction(&self, pattern: &Pattern, input: PatternInput) -> Option<Axis> {
        let Pattern::Linear {
            source,
            direction,
            second,
            ..
        } = pattern
        else {
            return None;
        };
        match input {
            PatternInput::SecondDirection => Some(self.across(source, direction, 2).0),
            PatternInput::Direction => {
                let start = Axis::world(WorldAxis::X);
                let held = second.as_ref().map(|second| &second.direction);
                let taken = held.filter(|held| same_line(self.model, held, &start));
                Some(taken.map_or(start, |held| self.across(source, held, 2).0))
            }
            _ => None,
        }
    }

    /// The origin axis across `held` in the plane the features of `source` were drawn on, and how
    /// far apart `count` copies along it fit, `None` while nothing is picked.
    fn across(&self, source: &PatternSource, held: &Axis, count: u32) -> (Axis, Option<f64>) {
        let other = [WorldAxis::Y, WorldAxis::X]
            .map(Axis::world)
            .into_iter()
            .find(|axis| !same_line(self.model, axis, held))
            .unwrap_or_else(|| Axis::world(WorldAxis::X));
        let steps = match source {
            PatternSource::Features(steps) => steps,
            PatternSource::Bodies { bodies, .. } => {
                let apart = self.spacing_of_bodies(bodies, &other);
                return (other, apart);
            }
        };
        let body = self.model.body_of_steps(steps).unwrap_or(&self.model.shape);
        let sized = self
            .model
            .axis_line(held)
            .zip(body.exact_box())
            .zip(self.model.steps_bounds(steps));
        let Some((((_, held), body), feature)) = sized else {
            return (other, None);
        };
        let normal = steps.first().and_then(|step| self.placement_normal(*step));
        let (axis, apart) = fitted_second(body, feature, normal, held, count, self.rounding);
        (axis, Some(apart))
    }

    /// How far apart `count` copies of `source` along `direction` fit, `None` while nothing is picked.
    fn spacing_along(&self, source: &PatternSource, direction: &Axis, count: u32) -> Option<f64> {
        let steps = match source {
            PatternSource::Features(steps) => steps,
            PatternSource::Bodies { bodies, .. } => {
                return self.spacing_of_bodies(bodies, direction);
            }
        };
        let body = self.model.body_of_steps(steps).unwrap_or(&self.model.shape);
        let (_, along) = self.model.axis_line(direction)?;
        Some(fitted_spacing(
            body.exact_box()?,
            self.model.steps_bounds(steps)?,
            along,
            count,
            self.rounding,
        ))
    }

    /// How far apart copies of `bodies` along `direction` leave a gap of at least half their size,
    /// in whole millimeters or twentieths of an inch.
    fn spacing_of_bodies(&self, bodies: &[BodyId], direction: &Axis) -> Option<f64> {
        let (_, direction) = self.model.axis_line(direction)?;
        let (min, max): ([f64; 3], [f64; 3]) = bodies
            .iter()
            .filter_map(|id| self.model.bodies.iter().find(|b| b.id == *id))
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
        let whole = self.rounding.size(1.0, 0.05);
        Some(if gapped >= whole {
            ((gapped - 1e-3) / whole).ceil() * whole
        } else {
            gapped
        })
    }

    /// Normal of the plane `step` was placed on, for steps placed on one.
    fn placement_normal(&self, step: Uuid) -> Option<[f64; 3]> {
        let frame_of = |frames: &[(Uuid, ResolvedFrame)], id: Uuid| {
            let frame = frames.iter().find(|(f, _)| *f == id);
            frame.map(|(_, frame)| frame.normal.into())
        };
        match &self.steps.iter().find(|s| s.id == step)?.operation {
            ModelingOperation::Extrude(e) => frame_of(&self.model.sketch_frames, e.sketch_id),
            ModelingOperation::Hole(hole) => {
                if let Some(points) = &hole.points {
                    return frame_of(&self.model.sketch_frames, points.sketch);
                }
                if let Some(placed) = hole.on_cylinder() {
                    let seat = self.model.cylinder_seat(placed).ok()?;
                    return Some(seat.out.into());
                }
                match hole.plane.base() {
                    SketchPlane::World(plane) => Some(ResolvedFrame::world(*plane).normal.into()),
                    SketchPlane::Datum(id) => frame_of(&self.model.datum_frames, *id),
                    SketchPlane::Face {
                        reference,
                        frame_hint,
                    } => {
                        let frame = self.model.face_frame(reference, frame_hint);
                        frame.map(|frame| frame.normal.into())
                    }
                    SketchPlane::Offset { .. } => None,
                }
            }
            _ => None,
        }
    }
}

/// A switch of a Pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternSwitch {
    /// Runs a linear pattern the other way, or turns a circular one.
    Flipped(bool),
    /// Runs the second direction of a linear pattern the other way.
    SecondFlipped(bool),
    /// Makes bodies of their own of the copied bodies.
    NewBody(bool),
}

impl Kind for Pattern {
    type Input = PatternInput;
    type Switch = PatternSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<PatternInput> {
        inputs(self)
    }

    fn missing(&self, _end_face_pending: bool) -> Option<PatternInput> {
        missing(self)
    }

    fn hint(&self, input: PatternInput) -> Cow<'static, str> {
        input.hint().into()
    }

    fn takes(input: PatternInput) -> Takes {
        match input {
            PatternInput::Features | PatternInput::Bodies => Takes::Other,
            PatternInput::Plane => Takes::Plane,
            PatternInput::Direction | PatternInput::SecondDirection | PatternInput::Axis => {
                Takes::Axis
            }
        }
    }

    fn clear(&mut self, input: PatternInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: PatternSwitch) {
        match switch {
            PatternSwitch::Flipped(flipped) => match self {
                Self::Linear {
                    direction: axis, ..
                }
                | Self::Circular { axis, .. } => axis.flip = flipped,
                Self::Mirror { .. } => {}
            },
            PatternSwitch::SecondFlipped(flipped) => {
                if let Some(second) = self.second_mut() {
                    second.direction.flip = flipped;
                }
            }
            PatternSwitch::NewBody(new_body) => {
                if let PatternSource::Bodies { new_body: held, .. } = self.source_mut() {
                    *held = new_body;
                }
            }
        }
    }

    fn take_plane(&mut self, input: PatternInput, plane: SketchPlane, _model: &BuiltModel) {
        if input == PatternInput::Plane {
            take_plane(self, plane);
        }
    }

    fn take_axis(&mut self, input: PatternInput, reference: AxisRef, model: &BuiltModel) {
        take_axis(self, input, reference, model);
    }

    fn size_to_first_pick(&mut self, pick: &FirstPick) {
        let fit = Fit {
            model: pick.shown,
            steps: pick.steps,
            rounding: pick.rounding,
        };
        fit.size_to_source(self);
    }
}
