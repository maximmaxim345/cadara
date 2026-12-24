//! Constraint vocabulary and residual evaluation.

use crate::real::{mul_add, Real};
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
    /// Soft pull of p toward a target with small weight, used for dragging.
    Drag {
        p: PointHandle,
        target: (f64, f64),
        weight: f64,
    },
}

type Vec2<T> = (T, T);

/// `d(u, v) = v - u`
fn d<T: Real>(u: Vec2<T>, v: Vec2<T>) -> Vec2<T> {
    (v.0 - u.0, v.1 - u.1)
}

fn cross<T: Real>(a: Vec2<T>, b: Vec2<T>) -> T {
    mul_add(a.0, b.1, -(a.1 * b.0))
}

fn dot<T: Real>(a: Vec2<T>, b: Vec2<T>) -> T {
    mul_add(a.0, b.0, a.1 * b.1)
}

fn len<T: Real>(a: Vec2<T>) -> T {
    a.0.hypot(a.1)
}

/// Wraps an angle into `(-pi, pi]`.
fn wrap<T: Real>(x: T) -> T {
    let w = x.wrapped(std::f64::consts::TAU);
    if w.value() > std::f64::consts::PI {
        w - std::f64::consts::TAU.into()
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
            Self::Drag { p, .. } => (vec![p], vec![]),
        }
    }

    /// The point pairs whose direction the constraint reads, which mean nothing once a pair meets.
    pub(crate) fn directions(&self) -> Vec<(PointHandle, PointHandle)> {
        match *self {
            Self::Parallel { a, b } | Self::Perpendicular { a, b } | Self::Angle { a, b, .. } => {
                vec![a, b]
            }
            Self::PointOnLine { a, b, .. }
            | Self::PointLineDistance { a, b, .. }
            | Self::TangentLineCircle { a, b, .. }
            | Self::Symmetric { a, b, .. } => vec![(a, b)],
            _ => vec![],
        }
    }

    pub(crate) fn residuals(&self, sys: &System, out: &mut Vec<f64>) {
        self.equations(&|slot| sys.vars[slot], sys, out);
    }

    /// The residuals with the variable of each slot at `var`.
    pub(crate) fn equations<T: Real>(
        &self,
        var: &impl Fn(usize) -> T,
        sys: &System,
        out: &mut Vec<T>,
    ) {
        let at = |h: PointHandle| sys.point_at(h, var);
        let size = |h: ScalarHandle| sys.scalar_at(h, var);
        match *self {
            Self::Coincident(p, q) => {
                let (p, q) = (at(p), at(q));
                out.push(p.0 - q.0);
                out.push(p.1 - q.1);
            }
            Self::Horizontal(a, b) => out.push(at(a).1 - at(b).1),
            Self::Vertical(a, b) => out.push(at(a).0 - at(b).0),
            Self::Distance(p, q, value) => {
                out.push(len(d(at(p), at(q))) - value.into());
            }
            Self::HorizontalDistance(p, q, value) => {
                out.push(at(q).0 - at(p).0 - value.into());
            }
            Self::VerticalDistance(p, q, value) => {
                out.push(at(q).1 - at(p).1 - value.into());
            }
            Self::PointAtRadius {
                center,
                point,
                radius,
            } => {
                out.push(len(d(at(center), at(point))) - size(radius));
            }
            Self::ScalarValue(s, value) => out.push(size(s) - value.into()),
            Self::EqualScalar(r1, r2) => out.push(size(r1) - size(r2)),
            Self::PointOnLine { point, a, b } => {
                let (a, b, p) = (at(a), at(b), at(point));
                let ab = d(a, b);
                out.push(cross(ab, d(a, p)) / len(ab).at_least(1e-12));
            }
            Self::PointLineDistance { point, a, b, value } => {
                let (a, b, p) = (at(a), at(b), at(point));
                let ab = d(a, b);
                out.push(cross(ab, d(a, p)) / len(ab).at_least(1e-12) - value.into());
            }
            Self::Parallel { a, b } => {
                let da = d(at(a.0), at(a.1));
                let db = d(at(b.0), at(b.1));
                out.push(cross(da, db) / (len(da).at_least(1e-12) * len(db).at_least(1e-12)));
            }
            Self::Perpendicular { a, b } => {
                let da = d(at(a.0), at(a.1));
                let db = d(at(b.0), at(b.1));
                out.push(dot(da, db) / (len(da).at_least(1e-12) * len(db).at_least(1e-12)));
            }
            Self::Angle { a, b, radians } => {
                let da = d(at(a.0), at(a.1));
                let db = d(at(b.0), at(b.1));
                out.push(wrap(cross(da, db).atan2(dot(da, db)) - radians.into()));
            }
            Self::EqualLength { a, b } => {
                let da = d(at(a.0), at(a.1));
                let db = d(at(b.0), at(b.1));
                out.push(len(da) - len(db));
            }
            Self::TangentLineCircle {
                a,
                b,
                center,
                radius,
            } => {
                let (a, b, c) = (at(a), at(b), at(center));
                let ab = d(a, b);
                out.push(cross(ab, d(a, c)).abs() / len(ab).at_least(1e-12) - size(radius));
            }
            Self::TangentCircles {
                c1,
                r1,
                c2,
                r2,
                internal,
            } => {
                let dist = len(d(at(c1), at(c2)));
                let (r1, r2) = (size(r1), size(r2));
                let target = if internal { (r1 - r2).abs() } else { r1 + r2 };
                out.push(dist - target);
            }
            Self::Symmetric { p, q, a, b } => {
                let (p, q, a, b) = (at(p), at(q), at(a), at(b));
                let ab = d(a, b);
                let mid = (p.0.midpoint(q.0), p.1.midpoint(q.1));
                let norm = len(ab).at_least(1e-12);
                out.push(cross(ab, d(a, mid)) / norm);
                out.push(dot(ab, d(q, p)) / norm);
            }
            Self::Midpoint { p, a, b } => {
                let (p, a, b) = (at(p), at(a), at(b));
                out.push(p.0 - a.0.midpoint(b.0));
                out.push(p.1 - a.1.midpoint(b.1));
            }
            Self::Drag { p, target, weight } => {
                let p = at(p);
                out.push(T::from(weight) * (p.0 - target.0.into()));
                out.push(T::from(weight) * (p.1 - target.1.into()));
            }
        }
    }
}
