//! Typed sketch operations. All sketch coordinates are in the plane's local XY frame.
use super::Exposure;
use serde::Deserialize;
use uuid::Uuid;

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Target {
    Id(Uuid),
    Named {
        #[serde(rename = "ref")]
        #[cfg_attr(feature = "schema", schemars(regex(pattern = "^[a-zA-Z0-9_]{1,64}$")))]
        alias: String,
    },
}

impl Target {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Id(id) => !id.is_nil(),
            Self::Named { alias } => super::batch::name(alias),
        }
    }

    #[must_use]
    pub const fn id(&self) -> Option<Uuid> {
        match self {
            Self::Id(id) => Some(*id),
            Self::Named { .. } => None,
        }
    }

    pub fn resolve(&mut self, resolve: &mut impl FnMut(&str) -> Option<Uuid>) -> bool {
        if let Self::Named { alias } = self {
            if !super::batch::name(alias) {
                return false;
            }
            let Some(id) = resolve(alias) else {
                return false;
            };
            *self = Self::Id(id);
        }
        self.id().is_some_and(|id| !id.is_nil())
    }
}

/// Bound the stored expression as well as the input when converting a radius to a diameter.
pub const MAX_TEXT_BYTES: usize = super::MAX_TEXT;

pub(super) fn text(s: &str) -> bool {
    !s.trim().is_empty()
        && s.len() <= MAX_TEXT_BYTES
        && !s.chars().any(char::is_control)
        && super::text(s) == s
}
#[must_use]
pub const fn coordinate(x: f64) -> bool {
    x.abs() <= 1_000_000.0
}
const fn xy([x, y]: [f64; 2]) -> bool {
    coordinate(x) && coordinate(y)
}
#[must_use]
pub fn length(x: f64) -> bool {
    (0.001..=1_000_000.0).contains(&x)
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plane {
    Xy,
    Xz,
    Yz,
}

/// The defining circle passes through the corners or touches each edge.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PolygonFit {
    Inscribed,
    Circumscribed,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    Aligned,
    Horizontal,
    Vertical,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Mm,
    Deg,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    Center,
    Corner,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Length {
    Millimeters(#[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))] f64),
    Expression(#[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))] String),
}

impl Length {
    fn valid(&self) -> bool {
        match self {
            Self::Millimeters(value) => length(*value),
            Self::Expression(expression) => text(expression),
        }
    }
}

/// A signed position in the sketch's local frame, in mm or a length expression.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Coordinate {
    Millimeters(
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))] f64,
    ),
    Expression(#[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))] String),
}

impl Coordinate {
    fn valid(&self) -> bool {
        match self {
            Self::Millimeters(value) => coordinate(*value),
            Self::Expression(expression) => text(expression),
        }
    }
}

crate::named::commands! {
/// One sketch command without its fields.
Action, "action",
pub enum Edit {
    Create {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        plane: Plane,
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        offset_mm: f64,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::angle))]
    Dimension {
        sketch: Target,
        constraint: Target,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        value: f64,
        unit: Unit,
        #[serde(default)]
        replace_expression: bool,
    },
    Expression {
        sketch: Target,
        constraint: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        expression: String,
        unit: Unit,
    },
    Point {
        sketch: Target,
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        xy_mm: [f64; 2],
        #[serde(default)]
        fixed: bool,
    },
    MovePoint {
        sketch: Target,
        point: Target,
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        xy_mm: [f64; 2],
    },
    ReleaseFix {
        sketch: Target,
        geometry: Target,
    },
    Rectangle {
        sketch: Target,
        anchor: Anchor,
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        xy_mm: [f64; 2],
        width_mm: Length,
        height_mm: Length,
    },
    RoundProfile {
        sketch: Target,
        x_mm: Coordinate,
        y_mm: Coordinate,
        #[cfg_attr(feature = "schema", schemars(extend("maximum" = 500_000)))]
        radius_mm: Length,
    },
    RegularPolygon {
        sketch: Target,
        x_mm: Coordinate,
        y_mm: Coordinate,
        #[cfg_attr(feature = "schema", schemars(extend("maximum" = 500_000)))]
        radius_mm: Length,
        #[cfg_attr(feature = "schema", schemars(range(min = 3, max = 32)))]
        sides: u32,
        #[serde(deserialize_with = "crate::string_enum")]
        fit: PolygonFit,
    },
    Slot {
        sketch: Target,
        x_mm: Coordinate,
        y_mm: Coordinate,
        spacing_mm: Length,
        width_mm: Length,
        #[serde(default)]
        vertical: bool,
    },
    Spline {
        sketch: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 3, max = 16), transform = crate::schema::pair))]
        through: Vec<Target>,
        #[serde(default)]
        closed: bool,
    },
    SetCoordinate {
        sketch: Target,
        constraint: Target,
        offset_mm: Coordinate,
        #[serde(default)]
        replace_expression: bool,
    },
    Line {
        sketch: Target,
        start: Target,
        end: Target,
    },
    Circle {
        sketch: Target,
        center: Target,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        radius_mm: f64,
    },
    Arc {
        sketch: Target,
        start: Target,
        end: Target,
        center: Target,
    },
    Ellipse {
        sketch: Target,
        center: Target,
        major: Target,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        minor_mm: f64,
    },
    Construction {
        sketch: Target,
        entity: Target,
        construction: bool,
    },
    Keep {
        sketch: Target,
        constraint: Target,
    },
    RemoveConstraint {
        sketch: Target,
        constraint: Target,
    },
    Constrain {
        sketch: Target,
        relation: Relation,
    },
    PlaceDimension {
        sketch: Target,
        constraint: Target,
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        along_mm: f64,
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        across_mm: f64,
    },
    Plane {
        sketch: Target,
        plane: Plane,
    },
    Offset {
        sketch: Target,
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        offset_mm: f64,
    },
    Trim {
        sketch: Target,
        entity: Target,
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        at_mm: [f64; 2],
    },
    Extend {
        sketch: Target,
        entity: Target,
        endpoint: Target,
    },
}
}

impl Action {
    /// Every command states here whether an assistant may call it.
    #[must_use]
    pub const fn exposure(self) -> Exposure {
        match self {
            Self::Create
            | Self::Dimension
            | Self::Expression
            | Self::Point
            | Self::MovePoint
            | Self::ReleaseFix
            | Self::Rectangle
            | Self::RoundProfile
            | Self::RegularPolygon
            | Self::Slot
            | Self::Spline
            | Self::SetCoordinate
            | Self::Line
            | Self::Circle
            | Self::Arc
            | Self::Ellipse
            | Self::Construction
            | Self::Keep
            | Self::RemoveConstraint
            | Self::Constrain
            | Self::PlaceDimension
            | Self::Plane
            | Self::Offset
            | Self::Trim
            | Self::Extend => Exposure::Open,
        }
    }
}

crate::named::commands! {
/// One geometric relation of [`Edit::Constrain`] without its fields.
RelationKind, "kind",
pub enum Relation {
    Horizontal {
        line: Target,
    },
    Vertical {
        line: Target,
    },
    HorizontalPoints {
        a: Target,
        b: Target,
    },
    VerticalPoints {
        a: Target,
        b: Target,
    },
    Coincident {
        a: Target,
        b: Target,
    },
    Parallel {
        a: Target,
        b: Target,
    },
    Perpendicular {
        a: Target,
        b: Target,
    },
    EqualLength {
        a: Target,
        b: Target,
    },
    EqualDistance {
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        a: [Target; 2],
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        b: [Target; 2],
    },
    EqualRadius {
        a: Target,
        b: Target,
    },
    Concentric {
        a: Target,
        b: Target,
    },
    Collinear {
        a: Target,
        b: Target,
    },
    Tangent {
        a: Target,
        b: Target,
    },
    Symmetric {
        a: Target,
        b: Target,
        axis: Target,
    },
    MidpointBetween {
        point: Target,
        a: Target,
        b: Target,
    },
    Midpoint {
        point: Target,
        line: Target,
    },
    PointOnEntity {
        point: Target,
        entity: Target,
    },
    Fix {
        geometry: Target,
    },
    Distance {
        a: Target,
        b: Target,
        axis: Axis,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        distance_mm: f64,
    },
    Radius {
        entity: Target,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        radius_mm: f64,
    },
    PointLineDistance {
        point: Target,
        line: Target,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        distance_mm: f64,
    },
    Angle {
        a: Target,
        b: Target,
        #[cfg_attr(feature = "schema", schemars(range(min = -180, max = 180), transform = crate::schema::signed_angle))]
        angle_deg: f64,
        reversed: bool,
    },
}
}

impl Relation {
    fn check(&mut self, visit: &mut impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Horizontal { line } | Self::Vertical { line } | Self::Fix { geometry: line } => {
                visit(line)
            }
            Self::Coincident { a, b }
            | Self::HorizontalPoints { a, b }
            | Self::VerticalPoints { a, b }
            | Self::Tangent { a, b }
            | Self::Parallel { a, b }
            | Self::Perpendicular { a, b }
            | Self::EqualLength { a, b }
            | Self::EqualRadius { a, b }
            | Self::Concentric { a, b }
            | Self::Collinear { a, b }
            | Self::Midpoint { point: a, line: b }
            | Self::PointOnEntity {
                point: a,
                entity: b,
            } => visit(a) && visit(b),
            Self::Symmetric { a, b, axis: c } | Self::MidpointBetween { a, b, point: c } => {
                visit(a) && visit(b) && visit(c)
            }
            Self::EqualDistance { a, b } => a.iter_mut().chain(b).all(visit),
            Self::Distance {
                a, b, distance_mm, ..
            }
            | Self::PointLineDistance {
                point: a,
                line: b,
                distance_mm,
            } => visit(a) && visit(b) && length(*distance_mm),
            Self::Radius { entity, radius_mm } => visit(entity) && length(*radius_mm),
            Self::Angle {
                a, b, angle_deg, ..
            } => visit(a) && visit(b) && (0.001..=180.).contains(&angle_deg.abs()),
        }
    }
}

impl Edit {
    #[must_use]
    pub fn valid(&self) -> bool {
        self.clone().check(|target| target.valid())
    }

    /// The dispatcher only resolves earlier outputs in the same document.
    pub fn resolve(&mut self, mut resolve: impl FnMut(&str) -> Option<Uuid>) -> bool {
        self.check(|target| target.resolve(&mut resolve))
    }

    fn check(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        self.visit_targets(&mut visit) && self.valid_values()
    }

    fn visit_targets(&mut self, visit: &mut impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Create { .. } => true,
            Self::Point { sketch, .. }
            | Self::Rectangle { sketch, .. }
            | Self::RoundProfile { sketch, .. }
            | Self::RegularPolygon { sketch, .. }
            | Self::Slot { sketch, .. }
            | Self::Plane { sketch, .. }
            | Self::Offset { sketch, .. } => visit(sketch),
            Self::Dimension {
                sketch, constraint, ..
            }
            | Self::Expression {
                sketch, constraint, ..
            }
            | Self::SetCoordinate {
                sketch, constraint, ..
            }
            | Self::Keep { sketch, constraint }
            | Self::RemoveConstraint { sketch, constraint }
            | Self::PlaceDimension {
                sketch, constraint, ..
            } => visit(sketch) && visit(constraint),
            Self::MovePoint { sketch, point, .. }
            | Self::Circle {
                sketch,
                center: point,
                ..
            } => visit(sketch) && visit(point),
            Self::ReleaseFix { sketch, geometry }
            | Self::Construction {
                sketch,
                entity: geometry,
                ..
            }
            | Self::Trim {
                sketch,
                entity: geometry,
                ..
            } => visit(sketch) && visit(geometry),
            Self::Spline {
                sketch, through, ..
            } => {
                (3..=16).contains(&through.len()) && visit(sketch) && through.iter_mut().all(visit)
            }
            Self::Line { sketch, start, end } => visit(sketch) && visit(start) && visit(end),
            Self::Arc {
                sketch,
                start,
                end,
                center,
            } => visit(sketch) && visit(start) && visit(end) && visit(center),
            Self::Ellipse {
                sketch,
                center,
                major,
                ..
            } => visit(sketch) && visit(center) && visit(major),
            Self::Constrain { sketch, relation } => visit(sketch) && relation.check(visit),
            Self::Extend {
                sketch,
                entity,
                endpoint,
            } => visit(sketch) && visit(entity) && visit(endpoint),
        }
    }

    fn valid_values(&self) -> bool {
        match self {
            Self::Create {
                name, offset_mm, ..
            } => text(name) && coordinate(*offset_mm),
            Self::Dimension { value, unit, .. } => {
                length(*value) && (*unit == Unit::Mm || *value <= 180.)
            }
            Self::Expression { expression, .. } => text(expression),
            Self::Point { xy_mm, .. }
            | Self::MovePoint { xy_mm, .. }
            | Self::Trim { at_mm: xy_mm, .. } => xy(*xy_mm),
            Self::Rectangle {
                xy_mm,
                width_mm,
                height_mm,
                ..
            } => xy(*xy_mm) && width_mm.valid() && height_mm.valid(),
            Self::RegularPolygon { sides, .. } if !(3..=32).contains(sides) => false,
            Self::RegularPolygon {
                x_mm,
                y_mm,
                radius_mm,
                ..
            }
            | Self::RoundProfile {
                x_mm,
                y_mm,
                radius_mm,
                ..
            } => {
                x_mm.valid() && y_mm.valid() && radius_mm.valid()
                    // A circle's editable dimension is its diameter.
                    && !matches!(radius_mm, Length::Millimeters(r) if *r > 500_000.)
            }
            Self::Slot {
                x_mm,
                y_mm,
                spacing_mm,
                width_mm,
                ..
            } => x_mm.valid() && y_mm.valid() && spacing_mm.valid() && width_mm.valid(),
            // Distinct names can designate the same point after resolution.
            Self::Spline { through, .. } => through
                .iter()
                .enumerate()
                .all(|(i, point)| !through[..i].contains(point)),
            Self::SetCoordinate { offset_mm, .. } => offset_mm.valid(),
            Self::Circle { radius_mm, .. }
            | Self::Ellipse {
                minor_mm: radius_mm,
                ..
            } => length(*radius_mm),
            Self::PlaceDimension {
                along_mm,
                across_mm,
                ..
            } => coordinate(*along_mm) && coordinate(*across_mm),
            Self::Offset { offset_mm, .. } => coordinate(*offset_mm),
            Self::ReleaseFix { .. }
            | Self::Line { .. }
            | Self::Arc { .. }
            | Self::Construction { .. }
            | Self::Keep { .. }
            | Self::RemoveConstraint { .. }
            | Self::Constrain { .. }
            | Self::Plane { .. }
            | Self::Extend { .. } => true,
        }
    }
}
