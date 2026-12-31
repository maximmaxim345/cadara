//! Typed sketch operations. All sketch coordinates are in the plane's local XY frame.
use super::{part_edit, Exposure, Selection, SelectionKind};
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

/// Most curves, points or corners one edit names.
pub const MAX_PICKS: usize = 64;
/// Most copies of a pattern, the original among them, in both directions together.
pub const MAX_INSTANCES: u32 = 500;
/// Most characters of a text.
pub const MAX_LETTERS: usize = 200;

/// Missing fields keep their values. An explicit null must never fill a hole.
fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(input).map(Some)
}

/// As [`present`], for a name of a list.
fn named<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    crate::string_enum(input).map(Some)
}

/// The second row of a linear pattern.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub line: Target,
    #[cfg_attr(feature = "schema", schemars(range(min = 2, max = 500)))]
    pub count: u32,
    #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000), transform = crate::schema::nonzero))]
    pub spacing_mm: f64,
}

crate::named::commands! { "kind",
/// How a pattern places its copies. A stored pattern keeps its kind.
pub enum Layout {
    /// Copies at a distance. A negative one goes to the other side.
    Offset {
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000), transform = crate::schema::nonzero))]
        distance_mm: f64,
    },
    Mirror {
        line: Target,
    },
    Linear {
        line: Target,
        #[cfg_attr(feature = "schema", schemars(range(min = 2, max = 500)))]
        count: u32,
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000), transform = crate::schema::nonzero))]
        spacing_mm: f64,
        #[serde(default, deserialize_with = "crate::named::object")]
        #[cfg_attr(feature = "schema", schemars(with = "Row", default))]
        second: Option<Row>,
    },
    Circular {
        center: Target,
        #[cfg_attr(feature = "schema", schemars(range(min = 2, max = 500)))]
        count: u32,
        #[cfg_attr(feature = "schema", schemars(range(min = -360, max = 360), transform = crate::schema::nonzero))]
        angle_deg: f64,
        /// The angle lies between two copies, not across all of them.
        #[serde(default)]
        per_copy: bool,
    },
}
}

crate::named::commands! { "kind",
/// What a corner becomes. A stored fillet stays a fillet and a chamfer a chamfer.
pub enum Corner {
    Fillet {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        radius_mm: f64,
    },
    Chamfer {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        distance_mm: f64,
    },
    ChamferDistances {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        first_mm: f64,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        second_mm: f64,
        /// Swaps the two curves of each corner.
        #[serde(default)]
        flip: bool,
    },
    ChamferAngle {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        distance_mm: f64,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.1, max = 179.9)))]
        angle_deg: f64,
        /// Swaps the two curves of each corner.
        #[serde(default)]
        flip: bool,
    },
}
}

crate::named::commands! { "kind",
/// What a driven dimension measures.
#[derive(Eq)]
pub enum Measure {
    Distance {
        a: Target,
        b: Target,
        axis: Axis,
    },
    PointLineDistance {
        point: Target,
        line: Target,
    },
    Radius {
        entity: Target,
    },
    Angle {
        a: Target,
        b: Target,
        reversed: bool,
    },
}
}

/// A font every copy of the app has.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Font {
    #[default]
    Sans,
    Serif,
    Stencil,
    Mono,
}

/// Where along its curve a text sits.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// Where across its curve a text sits.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stands {
    #[default]
    OnLine,
    Middle,
    Under,
}

crate::named::commands! {
/// One sketch command without its fields.
Action, "action",
pub enum Edit {
    Create {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        /// Give this or datum.
        #[serde(default, deserialize_with = "crate::given_name")]
        #[cfg_attr(feature = "schema", schemars(with = "Plane", default))]
        plane: Option<Plane>,
        /// A datum plane step to draw on.
        #[serde(default, deserialize_with = "crate::given")]
        #[cfg_attr(feature = "schema", schemars(with = "Target", default))]
        datum: Option<Target>,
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
        /// Give this or datum.
        #[serde(default, deserialize_with = "crate::given_name")]
        #[cfg_attr(feature = "schema", schemars(with = "Plane", default))]
        plane: Option<Plane>,
        /// A datum plane step before the sketch.
        #[serde(default, deserialize_with = "crate::given")]
        #[cfg_attr(feature = "schema", schemars(with = "Target", default))]
        datum: Option<Target>,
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
    /// Points, curves and polygons, or one pattern or fillet on its own.
    Delete {
        sketch: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 64), transform = crate::schema::pair))]
        geometry: Vec<Target>,
    },
    /// The radius of a circle, or the short one of an ellipse, that no dimension sets.
    Resize {
        sketch: Target,
        entity: Target,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        radius_mm: f64,
    },
    Pattern {
        sketch: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 64), transform = crate::schema::pair))]
        curves: Vec<Target>,
        layout: Layout,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pattern_change))]
    EditPattern {
        sketch: Target,
        pattern: Target,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Vec<Target>", default, length(min = 1, max = 64), transform = crate::schema::pair))]
        curves: Option<Vec<Target>>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Layout", default))]
        layout: Option<Layout>,
    },
    /// Corners are the points where two curves meet.
    Corner {
        sketch: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 64), transform = crate::schema::pair))]
        corners: Vec<Target>,
        shape: Corner,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::corner_change))]
    EditCorner {
        sketch: Target,
        fillet: Target,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Vec<Target>", default, length(min = 1, max = 64), transform = crate::schema::pair))]
        corners: Option<Vec<Target>>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Corner", default))]
        shape: Option<Corner>,
    },
    /// Leaves plain arcs or lines with their constraints.
    ReleaseCorner {
        sketch: Target,
        fillet: Target,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::transform_change))]
    Transform {
        sketch: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 64), transform = crate::schema::pair))]
        geometry: Vec<Target>,
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        move_mm: [f64; 2],
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(range(min = -360, max = 360)))]
        angle_deg: f64,
        #[serde(default = "same_size")]
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1000)))]
        scale: f64,
        /// The point it turns and scales about, else the middle of the geometry.
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "Target", default))]
        about: Option<Target>,
        #[serde(default)]
        copy: bool,
    },
    DrivenDimension {
        sketch: Target,
        measure: Measure,
    },
    /// Letters along a line, an arc or a spline of the sketch.
    Text {
        sketch: Target,
        curve: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
        content: String,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        height_mm: f64,
        #[serde(default, deserialize_with = "crate::string_enum")]
        font: Font,
        #[serde(default, deserialize_with = "crate::string_enum")]
        align: Align,
        #[serde(default, deserialize_with = "crate::string_enum")]
        stands: Stands,
        /// Runs from the end of its curve to the start, on its other side.
        #[serde(default)]
        turned: bool,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::text_change))]
    EditText {
        sketch: Target,
        text: Target,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "String", default, length(min = 1, max = 200)))]
        content: Option<String>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        height_mm: Option<f64>,
        #[serde(default, deserialize_with = "named")]
        #[cfg_attr(feature = "schema", schemars(with = "Font", default))]
        font: Option<Font>,
        #[serde(default, deserialize_with = "named")]
        #[cfg_attr(feature = "schema", schemars(with = "Align", default))]
        align: Option<Align>,
        #[serde(default, deserialize_with = "named")]
        #[cfg_attr(feature = "schema", schemars(with = "Stands", default))]
        stands: Option<Stands>,
        #[serde(default, deserialize_with = "present")]
        #[cfg_attr(feature = "schema", schemars(with = "bool", default))]
        turned: Option<bool>,
    },
    /// Edges of the model, and those around faces, as references of the sketch that follow them.
    Project {
        sketch: Target,
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::edges_and_faces"))]
        picks: Vec<Selection>,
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
            | Self::Extend
            | Self::Delete
            | Self::Resize
            | Self::Pattern
            | Self::EditPattern
            | Self::Corner
            | Self::EditCorner
            | Self::ReleaseCorner
            | Self::Transform
            | Self::DrivenDimension
            | Self::Text
            | Self::EditText
            | Self::Project => Exposure::Open,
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

const fn same_size() -> f64 {
    1.
}

/// Up to [`MAX_PICKS`] of them, each once. Distinct names can designate the same one.
fn several(items: &mut [Target], visit: &mut impl FnMut(&mut Target) -> bool) -> bool {
    (1..=MAX_PICKS).contains(&items.len())
        && items.iter_mut().all(visit)
        && items
            .iter()
            .enumerate()
            .all(|(index, item)| !items[..index].contains(item))
}

fn letters(content: &str) -> bool {
    !content.trim().is_empty()
        && content.chars().count() <= MAX_LETTERS
        && !content.chars().any(super::hidden)
}

fn signed(x: f64) -> bool {
    length(x.abs())
}

fn count(instances: u32) -> bool {
    (2..=MAX_INSTANCES).contains(&instances)
}

impl Layout {
    fn visit(&mut self, visit: &mut impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Offset { .. } => true,
            Self::Mirror { line } => visit(line),
            Self::Linear { line, second, .. } => {
                visit(line) && second.as_mut().is_none_or(|row| visit(&mut row.line))
            }
            Self::Circular { center, .. } => visit(center),
        }
    }

    fn valid(&self) -> bool {
        match self {
            Self::Offset { distance_mm } => signed(*distance_mm),
            Self::Mirror { .. } => true,
            Self::Linear {
                count: first,
                spacing_mm,
                second,
                ..
            } => {
                count(*first)
                    && signed(*spacing_mm)
                    && second.as_ref().is_none_or(|row| {
                        count(row.count)
                            && signed(row.spacing_mm)
                            && first.saturating_mul(row.count) <= MAX_INSTANCES
                    })
            }
            Self::Circular {
                count: copies,
                angle_deg,
                ..
            } => count(*copies) && (0.001..=360.).contains(&angle_deg.abs()),
        }
    }
}

impl Corner {
    fn valid(&self) -> bool {
        match self {
            Self::Fillet { radius_mm: size } | Self::Chamfer { distance_mm: size } => length(*size),
            Self::ChamferDistances {
                first_mm,
                second_mm,
                ..
            } => length(*first_mm) && length(*second_mm),
            Self::ChamferAngle {
                distance_mm,
                angle_deg,
                ..
            } => length(*distance_mm) && (0.1..=179.9).contains(angle_deg),
        }
    }
}

impl Measure {
    fn visit(&mut self, visit: &mut impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Distance { a, b, .. }
            | Self::PointLineDistance { point: a, line: b }
            | Self::Angle { a, b, .. } => visit(a) && visit(b),
            Self::Radius { entity } => visit(entity),
        }
    }
}

impl Edit {
    /// The picks of the model a command takes, which the host resolves for the grant.
    #[must_use]
    pub fn selections(&self) -> &[Selection] {
        match self {
            Self::Project { picks, .. } => picks,
            _ => &[],
        }
    }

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

    #[allow(clippy::too_many_lines, reason = "one arm per edit")]
    fn visit_targets(&mut self, visit: &mut impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Create { datum, .. } => datum.as_mut().is_none_or(visit),
            Self::Plane { sketch, datum, .. } => visit(sketch) && datum.as_mut().is_none_or(visit),
            Self::Point { sketch, .. }
            | Self::Rectangle { sketch, .. }
            | Self::RoundProfile { sketch, .. }
            | Self::RegularPolygon { sketch, .. }
            | Self::Slot { sketch, .. }
            | Self::Offset { sketch, .. }
            | Self::Project { sketch, .. } => visit(sketch),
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
            Self::Delete { sketch, geometry } => visit(sketch) && several(geometry, visit),
            Self::Pattern {
                sketch,
                curves,
                layout,
            } => visit(sketch) && several(curves, visit) && layout.visit(visit),
            Self::EditPattern {
                sketch,
                pattern,
                curves,
                layout,
            } => {
                visit(sketch)
                    && visit(pattern)
                    && curves.as_mut().is_none_or(|curves| several(curves, visit))
                    && layout.as_mut().is_none_or(|layout| layout.visit(visit))
            }
            Self::Corner {
                sketch, corners, ..
            } => visit(sketch) && several(corners, visit),
            Self::EditCorner {
                sketch,
                fillet,
                corners,
                ..
            } => {
                visit(sketch)
                    && visit(fillet)
                    && corners
                        .as_mut()
                        .is_none_or(|corners| several(corners, visit))
            }
            Self::Resize {
                sketch,
                entity: item,
                ..
            }
            | Self::ReleaseCorner {
                sketch,
                fillet: item,
            }
            | Self::Text {
                sketch,
                curve: item,
                ..
            }
            | Self::EditText {
                sketch, text: item, ..
            } => visit(sketch) && visit(item),
            Self::Transform {
                sketch,
                geometry,
                about,
                ..
            } => visit(sketch) && several(geometry, visit) && about.as_mut().is_none_or(visit),
            Self::DrivenDimension { sketch, measure } => visit(sketch) && measure.visit(visit),
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per edit")]
    fn valid_values(&self) -> bool {
        match self {
            Self::Create {
                name,
                plane,
                datum,
                offset_mm,
            } => {
                text(name)
                    && coordinate(*offset_mm)
                    && crate::one_of(plane.is_some(), datum.is_some())
            }
            Self::Plane { plane, datum, .. } => crate::one_of(plane.is_some(), datum.is_some()),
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
            | Self::Resize { radius_mm, .. }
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
            Self::Pattern { layout, .. } => layout.valid(),
            Self::EditPattern { curves, layout, .. } => {
                (curves.is_some() || layout.is_some()) && layout.as_ref().is_none_or(Layout::valid)
            }
            Self::Corner { shape, .. } => shape.valid(),
            Self::EditCorner { corners, shape, .. } => {
                (corners.is_some() || shape.is_some()) && shape.as_ref().is_none_or(Corner::valid)
            }
            Self::Transform {
                move_mm,
                angle_deg,
                scale,
                ..
            } => {
                xy(*move_mm)
                    && angle_deg.abs() <= 360.
                    && (0.001..=1000.).contains(scale)
                    && (move_mm.iter().any(|by| *by != 0.)
                        || *angle_deg != 0.
                        || (*scale - 1.).abs() > 0.)
            }
            Self::Text {
                content, height_mm, ..
            } => letters(content) && length(*height_mm),
            Self::EditText {
                content,
                height_mm,
                font,
                align,
                stands,
                turned,
                ..
            } => {
                (content.is_some()
                    || height_mm.is_some()
                    || font.is_some()
                    || align.is_some()
                    || stands.is_some()
                    || turned.is_some())
                    && content.as_deref().is_none_or(letters)
                    && height_mm.is_none_or(length)
            }
            Self::Project { picks, .. } => {
                part_edit::picks(picks, &[SelectionKind::Edge, SelectionKind::Face])
            }
            Self::Delete { .. }
            | Self::ReleaseCorner { .. }
            | Self::DrivenDimension { .. }
            | Self::ReleaseFix { .. }
            | Self::Line { .. }
            | Self::Arc { .. }
            | Self::Construction { .. }
            | Self::Keep { .. }
            | Self::RemoveConstraint { .. }
            | Self::Constrain { .. }
            | Self::Extend { .. } => true,
        }
    }
}
