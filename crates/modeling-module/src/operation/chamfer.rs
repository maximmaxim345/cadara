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

impl Default for Chamfer {
    fn default() -> Self {
        Self {
            distance: 0.1,
            target: ChamferTarget::Edges(Vec::new()),
        }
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
}
