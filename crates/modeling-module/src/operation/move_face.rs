//! Move face steps: picked faces moved along an axis or turned around one, the faces around them following.

use super::pattern::Axis;
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MoveFace {
    pub faces: Vec<TopoRef>,
    /// What the faces move along or turn around, `None` until picked.
    pub axis: Option<Axis>,
    pub kind: MoveFaceKind,
    /// How far the faces move along the axis in mm, kept while they turn.
    pub distance: f64,
    /// How far the faces turn around the axis in radians, kept while they move along it.
    pub angle: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MoveFaceKind {
    #[default]
    Along,
    Turn,
}

impl Eq for MoveFace {}

impl Hash for MoveFace {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.faces.hash(state);
        self.axis.hash(state);
        self.kind.hash(state);
        self.distance.to_bits().hash(state);
        self.angle.to_bits().hash(state);
    }
}

impl Default for MoveFace {
    fn default() -> Self {
        Self {
            faces: Vec::new(),
            axis: None,
            kind: MoveFaceKind::Along,
            distance: 1.0,
            angle: std::f64::consts::PI / 18.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MoveFaceChange {
    SetFaces(Vec<TopoRef>),
    SetAxis(Option<Axis>),
    SetKind(MoveFaceKind),
    SetDistance(f64),
    SetAngle(f64),
}

impl Eq for MoveFaceChange {}

impl Hash for MoveFaceChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetFaces(faces) => faces.hash(state),
            Self::SetAxis(axis) => axis.hash(state),
            Self::SetKind(kind) => kind.hash(state),
            Self::SetDistance(value) | Self::SetAngle(value) => value.to_bits().hash(state),
        }
    }
}

impl crate::operation::Operation for MoveFace {
    type Change = MoveFaceChange;

    fn apply_change(&mut self, change: MoveFaceChange) {
        match change {
            MoveFaceChange::SetFaces(faces) => self.faces = faces,
            MoveFaceChange::SetAxis(axis) => self.axis = axis,
            MoveFaceChange::SetKind(kind) => self.kind = kind,
            MoveFaceChange::SetDistance(distance) => self.distance = distance,
            MoveFaceChange::SetAngle(angle) => self.angle = angle,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<MoveFaceChange> {
        let mut changes = Vec::new();
        if self.faces != target.faces {
            changes.push(MoveFaceChange::SetFaces(target.faces.clone()));
        }
        if self.axis != target.axis {
            changes.push(MoveFaceChange::SetAxis(target.axis.clone()));
        }
        if self.kind != target.kind {
            changes.push(MoveFaceChange::SetKind(target.kind));
        }
        if self.distance.to_bits() != target.distance.to_bits() {
            changes.push(MoveFaceChange::SetDistance(target.distance));
        }
        if self.angle.to_bits() != target.angle.to_bits() {
            changes.push(MoveFaceChange::SetAngle(target.angle));
        }
        changes
    }
}

impl MoveFaceChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetFaces(_) => "Set faces",
            Self::SetAxis(_) => "Set axis",
            Self::SetKind(_) => "Set type",
            Self::SetDistance(_) => "Set distance",
            Self::SetAngle(_) => "Set angle",
        }
    }
}
