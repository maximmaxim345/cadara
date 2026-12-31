//! The inputs of the Split dialog: the bodies it cuts and what cuts them, and how a new Split starts
//! from the part.

use super::inputs::{only_body, words};
use crate::built_model::BuiltModel;
use crate::operation::sketch::SketchPlane;
use crate::operation::split::{Split, SplitTool};

/// An input of a Split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitInput {
    Bodies,
    Splitter,
}

impl SplitInput {
    /// Every input, in the order the step asks for them.
    pub const ALL: [Self; 2] = [Self::Bodies, Self::Splitter];

    /// The sentence asking for this input's picks.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Bodies => words::inputs_split_bodies(),
            Self::Splitter => words::inputs_split_splitter(),
        }
    }
}

/// The first input `split` still needs before Accept.
#[must_use]
pub const fn missing(split: &Split) -> Option<SplitInput> {
    if split.bodies.is_empty() {
        Some(SplitInput::Bodies)
    } else if split.tool.is_none() {
        Some(SplitInput::Splitter)
    } else {
        None
    }
}

/// Starts a new Split on the only body of `model`, if there is one, until a pick chooses others.
pub fn start(split: &mut Split, model: Option<&BuiltModel>) {
    split.bodies = only_body(model)
        .map(|body| body.id.clone())
        .into_iter()
        .collect();
}

/// Cuts with `plane`, whose offset a Split has no use for.
pub fn take_plane(split: &mut Split, plane: SketchPlane) {
    match plane {
        SketchPlane::World(plane) => split.tool = Some(SplitTool::World(plane)),
        SketchPlane::Offset { base, .. } => take_plane(split, *base),
        SketchPlane::Datum(id) => split.tool = Some(SplitTool::Datum(id)),
        SketchPlane::Face { reference, .. } => split.tool = Some(SplitTool::Face(reference)),
    }
}

/// Empties `input`.
pub fn clear(split: &mut Split, input: SplitInput) {
    match input {
        SplitInput::Bodies => split.bodies.clear(),
        SplitInput::Splitter => split.tool = None,
    }
}
