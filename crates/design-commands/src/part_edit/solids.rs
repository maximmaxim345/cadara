//! What the commands that add or cut material without a profile take: threads, coils, gears, ribs
//! and lids.
use super::super::sketch_edit::{text, Target};
use super::super::Selection;
use super::SelectionKind;
use super::{
    given,
    inputs::{pick, size, sizes},
};
use serde::{Deserialize, Serialize};

crate::named::commands! { "kind",
/// The form of a thread.
pub enum ThreadForm {
    Screw {
        /// Such as M8. A refusal lists the sizes.
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 32)))]
        size: String,
    },
    Custom {
        /// The outer diameter of the screw.
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        diameter_mm: f64,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        pitch_mm: f64,
    },
    /// Rounded ridges for the lid of a jar.
    JarLid {},
}
}

impl ThreadForm {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Screw { size } => text(size) && size.len() <= 32,
            Self::Custom {
                diameter_mm,
                pitch_mm,
            } => size(*diameter_mm) && size(*pitch_mm),
            Self::JarLid {} => true,
        }
    }
}

crate::named::commands! { "kind",
/// How far a thread runs from the end of its face.
pub enum ThreadRun {
    WholeFace {},
    Distance {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        length_mm: f64,
    },
}
}

impl ThreadRun {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::WholeFace {} => true,
            Self::Distance { length_mm } => size(*length_mm),
        }
    }
}

crate::named::commands! { "kind",
/// What a coil winds.
pub enum CoilSection {
    Circle {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        diameter_mm: f64,
        /// Of the coil, through the middle of its wire. Omit for the round pick of its axis.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        coil_diameter_mm: Option<f64>,
    },
    Square {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        side_mm: f64,
        /// Of the coil, through the middle of its wire. Omit for the round pick of its axis.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        coil_diameter_mm: Option<f64>,
    },
    /// All closed regions of a sketch beside the axis.
    Sketch {
        sketch: Target,
    },
}
}

impl CoilSection {
    pub(super) fn check(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Circle {
                diameter_mm: wire,
                coil_diameter_mm,
            }
            | Self::Square {
                side_mm: wire,
                coil_diameter_mm,
            } => size(*wire) && sizes([*coil_diameter_mm]),
            Self::Sketch { sketch } => visit(sketch),
        }
    }
}

crate::named::commands! { "kind",
/// How far apart the turns of a coil are.
pub enum CoilRise {
    /// From one turn to the next.
    Pitch {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        pitch_mm: f64,
    },
    /// Along the whole coil.
    Height {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        height_mm: f64,
    },
}
}

impl CoilRise {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Pitch { pitch_mm: rise } | Self::Height { height_mm: rise } => size(*rise),
        }
    }
}

crate::named::commands! { "kind",
/// Where a gear sits.
#[derive(Eq)]
pub enum GearCenter {
    Origin {},
    /// In the middle of a flat face.
    Face {
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::face"))]
        face: Selection,
    },
    /// In the middle of a round edge.
    Edge {
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::edge"))]
        edge: Selection,
    },
    Point {
        sketch: Target,
        point: Target,
    },
}
}

impl GearCenter {
    pub(super) const fn selection(&self) -> Option<&Selection> {
        match self {
            Self::Face { face } => Some(face),
            Self::Edge { edge } => Some(edge),
            Self::Origin {} | Self::Point { .. } => None,
        }
    }

    pub(super) const fn drawn_in(&self) -> Option<&Target> {
        match self {
            Self::Point { sketch, .. } => Some(sketch),
            Self::Origin {} | Self::Face { .. } | Self::Edge { .. } => None,
        }
    }

    pub(super) fn check(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Origin {} => true,
            Self::Face { face } => pick(face, &[SelectionKind::Face]),
            Self::Edge { edge } => pick(edge, &[SelectionKind::Edge]),
            Self::Point { sketch, point } => visit(sketch) && visit(point) && sketch != point,
        }
    }
}

crate::named::commands! { "kind",
/// Where a gear has its teeth.
pub enum GearForm {
    Outside {},
    /// Inside a ring.
    Ring {
        /// Beyond the teeth.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        rim_mm: Option<f64>,
    },
    /// On a straight bar.
    Rack {
        /// Behind the teeth.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        back_mm: Option<f64>,
    },
}
}

impl GearForm {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Outside {} => true,
            Self::Ring { rim_mm: back } | Self::Rack { back_mm: back } => sizes([*back]),
        }
    }
}

/// Which way from its curve a wall gets its thickness.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RibSide {
    #[default]
    Both,
    One,
    Other,
}
