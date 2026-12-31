//! What the profile and edge features take besides their first size.
use super::super::sketch_edit::Target;
use super::super::{Selection, SelectionKind};
use super::inputs::{pick, size};
use super::picks;
use serde::Deserialize;

/// Maximum number of radii one fillet has besides its first.
pub const MAX_FILLET_SETS: usize = 8;

crate::named::commands! { "kind",
/// Where an extrude ends when it has no depth.
#[derive(Eq)]
pub enum ExtrudeEnd {
    /// Through all of the Part.
    Through {},
    /// Where the whole profile first meets the body.
    Next {
        /// Looks against the normal of the sketch first.
        #[serde(default)]
        flip: bool,
    },
    Face {
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::face"))]
        face: Selection,
    },
    /// The plane of a datum step.
    Datum {
        step: Target,
    },
}
}

impl ExtrudeEnd {
    pub(super) const fn selection(&self) -> Option<&Selection> {
        match self {
            Self::Face { face } => Some(face),
            Self::Through {} | Self::Next { .. } | Self::Datum { .. } => None,
        }
    }

    pub(super) fn check(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Through {} | Self::Next { .. } => true,
            Self::Face { face } => pick(face, &[SelectionKind::Face]),
            Self::Datum { step } => visit(step),
        }
    }
}

/// Edges of a fillet with a radius of their own.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilletSet {
    #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::edges"))]
    pub edges: Vec<Selection>,
    #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
    pub radius_mm: f64,
}

impl FilletSet {
    pub(super) fn valid(&self) -> bool {
        picks(&self.edges, &[SelectionKind::Edge]) && size(self.radius_mm)
    }
}

crate::named::commands! { "kind",
/// What makes a chamfer uneven.
pub enum ChamferSecond {
    /// On the other face of the edge.
    Distance {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        distance_mm: f64,
    },
    /// Between the chamfer and the face its distance lies on.
    Angle {
        #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 179)))]
        angle_deg: f64,
    },
}
}

impl ChamferSecond {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Distance { distance_mm: value } | Self::Angle { angle_deg: value } => {
                size(*value)
            }
        }
    }
}
