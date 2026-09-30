//! Loft steps: skin a solid through ordered section sketches.
//!
//! Each section sketch must contain exactly one region. Caps reuse the
//! extrude cap tags; lateral faces carry [`NameTag::LoftSide`] combining
//! the section ordinal with the section's profile fragment.
//!
//! [`NameTag::LoftSide`]: crate::topo::name::NameTag::LoftSide

use super::extrude::ExtrudeMode;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Loft {
    /// Section sketch step ids, in loft order.
    pub sections: Vec<Uuid>,
    pub mode: ExtrudeMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LoftChange {
    SetSections(Vec<Uuid>),
    SetMode(ExtrudeMode),
}

impl crate::operation::Operation for Loft {
    type Change = LoftChange;

    fn apply_change(&mut self, change: LoftChange) {
        match change {
            LoftChange::SetSections(s) => self.sections = s,
            LoftChange::SetMode(m) => self.mode = m,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<LoftChange> {
        let mut changes = vec![];
        if self.sections != target.sections {
            changes.push(LoftChange::SetSections(target.sections.clone()));
        }
        if self.mode != target.mode {
            changes.push(LoftChange::SetMode(target.mode));
        }
        changes
    }
}

impl LoftChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetSections(_) => "Set sections",
            Self::SetMode(_) => "Set mode",
        }
    }
}
