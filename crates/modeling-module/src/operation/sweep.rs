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
    /// Sketch entity swept along, in the path sketch.
    pub path_entity: Uuid,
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
            path_entity: Uuid::nil(),
            mode: ExtrudeMode::Add,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SweepChange {
    SetProfileSketch(Uuid),
    SetRegions(RegionSelection),
    SetPathSketch(Uuid),
    SetPathEntity(Uuid),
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
}
