//! The inputs of the Scale dialog: its bodies and what stays in place, and how a new Scale starts from
//! the part.

use super::inputs::{only_bodies, words};
use super::kind::{Kind, NewStep, Takes};
use crate::built_model::BuiltModel;
use crate::operation::scale::{Scale, ScaleCenter};
use crate::topo::name::TopoRef;
use std::borrow::Cow;
use std::mem::discriminant;

/// An input of a Scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScaleInput {
    Bodies,
    Vertex,
}

impl ScaleInput {
    /// The sentence asking for this input's picks.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Bodies => words::inputs_scale_bodies(),
            Self::Vertex => words::inputs_scale_vertex(),
        }
    }
}

/// The inputs `scale` has, in the order it asks for them.
#[must_use]
pub const fn inputs(scale: &Scale) -> &'static [ScaleInput] {
    match scale.center {
        ScaleCenter::Vertex(_) => &[ScaleInput::Bodies, ScaleInput::Vertex],
        ScaleCenter::Bodies | ScaleCenter::Origin => &[ScaleInput::Bodies],
    }
}

/// The first input `scale` still needs before Accept.
#[must_use]
pub const fn missing(scale: &Scale) -> Option<ScaleInput> {
    if scale.bodies.is_empty() {
        Some(ScaleInput::Bodies)
    } else if matches!(scale.center, ScaleCenter::Vertex(None)) {
        Some(ScaleInput::Vertex)
    } else {
        None
    }
}

/// Starts a new Scale on the only body of `model`, if there is one, until a pick chooses others.
pub fn start(scale: &mut Scale, model: Option<&BuiltModel>) {
    scale.bodies = only_bodies(model);
}

/// Switches what stays in place to that of `center`, keeping the vertex a Scale from one has.
pub fn set_center(scale: &mut Scale, center: &ScaleCenter) {
    if discriminant(&scale.center) != discriminant(center) {
        scale.center = center.clone();
    }
}

/// Scales from `vertex`.
pub fn take_vertex(scale: &mut Scale, vertex: TopoRef) {
    scale.center = ScaleCenter::Vertex(Some(Box::new(vertex)));
}

/// Empties `input`.
pub fn clear(scale: &mut Scale, input: ScaleInput) {
    match input {
        ScaleInput::Bodies => scale.bodies.clear(),
        ScaleInput::Vertex => scale.center = ScaleCenter::Vertex(None),
    }
}

/// A switch of a Scale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScaleSwitch {
    /// What stays in place. A vertex is still to be picked.
    About(ScaleCenter),
}

impl Kind for Scale {
    type Input = ScaleInput;
    type Switch = ScaleSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<ScaleInput> {
        inputs(self).to_vec()
    }

    fn missing(&self, _end_face_pending: bool) -> Option<ScaleInput> {
        missing(self)
    }

    fn hint(&self, input: ScaleInput) -> Cow<'static, str> {
        input.hint().into()
    }

    fn takes(input: ScaleInput) -> Takes {
        match input {
            ScaleInput::Bodies | ScaleInput::Vertex => Takes::Other,
        }
    }

    fn clear(&mut self, input: ScaleInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: ScaleSwitch) {
        match switch {
            ScaleSwitch::About(center) => set_center(self, &center),
        }
    }

    fn start(&mut self, from: &NewStep) {
        start(self, from.model);
    }
}
