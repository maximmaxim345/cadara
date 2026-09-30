//! Datum plane steps: reusable work planes derived from other planes.

use super::sketch::SketchPlane;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// A named work plane: a base plane moved along its normal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DatumPlane {
    pub base: SketchPlane,
    pub offset: f64,
}

impl Default for DatumPlane {
    fn default() -> Self {
        Self {
            base: SketchPlane::default(),
            offset: 0.0,
        }
    }
}

impl Eq for DatumPlane {}

impl Hash for DatumPlane {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.base.hash(state);
        self.offset.to_bits().hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DatumChange {
    /// Boxed: a sketch plane dwarfs the offset variant.
    SetBase(Box<SketchPlane>),
    SetOffset(f64),
}

impl Eq for DatumChange {}

impl Hash for DatumChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetBase(base) => {
                0u8.hash(state);
                base.hash(state);
            }
            Self::SetOffset(offset) => {
                1u8.hash(state);
                offset.to_bits().hash(state);
            }
        }
    }
}

impl crate::operation::Operation for DatumPlane {
    type Change = DatumChange;

    fn apply_change(&mut self, change: DatumChange) {
        match change {
            DatumChange::SetBase(base) => self.base = *base,
            DatumChange::SetOffset(offset) => self.offset = offset,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<DatumChange> {
        let mut changes = vec![];
        if self.base != target.base {
            changes.push(DatumChange::SetBase(Box::new(target.base.clone())));
        }
        if self.offset.to_bits() != target.offset.to_bits() {
            changes.push(DatumChange::SetOffset(target.offset));
        }
        changes
    }
}

impl DatumChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetBase(_) => "Set base",
            Self::SetOffset(_) => "Set offset",
        }
    }
}
