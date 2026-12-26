//! Scale steps: bodies made larger or smaller by one factor about a point.
//!
//! The bodies keep their identity and the names of their faces and edges, so
//! later steps picked on them follow them.

use crate::body::BodyId;
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// The point that stays in place while the bodies grow or shrink.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ScaleCenter {
    /// The middle of the box around all the bodies together.
    #[default]
    Bodies,
    Origin,
    /// `None` until a vertex is picked.
    Vertex(Option<Box<TopoRef>>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scale {
    pub bodies: Vec<BodyId>,
    pub center: ScaleCenter,
    /// How many times larger the bodies get, the same along every axis.
    pub factor: f64,
}

impl Default for Scale {
    fn default() -> Self {
        Self {
            bodies: Vec::new(),
            center: ScaleCenter::default(),
            factor: 1.0,
        }
    }
}

impl Eq for Scale {}

impl Hash for Scale {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.bodies.hash(state);
        self.center.hash(state);
        self.factor.to_bits().hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ScaleChange {
    SetBodies(Vec<BodyId>),
    SetCenter(ScaleCenter),
    SetFactor(f64),
}

impl Eq for ScaleChange {}

impl Hash for ScaleChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetBodies(bodies) => bodies.hash(state),
            Self::SetCenter(center) => center.hash(state),
            Self::SetFactor(factor) => factor.to_bits().hash(state),
        }
    }
}

impl crate::operation::Operation for Scale {
    type Change = ScaleChange;

    fn apply_change(&mut self, change: ScaleChange) {
        match change {
            ScaleChange::SetBodies(bodies) => self.bodies = bodies,
            ScaleChange::SetCenter(center) => self.center = center,
            ScaleChange::SetFactor(factor) => self.factor = factor,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<ScaleChange> {
        let mut changes = vec![];
        if self.bodies != target.bodies {
            changes.push(ScaleChange::SetBodies(target.bodies.clone()));
        }
        if self.center != target.center {
            changes.push(ScaleChange::SetCenter(target.center.clone()));
        }
        if self.factor.to_bits() != target.factor.to_bits() {
            changes.push(ScaleChange::SetFactor(target.factor));
        }
        changes
    }
}

impl ScaleChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetBodies(_) => "Set bodies",
            Self::SetCenter(_) => "Set scale center",
            Self::SetFactor(_) => "Set scale factor",
        }
    }
}
