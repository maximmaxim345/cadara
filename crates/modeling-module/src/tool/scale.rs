//! The inputs of the Scale dialog: its bodies and what stays in place, and how a new Scale starts from
//! the part.

use super::inputs::{only_body, words};
use crate::built_model::BuiltModel;
use crate::operation::scale::{Scale, ScaleCenter};
use crate::topo::name::TopoRef;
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
    scale.bodies = only_body(model)
        .map(|body| body.id.clone())
        .into_iter()
        .collect();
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
