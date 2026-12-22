//! Chamfer steps: flatten picked edges by a distance.

use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chamfer {
    pub distance: f64,
    pub target: ChamferTarget,
}

impl Eq for Chamfer {}

impl Hash for Chamfer {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.distance.to_bits().hash(state);
        self.target.hash(state);
    }
}

impl Chamfer {
    /// A chamfer cutting both faces beside its edges by `distance`.
    #[must_use]
    pub const fn new(distance: f64, target: ChamferTarget) -> Self {
        Self { distance, target }
    }

    /// A fillet of the same edges with the distance as its radius.
    #[must_use]
    pub fn to_fillet(&self) -> crate::operation::fillet::Fillet {
        let ChamferTarget::Edges(edges) = &self.target;
        crate::operation::fillet::Fillet::new(
            self.distance,
            crate::operation::fillet::FilletTarget::Edges(edges.clone()),
        )
    }
}

impl Default for Chamfer {
    fn default() -> Self {
        Self::new(0.1, ChamferTarget::Edges(Vec::new()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChamferTarget {
    Edges(Vec<TopoRef>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ChamferChange {
    SetDistance(f64),
    SetTarget(ChamferTarget),
}

impl Eq for ChamferChange {}

impl Hash for ChamferChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetDistance(d) => {
                0u8.hash(state);
                d.to_bits().hash(state);
            }
            Self::SetTarget(t) => {
                1u8.hash(state);
                t.hash(state);
            }
        }
    }
}

impl crate::operation::Operation for Chamfer {
    type Change = ChamferChange;

    fn apply_change(&mut self, change: ChamferChange) {
        match change {
            ChamferChange::SetDistance(d) => self.distance = d,
            ChamferChange::SetTarget(t) => self.target = t,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<ChamferChange> {
        let mut changes = vec![];
        if self.distance.to_bits() != target.distance.to_bits() {
            changes.push(ChamferChange::SetDistance(target.distance));
        }
        if self.target != target.target {
            changes.push(ChamferChange::SetTarget(target.target.clone()));
        }
        changes
    }
}

impl ChamferChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetDistance(_) => "Set distance",
            Self::SetTarget(_) => "Set target",
        }
    }
}
