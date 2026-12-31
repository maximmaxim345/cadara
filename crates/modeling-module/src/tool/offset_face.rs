//! How a new Offset face starts from the part and what it takes from its first faces.

use super::faces::within_bends;
use super::last_sizes::StartSizes;
use crate::built_model::BuiltModel;
use crate::operation::offset_face::OffsetFace;

/// Starts a new Offset face with a distance that suits the part.
pub fn start(offset: &mut OffsetFace, from: &StartSizes) {
    offset.offset = from.fraction(0.05).unwrap_or(offset.offset);
}

/// Keeps the distance of a new Offset face from closing a bend of its first faces.
pub fn size_to_faces(offset: &mut OffsetFace, model: &BuiltModel) {
    offset.offset = within_bends(model, &offset.faces, offset.offset);
}
