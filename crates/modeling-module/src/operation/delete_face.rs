//! Delete face steps: picked faces removed from a body, the faces around them grown back together.

use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct DeleteFace {
    pub faces: Vec<TopoRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeleteFaceChange {
    SetFaces(Vec<TopoRef>),
}

impl crate::operation::Operation for DeleteFace {
    type Change = DeleteFaceChange;

    fn apply_change(&mut self, change: DeleteFaceChange) {
        match change {
            DeleteFaceChange::SetFaces(faces) => self.faces = faces,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<DeleteFaceChange> {
        if self.faces == target.faces {
            Vec::new()
        } else {
            vec![DeleteFaceChange::SetFaces(target.faces.clone())]
        }
    }
}

impl DeleteFaceChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetFaces(_) => "Set faces",
        }
    }
}
