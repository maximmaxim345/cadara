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
}
