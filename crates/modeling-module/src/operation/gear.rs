//! Gear steps: a gear, ring or rack with straight teeth on a point of the model.

use super::extrude::ExtrudeMode;
use super::sketch::ResolvedFrame;
use crate::gear_rack::RackTooth;
use crate::gear_ring::RingTooth;
use crate::gear_tooth::{GearTooth, DEDENDUM};
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::f64::consts::{PI, TAU};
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

/// Where the teeth of a gear stand.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GearType {
    /// On the outside of a disk, see [`GearTooth`].
    #[default]
    Outside,
    /// Inside a ring, see [`RingTooth`].
    Ring,
    /// On a straight bar, see [`RackTooth`].
    Rack,
}

impl GearType {
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde passes a reference"
    )]
    fn is_outside(&self) -> bool {
        *self == Self::Outside
    }
}

/// What a [`Gear::back`] is before anyone sets it, and in files that name none.
const START_BACK: f64 = 5.0;

const fn start_back() -> f64 {
    START_BACK
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
const fn is_start_back(back: &f64) -> bool {
    back.to_bits() == START_BACK.to_bits()
}

/// A gear, ring or rack with straight teeth. Lengths are in mm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gear {
    #[serde(default, skip_serializing_if = "GearType::is_outside")]
    pub kind: GearType,
    pub center: GearCenter,
    pub teeth: u32,
    /// The size of the teeth: the diameter of the pitch circle a tooth.
    pub module: f64,
    pub width: f64,
    /// How thick a ring or rack is behind the bottoms of its teeth.
    #[serde(default = "start_back", skip_serializing_if = "is_start_back")]
    pub back: f64,
    /// The play between this gear and one with the same, half of which comes off this gear's teeth.
    pub play: f64,
    /// Where the first tooth stands, in radians, for a rack how far its bar is turned from the x axis.
    pub turn: f64,
    pub new_body: bool,
}

impl Gear {
    pub const MODULE: RangeInclusive<f64> = 0.5..=20.0;
    pub const FEWEST_TEETH: u32 = 8;
    pub const MOST_TEETH: u32 = 200;
    /// The most teeth a gear builds, more than its field takes.
    pub const MOST_BUILT_TEETH: u32 = 1_000;

    /// The tooth of a gear with teeth outside.
    #[must_use]
    pub fn tooth(&self) -> GearTooth {
        GearTooth::new(self.module, self.teeth, self.play)
    }

    #[must_use]
    pub fn ring_tooth(&self) -> RingTooth {
        RingTooth::new(self.module, self.teeth, self.play)
    }

    #[must_use]
    pub fn rack_tooth(&self) -> RackTooth {
        RackTooth::new(self.module, self.teeth, self.play)
    }

    #[must_use]
    pub const fn mode(&self) -> ExtrudeMode {
        if self.new_body {
            ExtrudeMode::NewBody
        } else {
            ExtrudeMode::Add
        }
    }

    /// The longest it measures across the way it grows: the diameter of a gear or ring, the length of a rack.
    #[must_use]
    pub fn size(&self) -> f64 {
        match self.kind {
            GearType::Outside => self.module * (f64::from(self.teeth) + 2.0),
            GearType::Ring => math::mul_add(
                self.module,
                math::mul_add(DEDENDUM, 2.0, f64::from(self.teeth)),
                2.0 * self.back,
            ),
            GearType::Rack => self.rack_tooth().length(),
        }
    }

    /// The most teeth a gear running with this one has, `None` when a ring is too small for any.
    #[must_use]
    pub const fn most_partner_teeth(&self) -> Option<u32> {
        match self.kind {
            GearType::Outside | GearType::Rack => Some(Self::MOST_TEETH),
            GearType::Ring if self.teeth < RingTooth::FEWEST => None,
            GearType::Ring => Some(self.teeth - RingTooth::FEWER_INSIDE),
        }
    }

    /// Where a gear of `teeth` teeth interlocks with this one: beside a gear, in a ring or on a rack.
    #[must_use]
    pub fn partner(&self, teeth: u32) -> GearPartner {
        match self.kind {
            GearType::Outside => self.partner_beside(teeth),
            GearType::Ring => {
                let pitch = TAU / f64::from(teeth);
                // A tooth of the partner fills a gap of the ring, half a pitch on from its teeth.
                let turned = self.turn % (TAU / f64::from(self.teeth));
                let rolled = math::mul_add(
                    turned,
                    f64::from(self.teeth) / f64::from(teeth),
                    pitch / 2.0,
                );
                GearPartner {
                    distance: self.module * (f64::from(self.teeth) - f64::from(teeth)) / 2.0,
                    turn: up_to_a_tooth(rolled, pitch),
                }
            }
            GearType::Rack => {
                let pitch = TAU / f64::from(teeth);
                // The middle of the bar has a tooth only when their number is odd.
                let half = if self.teeth.is_multiple_of(2) {
                    0.0
                } else {
                    pitch / 2.0
                };
                GearPartner {
                    distance: self.module * f64::from(teeth) / 2.0,
                    turn: up_to_a_tooth(self.turn - PI / 2.0 + half, pitch),
                }
            }
        }
    }

    fn partner_beside(&self, teeth: u32) -> GearPartner {
        let pitch = TAU / f64::from(teeth);
        // A gap of the partner faces back along X, moved on by what this gear's turn rolls.
        let turned = self.turn % (TAU / f64::from(self.teeth));
        let half = if teeth.is_multiple_of(2) {
            pitch / 2.0
        } else {
            0.0
        };
        let turn = math::mul_add(turned, -(f64::from(self.teeth) / f64::from(teeth)), half);
        GearPartner {
            distance: self.module * (f64::from(self.teeth) + f64::from(teeth)) / 2.0,
            turn: up_to_a_tooth(turn, pitch),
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

/// `turn` without whole teeth `pitch` apart.
fn up_to_a_tooth(turn: f64, pitch: f64) -> f64 {
    let turn = turn.rem_euclid(pitch);
    // Rounding below a whole pitch is no turn at all.
    if pitch - turn < 1e-9 {
        0.0
    } else {
        turn
    }
}

/// Where a second gear interlocks with a first one, its center along the first one's X, or the way
/// the teeth of a rack point.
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
            kind: GearType::Outside,
            center: GearCenter::Origin,
            teeth: 20,
            module: 2.0,
            width: 10.0,
            back: START_BACK,
            play: 0.4,
            turn: 0.0,
            new_body: false,
        }
    }
}

impl Eq for Gear {}

impl Hash for Gear {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.kind.hash(state);
        self.center.hash(state);
        self.teeth.hash(state);
        self.module.to_bits().hash(state);
        self.width.to_bits().hash(state);
        self.back.to_bits().hash(state);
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
    SetType(GearType),
    SetBack(f64),
}

impl Eq for GearChange {}

impl Hash for GearChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetCenter(center) => center.hash(state),
            Self::SetTeeth(teeth) => teeth.hash(state),
            Self::SetModule(v)
            | Self::SetWidth(v)
            | Self::SetPlay(v)
            | Self::SetTurn(v)
            | Self::SetBack(v) => {
                v.to_bits().hash(state);
            }
            Self::SetNewBody(new_body) => new_body.hash(state),
            Self::SetType(kind) => kind.hash(state),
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
            GearChange::SetType(kind) => self.kind = kind,
            GearChange::SetBack(v) => self.back = v,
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
        if self.kind != target.kind {
            changes.push(GearChange::SetType(target.kind));
        }
        if self.back.to_bits() != target.back.to_bits() {
            changes.push(GearChange::SetBack(target.back));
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
            Self::SetType(_) => "Set type",
            Self::SetBack(_) => "Set back",
        }
    }
}
