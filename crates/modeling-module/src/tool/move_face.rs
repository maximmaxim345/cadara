//! The inputs of the Move face dialog: its faces, what they move along or turn around, and how a new
//! one starts from the part.

use super::inputs::{repicked_axis, words};
use super::kind::{Kind, NewStep, Takes};
use super::last_sizes::StartSizes;
use crate::built_model::BuiltModel;
use crate::operation::move_face::{MoveFace, MoveFaceKind};
use crate::operation::pattern::{Axis, AxisRef};
use crate::topo::name::TopoRef;
use std::borrow::Cow;

/// An input of a Move face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveFaceInput {
    Faces,
    Axis,
}

impl MoveFaceInput {
    /// Every input, in the order the step asks for them.
    pub const ALL: [Self; 2] = [Self::Faces, Self::Axis];

    /// The sentence asking for this input's picks in `moved`.
    #[must_use]
    pub fn hint(self, moved: &MoveFace) -> &'static str {
        match (self, moved.kind) {
            (Self::Faces, _) => words::inputs_move_face_faces(),
            (Self::Axis, MoveFaceKind::Along) => words::inputs_move_face_direction(),
            (Self::Axis, MoveFaceKind::Turn) => words::inputs_move_face_axis(),
        }
    }
}

/// The first input `moved` still needs before Accept.
#[must_use]
pub const fn missing(moved: &MoveFace) -> Option<MoveFaceInput> {
    if moved.faces.is_empty() {
        Some(MoveFaceInput::Faces)
    } else if moved.axis.is_none() {
        Some(MoveFaceInput::Axis)
    } else {
        None
    }
}

/// Starts a new Move face with a distance that suits the part.
pub fn start(moved: &mut MoveFace, from: &StartSizes) {
    moved.distance = from.fraction(0.1).unwrap_or(moved.distance);
}

/// Moves along `reference` or turns around it, picked in `model`, with Flip off when that is another axis.
pub fn take_axis(moved: &mut MoveFace, reference: AxisRef, model: &BuiltModel) {
    moved.axis = Some(repicked_axis(moved.axis.as_ref(), reference, model));
}

/// Empties `input`.
pub fn clear(moved: &mut MoveFace, input: MoveFaceInput) {
    match input {
        MoveFaceInput::Faces => moved.faces.clear(),
        MoveFaceInput::Axis => moved.axis = None,
    }
}

/// Whether the first of `faces` started `axis`, and the user did not choose it.
#[must_use]
pub fn is_started(
    model: &BuiltModel,
    chosen: Option<&Axis>,
    faces: &[TopoRef],
    axis: &Axis,
) -> bool {
    let start = faces.first().map(|face| model.start_direction(face));
    chosen != Some(axis) && start.as_ref() == Some(axis)
}

/// Gives faces that move along nothing yet, or along what the first one of `before` started with, the direction the
/// first of them starts with.
pub fn start_direction(
    moved: &mut MoveFace,
    model: &BuiltModel,
    chosen: Option<&Axis>,
    before: &[TopoRef],
) {
    if moved.kind != MoveFaceKind::Along {
        return;
    }
    let axis = moved.axis.as_ref();
    if axis.is_none_or(|axis| is_started(model, chosen, before, axis)) {
        moved.axis = moved.faces.first().map(|face| model.start_direction(face));
    }
}

/// Switches between moving and turning the faces. The axis they started to move along, which the user
/// did not choose, is no axis to turn around.
pub fn set_kind(
    moved: &mut MoveFace,
    kind: MoveFaceKind,
    model: &BuiltModel,
    chosen: Option<&Axis>,
) {
    if moved.kind == kind {
        return;
    }
    moved.kind = kind;
    let axis = moved.axis.as_ref();
    if axis.is_some_and(|axis| is_started(model, chosen, &moved.faces, axis)) {
        moved.axis = None;
    }
    start_direction(moved, model, chosen, &[]);
}

/// A switch of a Move face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveFaceSwitch {
    /// Moves along the direction, or turns around the axis, the other way.
    Flipped(bool),
}

impl Kind for MoveFace {
    type Input = MoveFaceInput;
    type Switch = MoveFaceSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<MoveFaceInput> {
        MoveFaceInput::ALL.to_vec()
    }

    fn missing(&self, _end_face_pending: bool) -> Option<MoveFaceInput> {
        missing(self)
    }

    fn hint(&self, input: MoveFaceInput) -> Cow<'static, str> {
        input.hint(self).into()
    }

    fn takes(input: MoveFaceInput) -> Takes {
        match input {
            MoveFaceInput::Faces => Takes::Faces,
            MoveFaceInput::Axis => Takes::Axis,
        }
    }

    fn clear(&mut self, input: MoveFaceInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: MoveFaceSwitch) {
        match switch {
            MoveFaceSwitch::Flipped(flipped) => {
                if let Some(axis) = &mut self.axis {
                    axis.flip = flipped;
                }
            }
        }
    }

    fn held(&self, input: MoveFaceInput) -> &[TopoRef] {
        match input {
            MoveFaceInput::Faces => &self.faces,
            MoveFaceInput::Axis => &[],
        }
    }

    fn take(&mut self, input: MoveFaceInput, refs: Vec<TopoRef>) {
        if input == MoveFaceInput::Faces {
            self.faces = refs;
        }
    }

    fn take_axis(&mut self, input: MoveFaceInput, reference: AxisRef, model: &BuiltModel) {
        if input == MoveFaceInput::Axis {
            take_axis(self, reference, model);
        }
    }

    fn start(&mut self, from: &NewStep) {
        start(self, &from.sizes);
    }
}
