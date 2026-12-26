//! Combine steps: existing bodies joined, cut or intersected into a target body.

use crate::body::BodyId;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// How a Combine merges its tools into the target.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CombineMode {
    #[default]
    Join,
    Cut,
    /// Keeps the part of the target every tool covers.
    Intersect,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Combine {
    /// The body the result keeps the identity of, `None` until one is picked.
    pub target: Option<BodyId>,
    pub tools: Vec<BodyId>,
    pub mode: CombineMode,
    /// Leaves the tools in the model as they were.
    pub keep_tools: bool,
    /// How far the tools grow on every side before a Cut, in mm. Kept under every mode, read only under
    /// [`CombineMode::Cut`].
    #[serde(skip_serializing_if = "is_zero")]
    pub gap: f64,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
const fn is_zero(gap: &f64) -> bool {
    gap.to_bits() == 0
}

impl Combine {
    /// How far the tools grow before they cut, 0 under the modes without a gap.
    #[must_use]
    pub const fn growth(&self) -> f64 {
        match self.mode {
            CombineMode::Cut => self.gap,
            CombineMode::Join | CombineMode::Intersect => 0.0,
        }
    }
}

impl Eq for Combine {}

impl Hash for Combine {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.target.hash(state);
        self.tools.hash(state);
        self.mode.hash(state);
        self.keep_tools.hash(state);
        if !is_zero(&self.gap) {
            self.gap.to_bits().hash(state);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CombineChange {
    SetTarget(Option<BodyId>),
    SetTools(Vec<BodyId>),
    SetMode(CombineMode),
    SetKeepTools(bool),
    SetGap(f64),
}

impl Eq for CombineChange {}

impl Hash for CombineChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetTarget(target) => target.hash(state),
            Self::SetTools(tools) => tools.hash(state),
            Self::SetMode(mode) => mode.hash(state),
            Self::SetKeepTools(keep) => keep.hash(state),
            Self::SetGap(gap) => gap.to_bits().hash(state),
        }
    }
}

impl crate::operation::Operation for Combine {
    type Change = CombineChange;

    fn apply_change(&mut self, change: CombineChange) {
        match change {
            CombineChange::SetTarget(target) => self.target = target,
            CombineChange::SetTools(tools) => self.tools = tools,
            CombineChange::SetMode(mode) => self.mode = mode,
            CombineChange::SetKeepTools(keep) => self.keep_tools = keep,
            CombineChange::SetGap(gap) => self.gap = gap,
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
        if self.gap.to_bits() != target.gap.to_bits() {
            changes.push(CombineChange::SetGap(target.gap));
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
            Self::SetGap(_) => "Set gap",
        }
    }
}
