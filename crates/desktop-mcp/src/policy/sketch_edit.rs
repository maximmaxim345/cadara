//! Typed sketch operations. All sketch coordinates are in the plane's local XY frame.
use serde::Deserialize;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Target {
    Id(Uuid),
    Named {
        #[serde(rename = "ref")]
        alias: String,
    },
}

impl Target {
    #[must_use]
    pub const fn id(&self) -> Option<Uuid> {
        match self {
            Self::Id(id) => Some(*id),
            Self::Named { .. } => None,
        }
    }

    pub fn resolve(&mut self, resolve: &mut impl FnMut(&str) -> Option<Uuid>) -> bool {
        if let Self::Named { alias } = self {
            if !(1..=64).contains(&alias.len())
                || !alias
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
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

pub(super) fn text(s: &str) -> bool {
    !s.trim().is_empty()
        && s.len() <= 1024
        && !s.chars().any(char::is_control)
        && super::text(s) == s
}
pub(super) const fn coordinate(x: f64) -> bool {
    x.abs() <= 1_000_000.0
}
#[must_use]
pub fn length(x: f64) -> bool {
    (0.001..=1_000_000.0).contains(&x)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plane {
    Xy,
    Xz,
    Yz,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    Aligned,
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Mm,
    Deg,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Create {
        name: String,
        plane: Plane,
        #[serde(default)]
        offset_mm: f64,
    },
    Dimension {
        sketch: Target,
        constraint: Target,
        value: f64,
        unit: Unit,
        #[serde(default)]
        replace_expression: bool,
    },
    Expression {
        sketch: Target,
        constraint: Target,
        expression: String,
        unit: Unit,
    },
    Point {
        sketch: Target,
        xy_mm: [f64; 2],
        #[serde(default)]
        fixed: bool,
    },
    Line {
        sketch: Target,
        start: Target,
        end: Target,
    },
    Circle {
        sketch: Target,
        center: Target,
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
        along_mm: f64,
        across_mm: f64,
    },
    Plane {
        sketch: Target,
        plane: Plane,
    },
    Offset {
        sketch: Target,
        offset_mm: f64,
    },
    Trim {
        sketch: Target,
        entity: Target,
        at_mm: [f64; 2],
    },
    Extend {
        sketch: Target,
        entity: Target,
        endpoint: Target,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Relation {
    Horizontal {
        line: Target,
    },
    Vertical {
        line: Target,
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
        distance_mm: f64,
    },
    Radius {
        entity: Target,
        radius_mm: f64,
    },
    PointLineDistance {
        point: Target,
        line: Target,
        distance_mm: f64,
    },
    Angle {
        a: Target,
        b: Target,
        angle_deg: f64,
        reversed: bool,
    },
}

impl Relation {
    fn resolve(&mut self, resolve: &mut impl FnMut(&str) -> Option<Uuid>) -> bool {
        match self {
            Self::Horizontal { line } | Self::Vertical { line } | Self::Fix { geometry: line } => {
                line.resolve(resolve)
            }
            Self::Coincident { a, b }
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
            } => a.resolve(resolve) && b.resolve(resolve),
            Self::Distance {
                a, b, distance_mm, ..
            }
            | Self::PointLineDistance {
                point: a,
                line: b,
                distance_mm,
            } => a.resolve(resolve) && b.resolve(resolve) && length(*distance_mm),
            Self::Radius { entity, radius_mm } => entity.resolve(resolve) && length(*radius_mm),
            Self::Angle {
                a, b, angle_deg, ..
            } => {
                a.resolve(resolve)
                    && b.resolve(resolve)
                    && (0.001..=180.).contains(&angle_deg.abs())
            }
        }
    }
}

impl Edit {
    #[must_use]
    pub fn valid(&self) -> bool {
        self.clone().resolve(|_| Some(Uuid::max()))
    }

    /// The dispatcher only resolves earlier outputs in the same document.
    pub fn resolve(&mut self, mut resolve: impl FnMut(&str) -> Option<Uuid>) -> bool {
        let resolve = &mut resolve;
        match self {
            Self::Create {
                name, offset_mm, ..
            } => text(name) && coordinate(*offset_mm),
            Self::Dimension {
                sketch,
                constraint,
                value,
                unit,
                ..
            } => {
                sketch.resolve(resolve)
                    && constraint.resolve(resolve)
                    && length(*value)
                    && (*unit == Unit::Mm || *value <= 180.)
            }
            Self::Expression {
                sketch,
                constraint,
                expression,
                ..
            } => sketch.resolve(resolve) && constraint.resolve(resolve) && text(expression),
            Self::Point { sketch, xy_mm, .. } => {
                sketch.resolve(resolve) && xy_mm.iter().copied().all(coordinate)
            }
            Self::Line { sketch, start, end } => {
                sketch.resolve(resolve) && start.resolve(resolve) && end.resolve(resolve)
            }
            Self::Circle {
                sketch,
                center,
                radius_mm,
            } => sketch.resolve(resolve) && center.resolve(resolve) && length(*radius_mm),
            Self::Arc {
                sketch,
                start,
                end,
                center,
            } => {
                sketch.resolve(resolve)
                    && start.resolve(resolve)
                    && end.resolve(resolve)
                    && center.resolve(resolve)
            }
            Self::Ellipse {
                sketch,
                center,
                major,
                minor_mm,
            } => {
                sketch.resolve(resolve)
                    && center.resolve(resolve)
                    && major.resolve(resolve)
                    && length(*minor_mm)
            }
            Self::Construction { sketch, entity, .. }
            | Self::Keep {
                sketch,
                constraint: entity,
            }
            | Self::RemoveConstraint {
                sketch,
                constraint: entity,
            } => sketch.resolve(resolve) && entity.resolve(resolve),
            Self::Constrain { sketch, relation } => {
                sketch.resolve(resolve) && relation.resolve(resolve)
            }
            Self::PlaceDimension {
                sketch,
                constraint,
                along_mm,
                across_mm,
            } => {
                sketch.resolve(resolve)
                    && constraint.resolve(resolve)
                    && coordinate(*along_mm)
                    && coordinate(*across_mm)
            }
            Self::Plane { sketch, .. } => sketch.resolve(resolve),
            Self::Offset { sketch, offset_mm } => sketch.resolve(resolve) && coordinate(*offset_mm),
            Self::Extend {
                sketch,
                entity,
                endpoint,
            } => sketch.resolve(resolve) && entity.resolve(resolve) && endpoint.resolve(resolve),
            Self::Trim {
                sketch,
                entity,
                at_mm,
            } => {
                sketch.resolve(resolve)
                    && entity.resolve(resolve)
                    && at_mm.iter().copied().all(coordinate)
            }
        }
    }
}
