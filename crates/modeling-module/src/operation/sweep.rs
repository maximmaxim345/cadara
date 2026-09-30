//! Sweep steps: sweep profile regions along one path entity.
//!
//! Caps reuse the extrude cap tags; side faces carry [`NameTag::SweepSide`]
//! combining the profile fragment with the path fragment.
//!
//! [`NameTag::SweepSide`]: crate::topo::name::NameTag::SweepSide

use super::extrude::{ExtrudeMode, RegionSelection};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sweep {
    pub profile_sketch: Uuid,
    pub regions: RegionSelection,
    pub path_sketch: Uuid,
    /// Sketch entity swept along, in the path sketch, `None` until picked.
    pub path_entity: Option<Uuid>,
    pub mode: ExtrudeMode,
}

impl Eq for Sweep {}

impl Hash for Sweep {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.profile_sketch.hash(state);
        self.regions.hash(state);
        self.path_sketch.hash(state);
        self.path_entity.hash(state);
        self.mode.hash(state);
    }
}

impl Default for Sweep {
    fn default() -> Self {
        Self {
            profile_sketch: Uuid::nil(),
            regions: RegionSelection::All,
            path_sketch: Uuid::nil(),
            path_entity: None,
            mode: ExtrudeMode::Add,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SweepChange {
    SetProfileSketch(Uuid),
    SetRegions(RegionSelection),
    SetPathSketch(Uuid),
    SetPathEntity(Option<Uuid>),
    SetMode(ExtrudeMode),
}

impl crate::operation::Operation for Sweep {
    type Change = SweepChange;

    fn apply_change(&mut self, change: SweepChange) {
        match change {
            SweepChange::SetProfileSketch(id) => self.profile_sketch = id,
            SweepChange::SetRegions(r) => self.regions = r,
            SweepChange::SetPathSketch(id) => self.path_sketch = id,
            SweepChange::SetPathEntity(id) => self.path_entity = id,
            SweepChange::SetMode(m) => self.mode = m,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<SweepChange> {
        let mut changes = vec![];
        if self.profile_sketch != target.profile_sketch {
            changes.push(SweepChange::SetProfileSketch(target.profile_sketch));
        }
        if self.regions != target.regions {
            changes.push(SweepChange::SetRegions(target.regions.clone()));
        }
        if self.path_sketch != target.path_sketch {
            changes.push(SweepChange::SetPathSketch(target.path_sketch));
        }
        if self.path_entity != target.path_entity {
            changes.push(SweepChange::SetPathEntity(target.path_entity));
        }
        if self.mode != target.mode {
            changes.push(SweepChange::SetMode(target.mode));
        }
        changes
    }
}

impl SweepChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetProfileSketch(_) => "Set profile sketch",
            Self::SetRegions(_) => "Set regions",
            Self::SetPathSketch(_) => "Set path sketch",
            Self::SetPathEntity(_) => "Set path",
            Self::SetMode(_) => "Set mode",
        }
    }
}
