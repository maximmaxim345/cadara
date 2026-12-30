//! The inputs of every step kind in one type, so a dialog asks one function what a step is made of
//! and what Accept still waits for.

use super::datum::DatumInput;
use super::extrude::ExtrudeInput;
use super::fillet::FilletInput;
use super::hole::HoleInput;
use super::revolve::RevolveInput;
use super::{datum, extrude, fillet, hole, revolve, StepDialog};
use crate::built_model::BuiltModel;
use crate::operation::pattern::{Axis, AxisRef};
use crate::operation::ModelingOperation;
use std::borrow::Cow;

/// An input of a step, filled by picking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepInput {
    Extrude(ExtrudeInput),
    Revolve(RevolveInput),
    Fillet(FilletInput),
    Hole(HoleInput),
    Datum(DatumInput),
}

impl StepInput {
    /// The inputs `operation` has, in the order it asks for them, with the End face while
    /// `end_face_pending`, as To face waits for its pick.
    #[must_use]
    pub fn of(operation: &ModelingOperation, end_face_pending: bool) -> Vec<Self> {
        fn all<I: Copy>(inputs: &[I], wrap: fn(I) -> StepInput) -> Vec<StepInput> {
            inputs.iter().copied().map(wrap).collect()
        }
        match operation {
            ModelingOperation::Extrude(e) => {
                all(extrude::inputs(e, end_face_pending), Self::Extrude)
            }
            ModelingOperation::Revolve(_) => all(&RevolveInput::ALL, Self::Revolve),
            ModelingOperation::Fillet(f) => all(&fillet::inputs(f), Self::Fillet),
            ModelingOperation::Hole(h) => all(&hole::inputs(h, end_face_pending), Self::Hole),
            ModelingOperation::Datum(d) => all(datum::inputs(&d.kind), Self::Datum),
            _ => vec![],
        }
    }

    /// The sentence asking for this input's picks in `operation`.
    #[must_use]
    pub fn hint(self, operation: &ModelingOperation) -> Cow<'static, str> {
        match (self, operation) {
            (Self::Extrude(input), _) => input.hint().into(),
            (Self::Revolve(input), _) => input.hint().into(),
            (Self::Fillet(input), ModelingOperation::Fillet(f)) => input.hint(f),
            (Self::Hole(input), _) => input.hint().into(),
            (Self::Datum(input), ModelingOperation::Datum(d)) => input.hint(&d.kind).into(),
            (Self::Fillet(_) | Self::Datum(_), _) => Cow::default(),
        }
    }

    /// Empties this input of `operation`.
    pub fn clear(self, operation: &mut ModelingOperation) {
        match (self, operation) {
            (Self::Extrude(input), ModelingOperation::Extrude(e)) => extrude::clear(e, input),
            (Self::Revolve(input), ModelingOperation::Revolve(r)) => revolve::clear(r, input),
            (Self::Fillet(input), ModelingOperation::Fillet(f)) => fillet::clear(f, input),
            (Self::Hole(input), ModelingOperation::Hole(h)) => hole::clear(h, input),
            (Self::Datum(input), ModelingOperation::Datum(d)) => datum::clear(d, input),
            _ => {}
        }
    }
}

/// The first input `operation` still needs before Accept.
#[must_use]
pub fn missing(operation: &ModelingOperation, dialog: &StepDialog) -> Option<StepInput> {
    match operation {
        ModelingOperation::Extrude(e) => {
            extrude::missing(e, dialog.end_face_pending).map(StepInput::Extrude)
        }
        ModelingOperation::Revolve(r) => revolve::missing(r).map(StepInput::Revolve),
        ModelingOperation::Fillet(f) => fillet::missing(f).map(StepInput::Fillet),
        ModelingOperation::Hole(h) => {
            hole::missing(h, dialog.end_face_pending).map(StepInput::Hole)
        }
        ModelingOperation::Datum(d) => datum::missing(d).map(StepInput::Datum),
        _ => None,
    }
}

/// The axis `reference`, picked in `model` into an input holding `held`, with Flip off when that
/// is another axis.
#[must_use]
pub fn repicked_axis(held: Option<&Axis>, reference: AxisRef, model: &BuiltModel) -> Axis {
    match held {
        Some(held) => model.repicked_axis(held, reference),
        None => Axis::picked(reference),
    }
}
