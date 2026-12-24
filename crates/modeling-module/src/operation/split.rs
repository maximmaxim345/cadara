//! Split steps: bodies cut in two by a plane or a face, every piece staying in the model.

use crate::body::BodyId;
use crate::operation::sketch::Plane;
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// What a Split cuts its bodies with.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SplitTool {
    World(Plane),
    Datum(Uuid),
    /// The whole surface a flat or curved face lies on.
    Face(Box<TopoRef>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Split {
    pub bodies: Vec<BodyId>,
    /// `None` until one is picked.
    pub tool: Option<SplitTool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SplitChange {
    SetBodies(Vec<BodyId>),
    SetTool(Option<SplitTool>),
}

impl crate::operation::Operation for Split {
    type Change = SplitChange;

    fn apply_change(&mut self, change: SplitChange) {
        match change {
            SplitChange::SetBodies(bodies) => self.bodies = bodies,
            SplitChange::SetTool(tool) => self.tool = tool,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<SplitChange> {
        let mut changes = vec![];
        if self.bodies != target.bodies {
            changes.push(SplitChange::SetBodies(target.bodies.clone()));
        }
        if self.tool != target.tool {
            changes.push(SplitChange::SetTool(target.tool.clone()));
        }
        changes
    }
}

impl SplitChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetBodies(_) => "Set bodies",
            Self::SetTool(_) => "Set what to split with",
        }
    }
}
