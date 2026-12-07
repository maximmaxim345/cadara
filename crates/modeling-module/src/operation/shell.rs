//! Shell steps: hollow the body, removing picked faces as openings.

use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shell {
    /// Signed wall thickness. Negative hollows inward.
    pub thickness: f64,
    pub faces: Vec<TopoRef>,
}

impl Eq for Shell {}

impl Hash for Shell {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.thickness.to_bits().hash(state);
        self.faces.hash(state);
    }
}

impl Default for Shell {
    fn default() -> Self {
        Self {
            thickness: -0.1,
            faces: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ShellChange {
    SetThickness(f64),
    SetFaces(Vec<TopoRef>),
}

impl Eq for ShellChange {}

impl Hash for ShellChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetThickness(t) => {
                0u8.hash(state);
                t.to_bits().hash(state);
            }
            Self::SetFaces(f) => {
                1u8.hash(state);
                f.hash(state);
            }
        }
    }
}

impl crate::operation::Operation for Shell {
    type Change = ShellChange;

    fn apply_change(&mut self, change: ShellChange) {
        match change {
            ShellChange::SetThickness(t) => self.thickness = t,
            ShellChange::SetFaces(f) => self.faces = f,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<ShellChange> {
        let mut changes = vec![];
        if self.thickness.to_bits() != target.thickness.to_bits() {
            changes.push(ShellChange::SetThickness(target.thickness));
        }
        if self.faces != target.faces {
            changes.push(ShellChange::SetFaces(target.faces.clone()));
        }
        changes
    }
}

impl ShellChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetThickness(_) => "Set thickness",
            Self::SetFaces(_) => "Set faces",
        }
    }
}
