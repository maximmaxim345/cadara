//! The inputs of the Draft dialog: the faces it tilts and the plane they tilt about.

use super::inputs::words;
use super::kind::{Kind, Takes};
use crate::built_model::BuiltModel;
use crate::operation::draft::DraftFaces;
use crate::operation::sketch::SketchPlane;
use crate::topo::name::TopoRef;
use std::borrow::Cow;

/// An input of a Draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftInput {
    Faces,
    Neutral,
}

impl DraftInput {
    /// Every input, in the order the step asks for them.
    pub const ALL: [Self; 2] = [Self::Faces, Self::Neutral];

    /// The sentence asking for this input's picks.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Faces => words::inputs_draft_faces(),
            Self::Neutral => words::inputs_draft_neutral(),
        }
    }
}

/// The first input `draft` still needs before Accept.
#[must_use]
pub const fn missing(draft: &DraftFaces) -> Option<DraftInput> {
    if draft.faces.is_empty() {
        Some(DraftInput::Faces)
    } else if draft.neutral.is_none() {
        Some(DraftInput::Neutral)
    } else {
        None
    }
}

/// Tilts the faces about `plane`. Another plane faces another way, so Flip starts off like on another axis.
pub fn take_neutral(draft: &mut DraftFaces, plane: SketchPlane) {
    draft.flipped &= draft.neutral.as_ref() == Some(&plane);
    draft.neutral = Some(plane);
}

/// Empties `input`.
pub fn clear(draft: &mut DraftFaces, input: DraftInput) {
    match input {
        DraftInput::Faces => draft.faces.clear(),
        DraftInput::Neutral => draft.neutral = None,
    }
}

/// A switch of a Draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftSwitch {
    /// Tilts the faces the other way.
    Flipped(bool),
}

impl Kind for DraftFaces {
    type Input = DraftInput;
    type Switch = DraftSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<DraftInput> {
        DraftInput::ALL.to_vec()
    }

    fn missing(&self, _end_face_pending: bool) -> Option<DraftInput> {
        missing(self)
    }

    fn hint(&self, input: DraftInput) -> Cow<'static, str> {
        input.hint().into()
    }

    fn takes(input: DraftInput) -> Takes {
        match input {
            DraftInput::Faces => Takes::Faces,
            DraftInput::Neutral => Takes::Plane,
        }
    }

    fn clear(&mut self, input: DraftInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: DraftSwitch) {
        match switch {
            DraftSwitch::Flipped(flipped) => self.flipped = flipped,
        }
    }

    fn held(&self, input: DraftInput) -> &[TopoRef] {
        match input {
            DraftInput::Faces => &self.faces,
            DraftInput::Neutral => &[],
        }
    }

    fn take(&mut self, input: DraftInput, refs: Vec<TopoRef>) {
        if input == DraftInput::Faces {
            self.faces = refs;
        }
    }

    fn take_plane(&mut self, input: DraftInput, plane: SketchPlane, _model: &BuiltModel) {
        if input == DraftInput::Neutral {
            take_neutral(self, plane);
        }
    }
}
