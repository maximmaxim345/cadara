//! Revolve steps: sweep selected sketch regions around an axis.

use super::extrude::{ExtrudeMode, RegionSelection};
use super::pattern::Axis;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Revolve {
    pub sketch_id: Uuid,
    /// `None` until picked.
    pub axis: Option<Axis>,
    /// Sweep angle in radians.
    pub angle: f64,
    pub mode: ExtrudeMode,
    /// Gives a New body its own copy of what it shares with another body, see
    /// [`Extrude::owns_faces`](super::extrude::Extrude::owns_faces).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owns_faces: bool,
    pub regions: RegionSelection,
    #[serde(default, skip_serializing_if = "RevolveExtent::is_one_side")]
    pub extent: RevolveExtent,
}

/// Which ways a revolve turns its profile from the sketch plane.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum RevolveExtent {
    /// The whole angle one way.
    #[default]
    OneSide,
    /// Half the angle each way.
    Symmetric,
    /// The angle one way and `second_angle` (radians) the other way.
    TwoSides { second_angle: f64 },
}

impl RevolveExtent {
    #[must_use]
    pub const fn is_one_side(&self) -> bool {
        matches!(self, Self::OneSide)
    }
}

impl Eq for RevolveExtent {}

impl Hash for RevolveExtent {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::OneSide => 0u8.hash(state),
            Self::Symmetric => 1u8.hash(state),
            Self::TwoSides { second_angle } => {
                2u8.hash(state);
                second_angle.to_bits().hash(state);
            }
        }
    }
}

impl Revolve {
    /// The radians the profile turns the other way and the radians it turns the angle's way.
    #[must_use]
    pub fn turns(&self) -> (f64, f64) {
        match self.extent {
            RevolveExtent::OneSide => (0.0, self.angle),
            RevolveExtent::Symmetric => (self.angle / 2.0, self.angle / 2.0),
            RevolveExtent::TwoSides { second_angle } => (second_angle, self.angle),
        }
    }

    /// The degrees the Angle and the Second angle can each take beside the other.
    #[must_use]
    pub fn ranges(&self) -> ([f64; 2], [f64; 2]) {
        let beside = |other: f64| {
            let other = other.to_degrees();
            if other > 0.0 {
                [0.0, 360.0 - other]
            } else if other < 0.0 {
                [-360.0 - other, 0.0]
            } else {
                [-360.0, 360.0]
            }
        };
        match self.extent {
            RevolveExtent::TwoSides { second_angle } => (beside(second_angle), beside(self.angle)),
            _ => ([-360.0, 360.0], [-360.0, 360.0]),
        }
    }

    /// Why the two angles of a two sided revolve don't go together, `None` when they do.
    #[must_use]
    pub fn refusal(&self) -> Option<&'static str> {
        let RevolveExtent::TwoSides { second_angle } = self.extent else {
            return None;
        };
        if self.angle * second_angle < 0.0 {
            return Some("Enter angles turning the same way, like 90 and 30 deg.");
        }
        ((self.angle + second_angle).abs() > std::f64::consts::TAU + 1e-9)
            .then_some("Enter angles adding up to 360 at most, like 90 and 90 deg.")
    }
}

impl Eq for Revolve {}

impl Hash for Revolve {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.sketch_id.hash(state);
        self.axis.hash(state);
        self.angle.to_bits().hash(state);
        self.mode.hash(state);
        self.owns_faces.hash(state);
        self.regions.hash(state);
        self.extent.hash(state);
    }
}

impl Default for Revolve {
    fn default() -> Self {
        Self {
            sketch_id: Uuid::nil(),
            axis: None,
            angle: std::f64::consts::TAU,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RevolveChange {
    SetSketchId(Uuid),
    SetAxis(Option<Axis>),
    SetAngle(f64),
    SetMode(ExtrudeMode),
    SetRegions(RegionSelection),
    SetExtent(RevolveExtent),
    SetOwnsFaces(bool),
}

impl Eq for RevolveChange {}

impl Hash for RevolveChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetSketchId(id) => {
                0u8.hash(state);
                id.hash(state);
            }
            Self::SetAxis(axis) => {
                1u8.hash(state);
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
            Self::SetExtent(e) => {
                5u8.hash(state);
                e.hash(state);
            }
            Self::SetOwnsFaces(owns) => {
                6u8.hash(state);
                owns.hash(state);
            }
        }
    }
}

impl crate::operation::Operation for Revolve {
    type Change = RevolveChange;

    fn apply_change(&mut self, change: RevolveChange) {
        match change {
            RevolveChange::SetSketchId(id) => self.sketch_id = id,
            RevolveChange::SetAxis(axis) => self.axis = axis,
            RevolveChange::SetAngle(a) => self.angle = a,
            RevolveChange::SetMode(m) => self.mode = m,
            RevolveChange::SetRegions(r) => self.regions = r,
            RevolveChange::SetExtent(e) => self.extent = e,
            RevolveChange::SetOwnsFaces(owns) => self.owns_faces = owns,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<RevolveChange> {
        let mut changes = vec![];
        if self.sketch_id != target.sketch_id {
            changes.push(RevolveChange::SetSketchId(target.sketch_id));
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
        if self.extent != target.extent {
            changes.push(RevolveChange::SetExtent(target.extent));
        }
        if self.owns_faces != target.owns_faces {
            changes.push(RevolveChange::SetOwnsFaces(target.owns_faces));
        }
        changes
    }
}

impl RevolveChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetSketchId(_) => "Set sketch",
            Self::SetAxis(_) => "Set axis",
            Self::SetAngle(_) => "Set angle",
            Self::SetMode(_) | Self::SetOwnsFaces(_) => "Set operation",
            Self::SetRegions(_) => "Set regions",
            Self::SetExtent(_) => "Set extent",
        }
    }
}
