//! The inputs of the Draft dialog: the faces it tilts and the plane they tilt about.

use super::inputs::words;
use crate::operation::draft::DraftFaces;
use crate::operation::sketch::SketchPlane;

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
