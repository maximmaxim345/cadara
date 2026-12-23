//! Constraint vocabulary and residual evaluation.

use crate::math;
use crate::system::{PointHandle, ScalarHandle, System};

/// An ellipse around `center` with one axis ending at `major` and `minor` as the radius of the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ellipse {
    pub center: PointHandle,
    pub major: PointHandle,
    pub minor: ScalarHandle,
}

/// What a curve touches, see [`Constraint::Touch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touched {
    /// The infinite line through two points.
    Line(PointHandle, PointHandle),
    Circle {
        center: PointHandle,
        radius: ScalarHandle,
    },
    /// Another curve, at its own contact.
    Contact(PointHandle, PointHandle),
}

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
    /// The point lies on the ellipse, measured along the ray from its center.
    PointOnEllipse {
        point: PointHandle,
        ellipse: Ellipse,
    },
    /// The infinite line ab touches the ellipse.
    TangentLineEllipse {
        a: PointHandle,
        b: PointHandle,
        ellipse: Ellipse,
    },
    /// The line ab runs along the ellipse where `point` lies on it.
    AlongEllipse {
        a: PointHandle,
        b: PointHandle,
        point: PointHandle,
        ellipse: Ellipse,
    },
    /// The curve touches `other` at `contact`, both points of [`System::add_contact`], and runs along it there.
    ///
    /// Along the curve the contact is found where the two run side by side, so touching is all there is to hold. Where it ends or bends back before that, the direction is held too.
    Touch {
        contact: (PointHandle, PointHandle),
        other: Touched,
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

type Vec2 = (f64, f64);

/// The numbers of an [`Ellipse`] in a system.
struct Axes {
    center: Vec2,
    /// Unit vector to the end of the first axis.
    along: Vec2,
    radii: Vec2,
}

impl Axes {
    fn of(sys: &System, ellipse: Ellipse) -> Self {
        let center = sys.point(ellipse.center);
        let axis = d(center, sys.point(ellipse.major));
        let radius = len(axis).max(1e-12);
        Self {
            center,
            along: (axis.0 / radius, axis.1 / radius),
            radii: (radius, sys.scalar(ellipse.minor).abs().max(1e-12)),
        }
    }

    /// `v` measured along both axes.
    fn local(&self, v: Vec2) -> Vec2 {
        (dot(self.along, v), cross(self.along, v))
    }
}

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
            Self::PointOnEllipse { point, ellipse } => (
                vec![point, ellipse.center, ellipse.major],
                vec![ellipse.minor],
            ),
            Self::TangentLineEllipse { a, b, ellipse } => (
                vec![a, b, ellipse.center, ellipse.major],
                vec![ellipse.minor],
            ),
            Self::AlongEllipse {
                a,
                b,
                point,
                ellipse,
            } => (
                vec![a, b, point, ellipse.center, ellipse.major],
                vec![ellipse.minor],
            ),
            Self::Touch { contact, other } => {
                let (points, scalars) = match other {
                    Touched::Line(a, b) | Touched::Contact(a, b) => (vec![a, b], vec![]),
                    Touched::Circle { center, radius } => (vec![center], vec![radius]),
                };
                ([vec![contact.0, contact.1], points].concat(), scalars)
            }
            Self::Symmetric { p, q, a, b } => (vec![p, q, a, b], vec![]),
            Self::Drag { p, .. } => (vec![p], vec![]),
        }
    }

    /// Which of the equations hold something at the current values. The direction of a [`Constraint::Touch`] does at the end of a curve and where no place runs along the other, elsewhere the contact is chosen by it.
    pub(crate) fn holding(&self, sys: &System, out: &mut Vec<bool>) {
        /// The sine of the angle up to which two run along each other.
        const ALONG: f64 = 1e-9;
        let first = out.len();
        let mut rows = Vec::new();
        self.residuals(sys, &mut rows);
        out.resize(first + rows.len(), true);
        if let Self::Touch { contact, other } = *self {
            let is_end = |pair| sys.touch(pair).is_some_and(|touch| touch.is_end);
            let ends = [
                is_end(contact),
                matches!(other, Touched::Contact(a, b) if is_end((a, b))),
            ];
            let is_across = rows[1].abs() > ALONG;
            out[first + 1] = is_across || ends[0] || ends[1];
            if let Some(together) = out.get_mut(first + 2) {
                *together = is_across || (ends[0] && ends[1]);
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per constraint kind")]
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
                let ((a, b), p) = (sys.pair((a, b)), sys.point(point));
                let ab = d(a, b);
                out.push(cross(ab, d(a, p)) / len(ab).max(1e-12));
            }
            Self::PointLineDistance { point, a, b, value } => {
                let (a, b, p) = (sys.point(a), sys.point(b), sys.point(point));
                let ab = d(a, b);
                out.push(cross(ab, d(a, p)) / len(ab).max(1e-12) - value);
            }
            Self::Parallel { a, b } => {
                let ((a, to_a), (b, to_b)) = (sys.pair(a), sys.pair(b));
                let (da, db) = (d(a, to_a), d(b, to_b));
                out.push(cross(da, db) / (len(da).max(1e-12) * len(db).max(1e-12)));
            }
            Self::Perpendicular { a, b } => {
                let ((a, to_a), (b, to_b)) = (sys.pair(a), sys.pair(b));
                let (da, db) = (d(a, to_a), d(b, to_b));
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
            Self::PointOnEllipse { point, ellipse } => {
                let axes = Axes::of(sys, ellipse);
                let q = axes.local(d(axes.center, sys.point(point)));
                let share = len((q.0 / axes.radii.0, q.1 / axes.radii.1));
                // The center itself has no ray, the shorter radius is the least it is off.
                out.push(if share < 1e-12 {
                    -axes.radii.0.min(axes.radii.1)
                } else {
                    len(q) - len(q) / share
                });
            }
            Self::TangentLineEllipse { a, b, ellipse } => {
                let axes = Axes::of(sys, ellipse);
                let (a, b) = (sys.point(a), sys.point(b));
                let ab = d(a, b);
                let length = len(ab).max(1e-12);
                let along = axes.local((ab.0 / length, ab.1 / length));
                // How far the ellipse reaches across the line.
                let reach = len((axes.radii.0 * along.1, axes.radii.1 * along.0));
                out.push(cross(ab, d(a, axes.center)).abs() / length - reach);
            }
            Self::AlongEllipse {
                a,
                b,
                point,
                ellipse,
            } => {
                let axes = Axes::of(sys, ellipse);
                let q = axes.local(d(axes.center, sys.point(point)));
                let ratio = axes.radii.1 / axes.radii.0;
                let outward = (q.0 * ratio, q.1 / ratio);
                let line = axes.local(d(sys.point(a), sys.point(b)));
                out.push(dot(line, outward) / (len(line).max(1e-12) * len(outward).max(1e-12)));
            }
            Self::Touch { contact, other } => {
                let (at, ahead) = sys.pair(contact);
                let way = d(at, ahead);
                let sine = |v: Vec2, turn: f64| {
                    // A curve that stands still at the contact has no direction there, so it runs along nothing.
                    if len(way) < 0.5 {
                        1.0
                    } else {
                        turn / (len(way) * len(v).max(1e-12))
                    }
                };
                match other {
                    Touched::Line(a, b) => {
                        let (a, b) = (sys.point(a), sys.point(b));
                        let ab = d(a, b);
                        out.push(cross(ab, d(a, at)) / len(ab).max(1e-12));
                        out.push(sine(ab, cross(way, ab)));
                    }
                    Touched::Circle { center, radius } => {
                        let spoke = d(sys.point(center), at);
                        out.push(len(spoke) - sys.scalar(radius));
                        out.push(sine(spoke, dot(way, spoke)));
                    }
                    Touched::Contact(a, b) => {
                        let (b, ahead) = sys.pair((a, b));
                        let (gap, along) = (d(at, b), d(b, ahead));
                        out.push(cross(way, gap) / len(way).max(1e-12));
                        out.push(if len(along) < 0.5 {
                            1.0
                        } else {
                            sine(along, cross(way, along))
                        });
                        out.push(dot(way, gap) / len(way).max(1e-12));
                    }
                }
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
            Self::Drag { p, target, weight } => {
                let p = sys.point(p);
                out.push(weight * (p.0 - target.0));
                out.push(weight * (p.1 - target.1));
            }
        }
    }
}
