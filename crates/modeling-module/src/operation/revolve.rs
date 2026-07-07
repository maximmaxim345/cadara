//! Revolve steps: sweep selected sketch regions around a sketch line.
//!
//! Created topology reuses the extrude name tags (caps, sides, spine
//! edges); the owning step id distinguishes revolves from extrudes.

use super::extrude::{ExtrudeMode, RegionSelection};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Revolve {
    pub sketch_id: Uuid,
    /// Sketch line entity used as the rotation axis.
    pub axis_entity: Uuid,
    /// Sweep angle in radians.
    pub angle: f64,
    pub mode: ExtrudeMode,
    pub regions: RegionSelection,
}

impl Eq for Revolve {}

impl Hash for Revolve {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.sketch_id.hash(state);
        self.axis_entity.hash(state);
        self.angle.to_bits().hash(state);
        self.mode.hash(state);
        self.regions.hash(state);
    }
}

impl Default for Revolve {
    fn default() -> Self {
        Self {
            sketch_id: Uuid::nil(),
            axis_entity: Uuid::nil(),
            angle: std::f64::consts::TAU,
            mode: ExtrudeMode::Add,
            regions: RegionSelection::All,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RevolveChange {
    SetSketchId(Uuid),
    SetAxisEntity(Uuid),
    SetAngle(f64),
    SetMode(ExtrudeMode),
    SetRegions(RegionSelection),
}

impl Eq for RevolveChange {}

impl Hash for RevolveChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetSketchId(id) => {
                0u8.hash(state);
                id.hash(state);
            }
            Self::SetAxisEntity(id) => {
                1u8.hash(state);
                id.hash(state);
            }
            Self::SetAngle(a) => {
                2u8.hash(state);
                a.to_bits().hash(state);
            }
            Self::SetMode(m) => {
                3u8.hash(state);
                m.hash(state);
            }
            Self::SetRegions(r) => {
                4u8.hash(state);
                r.hash(state);
            }
        }
    }
}

impl crate::operation::Operation for Revolve {
    type Change = RevolveChange;

    fn apply_change(&mut self, change: RevolveChange) {
        match change {
            RevolveChange::SetSketchId(id) => self.sketch_id = id,
            RevolveChange::SetAxisEntity(id) => self.axis_entity = id,
            RevolveChange::SetAngle(a) => self.angle = a,
            RevolveChange::SetMode(m) => self.mode = m,
            RevolveChange::SetRegions(r) => self.regions = r,
        }
    }
}
