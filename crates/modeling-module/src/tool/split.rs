//! The inputs of the Split dialog: the bodies it cuts and what cuts them, and how a new Split starts
//! from the part.

use super::inputs::{only_bodies, words};
use super::kind::{Kind, NewStep, NoSwitch, Takes};
use crate::built_model::BuiltModel;
use crate::operation::sketch::SketchPlane;
use crate::operation::split::{Split, SplitTool};
use std::borrow::Cow;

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
    split.bodies = only_bodies(model);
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

impl Kind for Split {
    type Input = SplitInput;
    type Switch = NoSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<SplitInput> {
        SplitInput::ALL.to_vec()
    }

    fn missing(&self, _end_face_pending: bool) -> Option<SplitInput> {
        missing(self)
    }

    fn hint(&self, input: SplitInput) -> Cow<'static, str> {
        input.hint().into()
    }

    fn takes(input: SplitInput) -> Takes {
        match input {
            SplitInput::Bodies => Takes::Other,
            SplitInput::Splitter => Takes::Plane,
        }
    }

    fn clear(&mut self, input: SplitInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: NoSwitch) {
        match switch {}
    }

    fn take_plane(&mut self, input: SplitInput, plane: SketchPlane, _model: &BuiltModel) {
        if input == SplitInput::Splitter {
            take_plane(self, plane);
        }
    }

    fn start(&mut self, from: &NewStep) {
        start(self, from.model);
    }
}
