//! Hole steps: drilled holes without manual sketch + cut-extrude pairs.

use super::extrude::ExtrudeExtent;
use super::sketch::{Point2D, SketchPlane};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hole {
    pub plane: SketchPlane,
    pub centers: Vec<Point2D>,
    pub kind: HoleKind,
    pub extent: ExtrudeExtent,
}

impl Eq for Hole {}

impl Hash for Hole {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.plane.hash(state);
        self.centers.hash(state);
        self.kind.hash(state);
        self.extent.hash(state);
    }
}

impl Default for Hole {
    fn default() -> Self {
        Self {
            plane: SketchPlane::default(),
            centers: Vec::new(),
            kind: HoleKind::Simple { diameter: 0.1 },
            extent: ExtrudeExtent::ThroughAll,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum HoleKind {
    Simple {
        diameter: f64,
    },
    Counterbore {
        diameter: f64,
        bore_diameter: f64,
        bore_depth: f64,
    },
    Countersink {
        diameter: f64,
        sink_diameter: f64,
        /// Full cone angle in radians.
        angle: f64,
    },
}

impl Eq for HoleKind {}

impl Hash for HoleKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Simple { diameter } => {
                0u8.hash(state);
                diameter.to_bits().hash(state);
            }
            Self::Counterbore {
                diameter,
                bore_diameter,
                bore_depth,
            } => {
                1u8.hash(state);
                diameter.to_bits().hash(state);
                bore_diameter.to_bits().hash(state);
                bore_depth.to_bits().hash(state);
            }
            Self::Countersink {
                diameter,
                sink_diameter,
                angle,
            } => {
                2u8.hash(state);
                diameter.to_bits().hash(state);
                sink_diameter.to_bits().hash(state);
                angle.to_bits().hash(state);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HoleChange {
    SetPlane(SketchPlane),
    SetCenters(Vec<Point2D>),
    SetKind(HoleKind),
    SetExtent(ExtrudeExtent),
}

impl Eq for HoleChange {}

impl Hash for HoleChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetPlane(p) => {
                0u8.hash(state);
                p.hash(state);
            }
            Self::SetCenters(c) => {
                1u8.hash(state);
                c.hash(state);
            }
            Self::SetKind(k) => {
                2u8.hash(state);
                k.hash(state);
            }
            Self::SetExtent(e) => {
                3u8.hash(state);
                e.hash(state);
            }
        }
    }
}

impl crate::operation::Operation for Hole {
    type Change = HoleChange;

    fn apply_change(&mut self, change: HoleChange) {
        match change {
            HoleChange::SetPlane(p) => self.plane = p,
            HoleChange::SetCenters(c) => self.centers = c,
            HoleChange::SetKind(k) => self.kind = k,
            HoleChange::SetExtent(e) => self.extent = e,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<HoleChange> {
        let mut changes = vec![];
        if self.plane != target.plane {
            changes.push(HoleChange::SetPlane(target.plane.clone()));
        }
        if self.centers != target.centers {
            changes.push(HoleChange::SetCenters(target.centers.clone()));
        }
        if self.kind != target.kind {
            changes.push(HoleChange::SetKind(target.kind));
        }
        if self.extent != target.extent {
            changes.push(HoleChange::SetExtent(target.extent.clone()));
        }
        changes
    }
}

impl HoleChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetPlane(_) => "Set plane",
            Self::SetCenters(_) => "Set centers",
            Self::SetKind(_) => "Set hole kind",
            Self::SetExtent(_) => "Set extent",
        }
    }
}
