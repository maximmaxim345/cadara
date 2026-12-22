use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fillet {
    pub radius: f64,
    pub target: FilletTarget,
}

impl Eq for Fillet {}

impl Hash for Fillet {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.radius.to_bits().hash(state);
        self.target.hash(state);
    }
}

impl Fillet {
    #[must_use]
    pub const fn new(radius: f64, target: FilletTarget) -> Self {
        Self { radius, target }
    }

    /// A chamfer of the same edges with the radius as its distance, `None` for a target a chamfer can't hold.
    #[must_use]
    pub fn to_chamfer(&self) -> Option<crate::operation::chamfer::Chamfer> {
        let FilletTarget::Edges(edges) = &self.target else {
            return None;
        };
        Some(crate::operation::chamfer::Chamfer {
            distance: self.radius,
            target: crate::operation::chamfer::ChamferTarget::Edges(edges.clone()),
        })
    }
}

impl Default for Fillet {
    fn default() -> Self {
        // No target yet: a freshly added fillet stays inert until the user
        // picks edges, so the pickable edges remain the upstream ones.
        Self::new(0.1, FilletTarget::Edges(Vec::new()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FilletTarget {
    WholeBody,
    /// All edges of the referenced face. Boxed: a face reference dwarfs the other variants.
    Face(Box<TopoRef>),
    Edges(Vec<TopoRef>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FilletChange {
    SetRadius(f64),
    SetTarget(FilletTarget),
}

impl Eq for FilletChange {}

impl Hash for FilletChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetRadius(r) => {
                0u8.hash(state);
                r.to_bits().hash(state);
            }
            Self::SetTarget(t) => {
                1u8.hash(state);
                t.hash(state);
            }
        }
    }
}

impl crate::operation::Operation for Fillet {
    type Change = FilletChange;

    fn apply_change(&mut self, change: FilletChange) {
        match change {
            FilletChange::SetRadius(r) => self.radius = r,
            FilletChange::SetTarget(t) => self.target = t,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<FilletChange> {
        let mut changes = vec![];
        if self.radius.to_bits() != target.radius.to_bits() {
            changes.push(FilletChange::SetRadius(target.radius));
        }
        if self.target != target.target {
            changes.push(FilletChange::SetTarget(target.target.clone()));
        }
        changes
    }
}

impl FilletChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetRadius(_) => "Set radius",
            Self::SetTarget(_) => "Set target",
        }
    }
}
