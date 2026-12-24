//! Draft steps: picked faces tilted about a neutral plane, as a mold needs them.

use crate::operation::sketch::SketchPlane;
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftFaces {
    pub faces: Vec<TopoRef>,
    /// The plane the faces turn about, which faces the way the body is pulled, `None` until one is picked.
    pub neutral: Option<SketchPlane>,
    /// Pulls against the way the neutral plane faces.
    pub flipped: bool,
    /// The slope of the faces from the pull direction in radians. Positive narrows the body along the pull.
    pub angle: f64,
}

impl Eq for DraftFaces {}

impl Hash for DraftFaces {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.faces.hash(state);
        self.neutral.hash(state);
        self.flipped.hash(state);
        self.angle.to_bits().hash(state);
    }
}

impl Default for DraftFaces {
    fn default() -> Self {
        Self {
            faces: Vec::new(),
            neutral: None,
            flipped: false,
            angle: 3f64.to_radians(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DraftFacesChange {
    SetFaces(Vec<TopoRef>),
    SetNeutral(Option<SketchPlane>),
    SetFlipped(bool),
    SetAngle(f64),
}

impl Eq for DraftFacesChange {}

impl Hash for DraftFacesChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetFaces(faces) => faces.hash(state),
            Self::SetNeutral(plane) => plane.hash(state),
            Self::SetFlipped(flipped) => flipped.hash(state),
            Self::SetAngle(angle) => angle.to_bits().hash(state),
        }
    }
}

impl crate::operation::Operation for DraftFaces {
    type Change = DraftFacesChange;

    fn apply_change(&mut self, change: DraftFacesChange) {
        match change {
            DraftFacesChange::SetFaces(faces) => self.faces = faces,
            DraftFacesChange::SetNeutral(plane) => self.neutral = plane,
            DraftFacesChange::SetFlipped(flipped) => self.flipped = flipped,
            DraftFacesChange::SetAngle(angle) => self.angle = angle,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<DraftFacesChange> {
        let mut changes = vec![];
        if self.faces != target.faces {
            changes.push(DraftFacesChange::SetFaces(target.faces.clone()));
        }
        if self.neutral != target.neutral {
            changes.push(DraftFacesChange::SetNeutral(target.neutral.clone()));
        }
        if self.flipped != target.flipped {
            changes.push(DraftFacesChange::SetFlipped(target.flipped));
        }
        if self.angle.to_bits() != target.angle.to_bits() {
            changes.push(DraftFacesChange::SetAngle(target.angle));
        }
        changes
    }
}

impl DraftFacesChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetFaces(_) => "Set faces",
            Self::SetNeutral(_) => "Set neutral plane",
            Self::SetFlipped(_) => "Flip pull direction",
            Self::SetAngle(_) => "Set angle",
        }
    }
}
