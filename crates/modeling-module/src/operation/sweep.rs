//! Sweep steps: sweep profile regions along a chain of path entities.

use super::extrude::{ExtrudeMode, RegionSelection};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sweep {
    pub profile_sketch: Uuid,
    pub regions: RegionSelection,
    pub path_sketch: Uuid,
    /// Sketch entities swept along, in the path sketch, joined end to end. Empty until picked.
    pub path: Vec<Uuid>,
    /// Whether a click in the Path field picks the clicked curve's whole tangent chain.
    #[serde(default = "picks_chains")]
    pub chain: bool,
    pub mode: ExtrudeMode,
    /// Names the cap on the profile's plane the start, else the cap where the path starts, as a sweep saved without this field does.
    #[serde(default)]
    pub start_on_profile: bool,
}

impl Default for Sweep {
    fn default() -> Self {
        Self {
            profile_sketch: Uuid::nil(),
            regions: RegionSelection::All,
            path_sketch: Uuid::nil(),
            path: Vec::new(),
            chain: true,
            mode: ExtrudeMode::Add,
            start_on_profile: true,
        }
    }
}

const fn picks_chains() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SweepChange {
    SetProfileSketch(Uuid),
    SetRegions(RegionSelection),
    SetPathSketch(Uuid),
    SetPath(Vec<Uuid>),
    SetChain(bool),
    SetMode(ExtrudeMode),
}

impl crate::operation::Operation for Sweep {
    type Change = SweepChange;

    fn apply_change(&mut self, change: SweepChange) {
        match change {
            SweepChange::SetProfileSketch(id) => self.profile_sketch = id,
            SweepChange::SetRegions(r) => self.regions = r,
            SweepChange::SetPathSketch(id) => self.path_sketch = id,
            SweepChange::SetPath(path) => self.path = path,
            SweepChange::SetChain(chain) => self.chain = chain,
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
        if self.path != target.path {
            changes.push(SweepChange::SetPath(target.path.clone()));
        }
        if self.chain != target.chain {
            changes.push(SweepChange::SetChain(target.chain));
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
            Self::SetPath(_) => "Set path",
            Self::SetChain(_) => "Set chain selection",
            Self::SetMode(_) => "Set mode",
        }
    }
}
