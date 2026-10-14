//! Joints: one instance placed against another by matching two snap points.

use modeling_module::operation::joint::SnapGeometry;
use modeling_module::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum JointKind {
    #[default]
    Rigid,
    Revolute,
    Slider,
}

/// A point with a Z axis on one instance, named in the instance's source.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Snap {
    pub instance: Uuid,
    pub at: SnapGeometry,
    /// The planar face an edge or circle snap was picked on, whose normal is then its Z axis.
    pub on: Option<TopoRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Joint {
    pub id: Uuid,
    pub name: String,
    pub kind: JointKind,
    /// The first picked snap, `None` until picked.
    pub moving: Option<Box<Snap>>,
    pub fixed: Option<Box<Snap>>,
    /// Shift of the moving snap in the fixed snap's frame.
    pub offset: [f64; 3],
    /// Turn of the moving instance about the fixed snap's Z axis.
    pub angle_deg: f64,
    /// Points both Z axes the same way instead of against each other.
    pub flip: bool,
}

impl Eq for Joint {}

impl Hash for Joint {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.name.hash(state);
        self.kind.hash(state);
        self.moving.hash(state);
        self.fixed.hash(state);
        for c in self.offset.iter().chain([&self.angle_deg]) {
            c.to_bits().hash(state);
        }
        self.flip.hash(state);
    }
}

impl Joint {
    /// Whether a snap of the joint sits on `instance`.
    #[must_use]
    pub fn uses(&self, instance: Uuid) -> bool {
        [&self.moving, &self.fixed]
            .into_iter()
            .flatten()
            .any(|snap| snap.instance == instance)
    }

    pub fn apply_change(&mut self, change: JointChange) {
        match change {
            JointChange::SetKind(kind) => self.kind = kind,
            JointChange::SetMoving(snap) => self.moving = snap,
            JointChange::SetFixed(snap) => self.fixed = snap,
            JointChange::SetOffset(offset) => self.offset = offset,
            JointChange::SetAngle(angle) => self.angle_deg = angle,
            JointChange::SetFlip(flip) => self.flip = flip,
            JointChange::Rename(name) => self.name = name,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum JointChange {
    SetKind(JointKind),
    SetMoving(Option<Box<Snap>>),
    SetFixed(Option<Box<Snap>>),
    SetOffset([f64; 3]),
    SetAngle(f64),
    SetFlip(bool),
    Rename(String),
}

impl Eq for JointChange {}

impl Hash for JointChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetKind(kind) => kind.hash(state),
            Self::SetMoving(snap) | Self::SetFixed(snap) => snap.hash(state),
            Self::SetOffset(offset) => offset.iter().for_each(|c| c.to_bits().hash(state)),
            Self::SetAngle(angle) => angle.to_bits().hash(state),
            Self::SetFlip(flip) => flip.hash(state),
            Self::Rename(name) => name.hash(state),
        }
    }
}
