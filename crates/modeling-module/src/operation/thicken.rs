//! Thicken steps: picked faces grown into a solid of one thickness.

use crate::operation::extrude::ExtrudeMode;
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thicken {
    pub faces: Vec<TopoRef>,
    /// In mm, out of the body when positive and into it when negative.
    pub thickness: f64,
    pub mode: ExtrudeMode,
}

impl Eq for Thicken {}

impl Hash for Thicken {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.faces.hash(state);
        self.thickness.to_bits().hash(state);
        self.mode.hash(state);
    }
}

impl Default for Thicken {
    fn default() -> Self {
        Self {
            faces: Vec::new(),
            thickness: 1.0,
            mode: ExtrudeMode::Add,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ThickenChange {
    SetFaces(Vec<TopoRef>),
    SetThickness(f64),
    SetMode(ExtrudeMode),
}

impl Eq for ThickenChange {}

impl Hash for ThickenChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetFaces(faces) => faces.hash(state),
            Self::SetThickness(thickness) => thickness.to_bits().hash(state),
            Self::SetMode(mode) => mode.hash(state),
        }
    }
}

impl crate::operation::Operation for Thicken {
    type Change = ThickenChange;

    fn apply_change(&mut self, change: ThickenChange) {
        match change {
            ThickenChange::SetFaces(faces) => self.faces = faces,
            ThickenChange::SetThickness(thickness) => self.thickness = thickness,
            ThickenChange::SetMode(mode) => self.mode = mode,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<ThickenChange> {
        let mut changes = Vec::new();
        if self.faces != target.faces {
            changes.push(ThickenChange::SetFaces(target.faces.clone()));
        }
        if self.thickness.to_bits() != target.thickness.to_bits() {
            changes.push(ThickenChange::SetThickness(target.thickness));
        }
        if self.mode != target.mode {
            changes.push(ThickenChange::SetMode(target.mode));
        }
        changes
    }
}

impl ThickenChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetFaces(_) => "Set faces",
            Self::SetThickness(_) => "Set thickness",
            Self::SetMode(_) => "Set operation",
        }
    }
}
