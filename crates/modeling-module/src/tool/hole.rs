//! The inputs of the Hole dialog that Accept waits for.

use crate::operation::hole::Hole;

/// An input Accept waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoleInput {
    Centers,
    EndFace,
}

/// The first input `hole` still needs before Accept, `end_face_pending` while To face waits
/// for its pick.
#[must_use]
pub fn missing(hole: &Hole, end_face_pending: bool) -> Option<HoleInput> {
    if !hole.is_placed() {
        Some(HoleInput::Centers)
    } else if end_face_pending && !hole.extent.ends_on_face_or_datum() {
        Some(HoleInput::EndFace)
    } else {
        None
    }
}
