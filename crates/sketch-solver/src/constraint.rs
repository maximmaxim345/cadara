//! Constraint vocabulary and residual evaluation.

use crate::math;
use crate::system::{PointHandle, ScalarHandle, System};

/// One geometric constraint between variables of a [`System`].
///
/// Every variant contributes residual equations that are zero exactly when
/// the constraint is satisfied.
#[derive(Debug, Clone, PartialEq)]
pub enum Constraint {
    /// p == q (two equations).
    Coincident(PointHandle, PointHandle),
    /// a.y == b.y
    Horizontal(PointHandle, PointHandle),
    /// a.x == b.x
    Vertical(PointHandle, PointHandle),
    /// |p - q| == value
    Distance(PointHandle, PointHandle, f64),
    /// q.x - p.x == value
    HorizontalDistance(PointHandle, PointHandle, f64),
    /// q.y - p.y == value
    VerticalDistance(PointHandle, PointHandle, f64),
    /// |point - center| == scalar  (circle/arc membership)
    PointAtRadius {
        center: PointHandle,
        point: PointHandle,
        radius: ScalarHandle,
    },
    /// scalar == value  (driven dimension)
    ScalarValue(ScalarHandle, f64),
    /// r1 == r2
    EqualScalar(ScalarHandle, ScalarHandle),
    /// Signed distance of point to infinite line ab == 0.
    PointOnLine {
        point: PointHandle,
        a: PointHandle,
        b: PointHandle,
    },
    /// Signed distance of point to infinite line ab == value.
    PointLineDistance {
        point: PointHandle,
        a: PointHandle,
        b: PointHandle,
        value: f64,
    },
    /// cross(dir(a), dir(b)) == 0
    Parallel {
        a: (PointHandle, PointHandle),
        b: (PointHandle, PointHandle),
    },
    /// Line b runs along the infinite line a (two equations). Either may repeat what other
    /// constraints already hold without over defining the system.
    Collinear {
        a: (PointHandle, PointHandle),
        b: (PointHandle, PointHandle),
    },
    /// dot(dir(a), dir(b)) == 0
    Perpendicular {
        a: (PointHandle, PointHandle),
        b: (PointHandle, PointHandle),
    },
    /// Signed angle from a to b == radians (wrapped to (-pi, pi]).
    Angle {
        a: (PointHandle, PointHandle),
        b: (PointHandle, PointHandle),
        radians: f64,
    },
    /// |a1 - a0| == |b1 - b0|
    EqualLength {
        a: (PointHandle, PointHandle),
        b: (PointHandle, PointHandle),
    },
    /// Distance from circle center to infinite line == radius.
    TangentLineCircle {
        a: PointHandle,
        b: PointHandle,
        center: PointHandle,
        radius: ScalarHandle,
    },
    /// |c1 - c2| == r1 + r2 (external) or |r1 - r2| (internal).
    TangentCircles {
        c1: PointHandle,
        r1: ScalarHandle,
        c2: PointHandle,
        r2: ScalarHandle,
        internal: bool,
    },
    /// q is the mirror of p across line ab (two equations).
    Symmetric {
        p: PointHandle,
        q: PointHandle,
        a: PointHandle,
        b: PointHandle,
    },
    /// p is the midpoint of ab (two equations).
    Midpoint {
        p: PointHandle,
        a: PointHandle,
        b: PointHandle,
    },
    /// Points and scalars held at given values. Its equations repeat what other constraints
    /// already hold without over defining the system.
    Held {
        points: Vec<(PointHandle, (f64, f64))>,
        scalars: Vec<(ScalarHandle, f64)>,
    },
    /// Soft pull of p toward a target with small weight, used for dragging.
    Drag {
        p: PointHandle,
        target: (f64, f64),
        weight: f64,
    },
}

type Vec2 = (f64, f64);

/// `d(u, v) = v - u`
fn d(u: Vec2, v: Vec2) -> Vec2 {
    (v.0 - u.0, v.1 - u.1)
}

fn cross(a: Vec2, b: Vec2) -> f64 {
    math::mul_add(a.0, b.1, -(a.1 * b.0))
}

fn dot(a: Vec2, b: Vec2) -> f64 {
    math::mul_add(a.0, b.0, a.1 * b.1)
}

fn len(a: Vec2) -> f64 {
    math::hypot(a.0, a.1)
}

/// Wraps an angle into `(-pi, pi]`.
fn wrap(x: f64) -> f64 {
    let w = x.rem_euclid(std::f64::consts::TAU);
    if w > std::f64::consts::PI {
        w - std::f64::consts::TAU
    } else {
        w
    }
}

impl Constraint {
    /// The points and scalars the residuals read.
    pub(crate) fn operands(&self) -> (Vec<PointHandle>, Vec<ScalarHandle>) {
        match *self {
            Self::Coincident(p, q)
            | Self::Horizontal(p, q)
            | Self::Vertical(p, q)
            | Self::Distance(p, q, _)
            | Self::HorizontalDistance(p, q, _)
            | Self::VerticalDistance(p, q, _) => (vec![p, q], vec![]),
            Self::PointAtRadius {
                center,
                point,
                radius,
            } => (vec![center, point], vec![radius]),
            Self::ScalarValue(s, _) => (vec![], vec![s]),
            Self::EqualScalar(r1, r2) => (vec![], vec![r1, r2]),
            Self::PointOnLine { point, a, b }
            | Self::PointLineDistance { point, a, b, .. }
            | Self::Midpoint { p: point, a, b } => (vec![point, a, b], vec![]),
            Self::Parallel { a, b }
            | Self::Collinear { a, b }
            | Self::Perpendicular { a, b }
            | Self::Angle { a, b, .. }
            | Self::EqualLength { a, b } => (vec![a.0, a.1, b.0, b.1], vec![]),
            Self::TangentLineCircle {
                a,
                b,
                center,
                radius,
            } => (vec![a, b, center], vec![radius]),
            Self::TangentCircles { c1, r1, c2, r2, .. } => (vec![c1, c2], vec![r1, r2]),
            Self::Symmetric { p, q, a, b } => (vec![p, q, a, b], vec![]),
            Self::Held {
                ref points,
                ref scalars,
            } => (
                points.iter().map(|(p, _)| *p).collect(),
                scalars.iter().map(|(s, _)| *s).collect(),
            ),
            Self::Drag { p, .. } => (vec![p], vec![]),
        }
    }

    /// Whether its equations may repeat what others hold without over defining the system.
    pub(crate) const fn may_repeat(&self) -> bool {
        matches!(self, Self::Held { .. } | Self::Collinear { .. })
    }

    #[allow(clippy::too_many_lines, reason = "one arm per constraint")]
    pub(crate) fn residuals(&self, sys: &System, out: &mut Vec<f64>) {
        match *self {
            Self::Coincident(p, q) => {
                let (p, q) = (sys.point(p), sys.point(q));
                out.push(p.0 - q.0);
                out.push(p.1 - q.1);
            }
            Self::Horizontal(a, b) => out.push(sys.point(a).1 - sys.point(b).1),
            Self::Vertical(a, b) => out.push(sys.point(a).0 - sys.point(b).0),
            Self::Distance(p, q, value) => {
                out.push(len(d(sys.point(p), sys.point(q))) - value);
            }
            Self::HorizontalDistance(p, q, value) => {
                out.push(sys.point(q).0 - sys.point(p).0 - value);
            }
            Self::VerticalDistance(p, q, value) => {
                out.push(sys.point(q).1 - sys.point(p).1 - value);
            }
            Self::PointAtRadius {
                center,
                point,
                radius,
            } => {
                out.push(len(d(sys.point(center), sys.point(point))) - sys.scalar(radius));
            }
            Self::ScalarValue(s, value) => out.push(sys.scalar(s) - value),
            Self::EqualScalar(r1, r2) => out.push(sys.scalar(r1) - sys.scalar(r2)),
            Self::PointOnLine { point, a, b } => {
                let (a, b, p) = (sys.point(a), sys.point(b), sys.point(point));
                let ab = d(a, b);
                out.push(cross(ab, d(a, p)) / len(ab).max(1e-12));
            }
            Self::PointLineDistance { point, a, b, value } => {
                let (a, b, p) = (sys.point(a), sys.point(b), sys.point(point));
                let ab = d(a, b);
                out.push(cross(ab, d(a, p)) / len(ab).max(1e-12) - value);
            }
            Self::Parallel { a, b } => {
                let da = d(sys.point(a.0), sys.point(a.1));
                let db = d(sys.point(b.0), sys.point(b.1));
                out.push(cross(da, db) / (len(da).max(1e-12) * len(db).max(1e-12)));
            }
            Self::Collinear { a, b } => {
                Self::PointOnLine {
                    point: b.0,
                    a: a.0,
                    b: a.1,
                }
                .residuals(sys, out);
                Self::Parallel { a, b }.residuals(sys, out);
            }
            Self::Perpendicular { a, b } => {
                let da = d(sys.point(a.0), sys.point(a.1));
                let db = d(sys.point(b.0), sys.point(b.1));
                out.push(dot(da, db) / (len(da).max(1e-12) * len(db).max(1e-12)));
            }
            Self::Angle { a, b, radians } => {
                let da = d(sys.point(a.0), sys.point(a.1));
                let db = d(sys.point(b.0), sys.point(b.1));
                out.push(wrap(math::atan2(cross(da, db), dot(da, db)) - radians));
            }
            Self::EqualLength { a, b } => {
                let da = d(sys.point(a.0), sys.point(a.1));
                let db = d(sys.point(b.0), sys.point(b.1));
                out.push(len(da) - len(db));
            }
            Self::TangentLineCircle {
                a,
                b,
                center,
                radius,
            } => {
                let (a, b, c) = (sys.point(a), sys.point(b), sys.point(center));
                let ab = d(a, b);
                out.push(cross(ab, d(a, c)).abs() / len(ab).max(1e-12) - sys.scalar(radius));
            }
            Self::TangentCircles {
                c1,
                r1,
                c2,
                r2,
                internal,
            } => {
                let dist = len(d(sys.point(c1), sys.point(c2)));
                let (r1, r2) = (sys.scalar(r1), sys.scalar(r2));
                let target = if internal { (r1 - r2).abs() } else { r1 + r2 };
                out.push(dist - target);
            }
            Self::Symmetric { p, q, a, b } => {
                let (p, q, a, b) = (sys.point(p), sys.point(q), sys.point(a), sys.point(b));
                let ab = d(a, b);
                let mid = (f64::midpoint(p.0, q.0), f64::midpoint(p.1, q.1));
                let norm = len(ab).max(1e-12);
                out.push(cross(ab, d(a, mid)) / norm);
                out.push(dot(ab, d(q, p)) / norm);
            }
            Self::Midpoint { p, a, b } => {
                let (p, a, b) = (sys.point(p), sys.point(a), sys.point(b));
                out.push(p.0 - f64::midpoint(a.0, b.0));
                out.push(p.1 - f64::midpoint(a.1, b.1));
            }
            Self::Held {
                ref points,
                ref scalars,
            } => {
                for &(p, at) in points {
                    let p = sys.point(p);
                    out.push(p.0 - at.0);
                    out.push(p.1 - at.1);
                }
                out.extend(scalars.iter().map(|&(s, value)| sys.scalar(s) - value));
            }
            Self::Drag { p, target, weight } => {
                let p = sys.point(p);
                out.push(weight * (p.0 - target.0));
                out.push(weight * (p.1 - target.1));
            }
        }
    }
}
