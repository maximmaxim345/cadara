//! The inputs of the Hole dialog.

use super::last_sizes::{LastHole, StartSizes};
use crate::operation::extrude::ExtrudeExtent;
use crate::operation::hole::Hole;

/// An input of a Hole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoleInput {
    Centers,
    /// The straight edges a hole on a flat face keeps its distance from, which may stay empty.
    References,
    EndFace,
}

impl HoleInput {
    /// The sentence asking for this input's picks.
    #[must_use]
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Centers => "Pick a flat face, a cylinder or sketch points for the hole.",
            Self::References => "Pick up to two straight edges to place the hole from.",
            Self::EndFace => "Pick the face or plane to drill to.",
        }
    }
}

/// The inputs `hole` has, in the order it asks for them, `end_face_pending` while To face waits
/// for its pick.
#[must_use]
pub fn inputs(hole: &Hole, end_face_pending: bool) -> Vec<HoleInput> {
    let mut inputs = vec![HoleInput::Centers];
    if hole.face_plane().is_some() {
        inputs.push(HoleInput::References);
    }
    if end_face_pending || hole.extent.ends_on_face_or_datum() {
        inputs.push(HoleInput::EndFace);
    }
    inputs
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

/// Starts a new Hole like the one accepted last, else a plain one, placed nowhere yet.
pub fn start(hole: &mut Hole, from: &StartSizes) {
    *hole = from.last.hole.as_ref().map_or_else(
        || Hole::new(from.rounding.size(5.0, 0.25)),
        LastHole::started,
    );
}

/// Takes everything away that says where `hole` drills but its plane.
pub fn unplace(hole: &mut Hole) {
    hole.centers.clear();
    hole.points = None;
    hole.references.clear();
    hole.concentric = None;
    hole.cylinder = None;
}

/// Empties `input`. Without its End face a Hole goes through all.
pub fn clear(hole: &mut Hole, input: HoleInput) {
    match input {
        HoleInput::Centers => unplace(hole),
        HoleInput::References => hole.references.clear(),
        HoleInput::EndFace if hole.extent.ends_on_face_or_datum() => {
            hole.extent = ExtrudeExtent::ThroughAll;
        }
        HoleInput::EndFace => {}
    }
}
