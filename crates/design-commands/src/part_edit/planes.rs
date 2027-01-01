//! The planes and axes the commands of a Part take, and what a Move face does with them.
use super::super::sketch_edit::Target;
use super::super::{Selection, SelectionKind};
use super::inputs::{pick, size};
use super::{Axis, Plane};

crate::named::commands! { "kind",
/// A plane.
#[derive(Eq)]
pub enum PlanePick {
    Origin {
        #[serde(deserialize_with = "crate::string_enum")]
        plane: Plane,
    },
    /// The plane of a flat face.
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

impl PlanePick {
    pub(super) const fn selection(&self) -> Option<&Selection> {
        match self {
            Self::Face { face } => Some(face),
            Self::Origin { .. } | Self::Datum { .. } => None,
        }
    }

    pub(super) fn check(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Origin { .. } => true,
            Self::Face { face } => pick(face, &[SelectionKind::Face]),
            Self::Datum { step } => visit(step),
        }
    }
}

/// Two points of an image file and how far apart they are.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Calibration {
    /// Right and down from the top left corner of the file, in its pixels.
    pub first_px: [f64; 2],
    pub second_px: [f64; 2],
    #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
    pub distance_mm: f64,
}

impl Calibration {
    pub(super) fn valid(&self) -> bool {
        let inside = |at: f64| at.is_finite() && (0. ..=1e6).contains(&at);
        self.first_px.into_iter().chain(self.second_px).all(inside)
            && super::super::sketch_edit::length(self.distance_mm)
    }
}

crate::named::commands! { "kind",
/// A line with a direction.
#[derive(Eq)]
pub enum AxisPick {
    Origin {
        #[serde(deserialize_with = "crate::string_enum")]
        axis: Axis,
    },
    /// Along a straight edge, or the axis of a round one.
    Edge {
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::edge"))]
        edge: Selection,
    },
    /// The normal of a flat face, or the axis of a round one.
    Face {
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::face"))]
        face: Selection,
    },
    /// A line of a sketch.
    Line {
        sketch: Target,
        line: Target,
    },
    /// A datum axis step.
    Datum {
        step: Target,
    },
}
}

impl AxisPick {
    pub(super) const fn selection(&self) -> Option<&Selection> {
        match self {
            Self::Edge { edge } => Some(edge),
            Self::Face { face } => Some(face),
            Self::Origin { .. } | Self::Line { .. } | Self::Datum { .. } => None,
        }
    }

    /// The sketch whose geometry this names.
    pub(super) const fn drawn_in(&self) -> Option<&Target> {
        match self {
            Self::Line { sketch, .. } => Some(sketch),
            _ => None,
        }
    }

    pub(super) fn check(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Origin { .. } => true,
            Self::Edge { edge } => pick(edge, &[SelectionKind::Edge]),
            Self::Face { face } => pick(face, &[SelectionKind::Face]),
            Self::Line { sketch, line } => visit(sketch) && visit(line) && sketch != line,
            Self::Datum { step } => visit(step),
        }
    }
}

crate::named::commands! { "kind",
/// How faces move.
pub enum FaceMovement {
    Along {
        /// Omit for the normal of the first face out of the body.
        #[serde(default, deserialize_with = "super::given")]
        #[cfg_attr(feature = "schema", schemars(with = "AxisPick", default))]
        direction: Option<AxisPick>,
        /// Negative moves the other way.
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        distance_mm: f64,
    },
    Turn {
        axis: AxisPick,
        /// Negative turns the other way.
        #[cfg_attr(feature = "schema", schemars(range(min = -360, max = 360)))]
        angle_deg: f64,
    },
}
}

impl FaceMovement {
    pub(super) const fn axis(&self) -> Option<&AxisPick> {
        match self {
            Self::Along { direction, .. } => direction.as_ref(),
            Self::Turn { axis, .. } => Some(axis),
        }
    }

    pub(super) fn check(&mut self, visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Along {
                direction,
                distance_mm,
            } => size(*distance_mm) && direction.as_mut().is_none_or(|axis| axis.check(visit)),
            Self::Turn { axis, angle_deg } => size(*angle_deg) && axis.check(visit),
        }
    }
}

crate::named::commands! { "kind",
/// The point the rotation of a Move turns about.
pub enum MovePivot {
    /// The origin of the Part.
    Origin {},
    /// A point in Part coordinates.
    Point {
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        at_mm: [f64; 3],
    },
}
}
