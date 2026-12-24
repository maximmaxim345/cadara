//! Offset face steps: picked faces moved along their normals, the faces around them following.

use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OffsetFace {
    pub faces: Vec<TopoRef>,
    /// How far the faces move in mm, out of the body when positive and into it when negative.
    pub offset: f64,
}

impl Eq for OffsetFace {}

impl Hash for OffsetFace {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.faces.hash(state);
        self.offset.to_bits().hash(state);
    }
}

impl Default for OffsetFace {
    fn default() -> Self {
        Self {
            faces: Vec::new(),
            offset: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum OffsetFaceChange {
    SetFaces(Vec<TopoRef>),
    SetOffset(f64),
}

impl Eq for OffsetFaceChange {}

impl Hash for OffsetFaceChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetFaces(faces) => faces.hash(state),
            Self::SetOffset(offset) => offset.to_bits().hash(state),
        }
    }
}

impl crate::operation::Operation for OffsetFace {
    type Change = OffsetFaceChange;

    fn apply_change(&mut self, change: OffsetFaceChange) {
        match change {
            OffsetFaceChange::SetFaces(faces) => self.faces = faces,
            OffsetFaceChange::SetOffset(offset) => self.offset = offset,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<OffsetFaceChange> {
        let mut changes = Vec::new();
        if self.faces != target.faces {
            changes.push(OffsetFaceChange::SetFaces(target.faces.clone()));
        }
        if self.offset.to_bits() != target.offset.to_bits() {
            changes.push(OffsetFaceChange::SetOffset(target.offset));
        }
        changes
    }
}

impl OffsetFaceChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetFaces(_) => "Set faces",
            Self::SetOffset(_) => "Set offset",
        }
    }
}
