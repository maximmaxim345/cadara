//! What a datum plane, axis or point is made from.
use super::part_edit::Axis;
use super::sketch_edit::{coordinate, Plane, Target};
use super::{Selection, SelectionKind};
use serde::Deserialize;

/// How a datum follows from its inputs.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DatumKind {
    OffsetPlane,
    AnglePlane,
    MidwayPlane,
    PointsPlane,
    LineAndPointPlane,
    TangentPlane,
    LineAxis,
    PointsAxis,
    PlanesAxis,
    Point,
    LinesPoint,
    LineAndPlanePoint,
}

/// What an input of a datum is read as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatumRole {
    Plane,
    Line,
    Point,
    Cylinder,
}

/// The number of a datum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatumNumber {
    Offset,
    Angle,
}

impl DatumKind {
    /// What it is made from, in this order. The plane of a Tangent plane may be left out.
    #[must_use]
    pub const fn roles(self) -> &'static [DatumRole] {
        use DatumRole::{Cylinder, Line, Plane, Point};
        match self {
            Self::OffsetPlane => &[Plane],
            Self::AnglePlane => &[Plane, Line],
            Self::MidwayPlane | Self::PlanesAxis => &[Plane, Plane],
            Self::PointsPlane => &[Point, Point, Point],
            Self::LineAndPointPlane => &[Line, Point],
            Self::TangentPlane => &[Cylinder, Plane],
            Self::LineAxis => &[Line],
            Self::PointsAxis => &[Point, Point],
            Self::Point => &[Point],
            Self::LinesPoint => &[Line, Line],
            Self::LineAndPlanePoint => &[Line, Plane],
        }
    }

    #[must_use]
    pub const fn number(self) -> Option<DatumNumber> {
        match self {
            Self::OffsetPlane => Some(DatumNumber::Offset),
            Self::AnglePlane | Self::TangentPlane => Some(DatumNumber::Angle),
            _ => None,
        }
    }

    /// Whether it can be turned around. The other ones face or run the way their inputs say.
    #[must_use]
    pub const fn turns(self) -> bool {
        matches!(
            self,
            Self::PointsPlane
                | Self::LineAndPointPlane
                | Self::TangentPlane
                | Self::LineAxis
                | Self::PointsAxis
                | Self::PlanesAxis
        )
    }
}

crate::named::commands! { "kind",
/// A plane, line or point a datum is made from.
#[derive(Eq)]
pub enum DatumInput {
    /// An origin plane.
    Plane {
        #[serde(deserialize_with = "crate::string_enum")]
        plane: Plane,
    },
    /// An origin axis.
    Axis {
        #[serde(deserialize_with = "crate::string_enum")]
        axis: Axis,
    },
    /// An earlier datum. A datum plane is also a line, its normal.
    Datum {
        step: Target,
    },
    /// A line or point of an earlier sketch.
    SketchItem {
        sketch: Target,
        item: Target,
    },
    /// A flat face is a plane or its normal, a round face or edge its axis, a
    /// straight edge a line. As a point take a vertex, or a circular edge for
    /// its center.
    Pick {
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::datum_pick"))]
        pick: Selection,
    },
}
}

impl DatumInput {
    const fn fits(&self, role: DatumRole) -> bool {
        use DatumRole::{Cylinder, Line, Plane, Point};
        match self {
            Self::Plane { .. } => matches!(role, Plane),
            Self::Axis { .. } => matches!(role, Line),
            Self::Datum { .. } => !matches!(role, Cylinder),
            Self::SketchItem { .. } => matches!(role, Line | Point),
            Self::Pick { pick } => match pick.kind {
                SelectionKind::Face => !matches!(role, Point),
                SelectionKind::Edge => matches!(role, Line | Point),
                SelectionKind::Vertex => matches!(role, Point),
                _ => false,
            },
        }
    }

    fn check(&mut self, visit: &mut impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Plane { .. } | Self::Axis { .. } => true,
            Self::Datum { step } => visit(step),
            Self::SketchItem { sketch, item } => visit(sketch) && visit(item),
            Self::Pick { pick } => {
                pick.path.is_empty()
                    && !pick.snapshot.is_nil()
                    && !pick.document.is_nil()
                    && !pick.id.is_nil()
            }
        }
    }
}

/// What a command says about a datum.
#[derive(Clone, Copy, Debug)]
pub struct Datum<'a> {
    pub kind: DatumKind,
    pub inputs: &'a [DatumInput],
    pub offset_mm: Option<f64>,
    pub angle_deg: Option<f64>,
    pub flip: bool,
}

impl Datum<'_> {
    /// The offset or angle it is given.
    #[must_use]
    pub const fn value(&self) -> Option<f64> {
        match self.kind.number() {
            Some(DatumNumber::Offset) => self.offset_mm,
            Some(DatumNumber::Angle) => self.angle_deg,
            None => None,
        }
    }

    fn picks(&self) -> impl Iterator<Item = &Selection> {
        self.inputs.iter().filter_map(|input| match input {
            DatumInput::Pick { pick } => Some(pick),
            _ => None,
        })
    }

    pub(super) fn selections(&self) -> Vec<Selection> {
        self.picks().cloned().collect()
    }

    /// Whether the inputs and numbers belong to the kind.
    pub(super) fn valid(&self) -> bool {
        let roles = self.kind.roles();
        let optional = usize::from(self.kind == DatumKind::TangentPlane);
        let number = self.kind.number();
        let mut picks = self.picks();
        let first = picks.next();
        (roles.len() - optional..=roles.len()).contains(&self.inputs.len())
            && self
                .inputs
                .iter()
                .zip(roles)
                .all(|(input, role)| input.fits(*role))
            && first.is_none_or(|first| {
                picks.all(|pick| (pick.snapshot, pick.document) == (first.snapshot, first.document))
            })
            && (self.offset_mm.is_none() || number == Some(DatumNumber::Offset))
            && (self.angle_deg.is_none() || number == Some(DatumNumber::Angle))
            && self.offset_mm.is_none_or(coordinate)
            && self.angle_deg.is_none_or(|angle| angle.abs() <= 360.)
            && (!self.flip || self.kind.turns())
    }
}

pub(super) fn visit(inputs: &mut [DatumInput], mut visit: impl FnMut(&mut Target) -> bool) -> bool {
    inputs.iter_mut().all(|input| input.check(&mut visit))
}
