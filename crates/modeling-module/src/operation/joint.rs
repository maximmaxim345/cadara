//! Joint steps: place one part against another by matching two snap points.
//!
//! The walk resolves both snaps to frames and moves the moving part's rigid
//! group so the frames coincide with their Z axes opposed. A joint between
//! parts already tied together or to ground is solved with every joint on
//! those parts, and Revolute and Slider joints rest at their angle and offset
//! until such a joint turns or slides them.

use crate::operation::pattern::WorldAxis;
use crate::topo::name::TopoRef;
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

/// The part a snap sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PartRef {
    /// The document's own body.
    Own,
    /// The document placed by this insert step.
    Insert(Uuid),
}

/// A point with a Z axis on a part. References to inserted parts use the
/// source document's names and frame.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SnapGeometry {
    /// Center of a planar face, Z along its outward normal.
    FaceCenter(TopoRef),
    /// Center of a circular edge, Z along the circle's axis.
    CircleCenter(TopoRef),
    /// Middle of a straight edge, Z along the edge.
    EdgeMidpoint(TopoRef),
    /// One end of a straight edge, Z along the edge.
    EdgeEnd { edge: TopoRef, end: u8 },
    /// The part's origin, Z along one of its axes.
    Origin { axis: WorldAxis },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Snap {
    pub part: PartRef,
    pub at: SnapGeometry,
    /// The planar face an edge or circle snap was picked on, whose normal is then its Z axis.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<TopoRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Joint {
    pub kind: JointKind,
    /// The first picked snap, `None` until picked.
    pub moving: Option<Box<Snap>>,
    pub fixed: Option<Box<Snap>>,
    /// Shift of the moving snap in the fixed snap's frame.
    pub offset: [f64; 3],
    /// Turn of the moving part about the fixed snap's Z axis.
    pub angle_deg: f64,
    /// Points both Z axes the same way instead of against each other.
    pub flip: bool,
}

impl Eq for Joint {}

impl Hash for Joint {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.kind.hash(state);
        self.moving.hash(state);
        self.fixed.hash(state);
        for c in self.offset.iter().chain([&self.angle_deg]) {
            c.to_bits().hash(state);
        }
        self.flip.hash(state);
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
        }
    }
}

impl crate::operation::Operation for Joint {
    type Change = JointChange;

    fn apply_change(&mut self, change: JointChange) {
        match change {
            JointChange::SetKind(kind) => self.kind = kind,
            JointChange::SetMoving(snap) => self.moving = snap,
            JointChange::SetFixed(snap) => self.fixed = snap,
            JointChange::SetOffset(offset) => self.offset = offset,
            JointChange::SetAngle(angle) => self.angle_deg = angle,
            JointChange::SetFlip(flip) => self.flip = flip,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<JointChange> {
        let mut changes = vec![];
        if self.kind != target.kind {
            changes.push(JointChange::SetKind(target.kind));
        }
        if self.moving != target.moving {
            changes.push(JointChange::SetMoving(target.moving.clone()));
        }
        if self.fixed != target.fixed {
            changes.push(JointChange::SetFixed(target.fixed.clone()));
        }
        if self.offset.map(f64::to_bits) != target.offset.map(f64::to_bits) {
            changes.push(JointChange::SetOffset(target.offset));
        }
        if self.angle_deg.to_bits() != target.angle_deg.to_bits() {
            changes.push(JointChange::SetAngle(target.angle_deg));
        }
        if self.flip != target.flip {
            changes.push(JointChange::SetFlip(target.flip));
        }
        changes
    }
}

impl JointChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetKind(_) => "Set joint motion",
            Self::SetMoving(_) | Self::SetFixed(_) => "Set joint snap",
            Self::SetOffset(_) | Self::SetAngle(_) | Self::SetFlip(_) => "Move joint",
        }
    }
}
