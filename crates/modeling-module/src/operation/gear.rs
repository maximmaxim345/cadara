//! Gear steps: a gear with straight teeth around a point of the model.

use super::extrude::ExtrudeMode;
use super::sketch::ResolvedFrame;
use crate::gear_tooth::GearTooth;
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::f64::consts::TAU;
use std::hash::{Hash, Hasher};
use std::ops::RangeInclusive;
use uuid::Uuid;

/// Where a gear sits, which also says which way it grows and where its first tooth points.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GearCenter {
    /// The part's origin, growing along Z with X as the direction of the first tooth.
    #[default]
    Origin,
    /// The center of a flat face, growing out of it.
    Face(TopoRef),
    /// The center of a circular edge, growing out of the flat face it bounds.
    Edge(TopoRef),
    /// A sketch point, growing along the sketch's normal with the sketch's X as the direction of the first tooth.
    Point { sketch: Uuid, point: Uuid },
}

/// A gear with straight teeth outside, see [`GearTooth`]. Lengths are in mm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gear {
    pub center: GearCenter,
    pub teeth: u32,
    /// The size of the teeth: the diameter of the pitch circle a tooth.
    pub module: f64,
    pub width: f64,
    /// The play between this gear and one with the same, half of which comes off this gear's teeth.
    pub play: f64,
    /// Where the first tooth points, in radians.
    pub turn: f64,
    pub new_body: bool,
}

impl Gear {
    pub const MODULE: RangeInclusive<f64> = 0.5..=20.0;

    #[must_use]
    pub fn tooth(&self) -> GearTooth {
        GearTooth::new(self.module, self.teeth, self.play)
    }

    #[must_use]
    pub const fn mode(&self) -> ExtrudeMode {
        if self.new_body {
            ExtrudeMode::NewBody
        } else {
            ExtrudeMode::Add
        }
    }

    /// The diameter across the tips of the teeth.
    #[must_use]
    pub fn outside(&self) -> f64 {
        self.module * f64::from(self.teeth + 2)
    }

    /// Where a gear of `teeth` teeth beside this one interlocks with it.
    #[must_use]
    pub fn partner(&self, teeth: u32) -> GearPartner {
        let pitch = TAU / f64::from(teeth);
        // A gap of the partner faces back along X, moved on by what this gear's turn rolls.
        let turned = self.turn % (TAU / f64::from(self.teeth));
        let half = if teeth.is_multiple_of(2) {
            pitch / 2.0
        } else {
            0.0
        };
        let turn = math::mul_add(turned, -(f64::from(self.teeth) / f64::from(teeth)), half)
            .rem_euclid(pitch);
        // Rounding below a whole pitch is no turn at all.
        let turn = if pitch - turn < 1e-9 { 0.0 } else { turn };
        GearPartner {
            distance: self.module * f64::from(self.teeth + teeth) / 2.0,
            turn,
        }
    }
}

/// A gear of a built part, its numbers as the walk used them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuiltGear {
    pub step: Uuid,
    pub gear: Gear,
    /// Its center, the way its first tooth points at no turn, and the way it grows.
    pub frame: ResolvedFrame,
}

/// Where a second gear interlocks with a first one, its center along the first one's X.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GearPartner {
    /// Between the two centers, in mm.
    pub distance: f64,
    /// The [`Gear::turn`] of the second gear, in radians, up to one of its teeth.
    pub turn: f64,
}

impl Default for Gear {
    fn default() -> Self {
        Self {
            center: GearCenter::Origin,
            teeth: 20,
            module: 2.0,
            width: 10.0,
            play: 0.4,
            turn: 0.0,
            new_body: false,
        }
    }
}

impl Eq for Gear {}

impl Hash for Gear {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.center.hash(state);
        self.teeth.hash(state);
        self.module.to_bits().hash(state);
        self.width.to_bits().hash(state);
        self.play.to_bits().hash(state);
        self.turn.to_bits().hash(state);
        self.new_body.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum GearChange {
    SetCenter(Box<GearCenter>),
    SetTeeth(u32),
    SetModule(f64),
    SetWidth(f64),
    SetPlay(f64),
    SetTurn(f64),
    SetNewBody(bool),
}

impl Eq for GearChange {}

impl Hash for GearChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetCenter(center) => center.hash(state),
            Self::SetTeeth(teeth) => teeth.hash(state),
            Self::SetModule(v) | Self::SetWidth(v) | Self::SetPlay(v) | Self::SetTurn(v) => {
                v.to_bits().hash(state);
            }
            Self::SetNewBody(new_body) => new_body.hash(state),
        }
    }
}

impl crate::operation::Operation for Gear {
    type Change = GearChange;

    fn apply_change(&mut self, change: GearChange) {
        match change {
            GearChange::SetCenter(center) => self.center = *center,
            GearChange::SetTeeth(teeth) => self.teeth = teeth,
            GearChange::SetModule(v) => self.module = v,
            GearChange::SetWidth(v) => self.width = v,
            GearChange::SetPlay(v) => self.play = v,
            GearChange::SetTurn(v) => self.turn = v,
            GearChange::SetNewBody(new_body) => self.new_body = new_body,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<GearChange> {
        let mut changes = vec![];
        if self.center != target.center {
            changes.push(GearChange::SetCenter(Box::new(target.center.clone())));
        }
        if self.teeth != target.teeth {
            changes.push(GearChange::SetTeeth(target.teeth));
        }
        if self.module.to_bits() != target.module.to_bits() {
            changes.push(GearChange::SetModule(target.module));
        }
        if self.width.to_bits() != target.width.to_bits() {
            changes.push(GearChange::SetWidth(target.width));
        }
        if self.play.to_bits() != target.play.to_bits() {
            changes.push(GearChange::SetPlay(target.play));
        }
        if self.turn.to_bits() != target.turn.to_bits() {
            changes.push(GearChange::SetTurn(target.turn));
        }
        if self.new_body != target.new_body {
            changes.push(GearChange::SetNewBody(target.new_body));
        }
        changes
    }
}

impl GearChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetCenter(_) => "Set center",
            Self::SetTeeth(_) => "Set teeth",
            Self::SetModule(_) => "Set module",
            Self::SetWidth(_) => "Set width",
            Self::SetPlay(_) => "Set play",
            Self::SetTurn(_) => "Set turn",
            Self::SetNewBody(_) => "Set operation",
        }
    }
}
