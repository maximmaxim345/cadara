//! Revolve steps: sweep selected sketch regions around a sketch line.
//!
//! Created topology reuses the extrude name tags (caps, sides, spine
//! edges); the owning step id distinguishes revolves from extrudes.

use super::extrude::{ExtrudeMode, RegionSelection};
use super::pattern::AxisRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Revolve {
    pub sketch_id: Uuid,
    /// Sketch line entity used as the rotation axis when `axis` is unset.
    pub axis_entity: Uuid,
    pub axis: Option<AxisRef>,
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
        self.axis.hash(state);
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
            axis: None,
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
    SetAxis(Option<AxisRef>),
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
            Self::SetAxis(axis) => {
                5u8.hash(state);
                axis.hash(state);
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
            RevolveChange::SetAxis(axis) => self.axis = axis,
            RevolveChange::SetAngle(a) => self.angle = a,
            RevolveChange::SetMode(m) => self.mode = m,
            RevolveChange::SetRegions(r) => self.regions = r,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<RevolveChange> {
        let mut changes = vec![];
        if self.sketch_id != target.sketch_id {
            changes.push(RevolveChange::SetSketchId(target.sketch_id));
        }
        if self.axis_entity != target.axis_entity {
            changes.push(RevolveChange::SetAxisEntity(target.axis_entity));
        }
        if self.axis != target.axis {
            changes.push(RevolveChange::SetAxis(target.axis.clone()));
        }
        if self.angle.to_bits() != target.angle.to_bits() {
            changes.push(RevolveChange::SetAngle(target.angle));
        }
        if self.mode != target.mode {
            changes.push(RevolveChange::SetMode(target.mode));
        }
        if self.regions != target.regions {
            changes.push(RevolveChange::SetRegions(target.regions.clone()));
        }
        changes
    }
}

impl RevolveChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetSketchId(_) => "Set sketch",
            Self::SetAxisEntity(_) | Self::SetAxis(_) => "Set axis",
            Self::SetAngle(_) => "Set angle",
            Self::SetMode(_) => "Set mode",
            Self::SetRegions(_) => "Set regions",
        }
    }
}
