//! Combine steps: existing bodies joined, cut or intersected into a target body.

use crate::body::BodyId;
use serde::{Deserialize, Serialize};

/// How a Combine merges its tools into the target.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CombineMode {
    #[default]
    Join,
    Cut,
    /// Keeps the part of the target every tool covers.
    Intersect,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Combine {
    /// The body the result keeps the identity of, `None` until one is picked.
    pub target: Option<BodyId>,
    pub tools: Vec<BodyId>,
    pub mode: CombineMode,
    /// Leaves the tools in the model as they were.
    pub keep_tools: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CombineChange {
    SetTarget(Option<BodyId>),
    SetTools(Vec<BodyId>),
    SetMode(CombineMode),
    SetKeepTools(bool),
}

impl crate::operation::Operation for Combine {
    type Change = CombineChange;

    fn apply_change(&mut self, change: CombineChange) {
        match change {
            CombineChange::SetTarget(target) => self.target = target,
            CombineChange::SetTools(tools) => self.tools = tools,
            CombineChange::SetMode(mode) => self.mode = mode,
            CombineChange::SetKeepTools(keep) => self.keep_tools = keep,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<CombineChange> {
        let mut changes = vec![];
        if self.target != target.target {
            changes.push(CombineChange::SetTarget(target.target.clone()));
        }
        if self.tools != target.tools {
            changes.push(CombineChange::SetTools(target.tools.clone()));
        }
        if self.mode != target.mode {
            changes.push(CombineChange::SetMode(target.mode));
        }
        if self.keep_tools != target.keep_tools {
            changes.push(CombineChange::SetKeepTools(target.keep_tools));
        }
        changes
    }
}

impl CombineChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetTarget(_) => "Set body to keep",
            Self::SetTools(_) => "Set other bodies",
            Self::SetMode(_) => "Set operation",
            Self::SetKeepTools(_) => "Set keep the other bodies",
        }
    }
}
