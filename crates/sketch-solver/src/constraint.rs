//! Constraint vocabulary and residual evaluation.

use crate::real::{mul_add, Real};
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

pub type Vec2<T> = (T, T);

/// The numbers of an [`Ellipse`].
struct Axes<T> {
    /// Unit vector to the end of the first axis.
    along: Vec2<T>,
    radii: Vec2<T>,
}

impl<T: Real> Axes<T> {
    fn of(center: Vec2<T>, major: Vec2<T>, minor: T) -> Self {
        let axis = d(center, major);
        let radius = len(axis).at_least(1e-12);
        Self {
            along: (axis.0 / radius, axis.1 / radius),
            radii: (radius, minor.abs().at_least(1e-12)),
        }
    }

    /// `v` measured along both axes.
    fn local(&self, v: Vec2<T>) -> Vec2<T> {
        (dot(self.along, v), cross(self.along, v))
    }
}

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

/// `turn`, a product of `way` and `v`, over their lengths. A curve that stands still has no way at its contact, so it runs along nothing.
fn sine<T: Real>(way: Vec2<T>, v: Vec2<T>, turn: T) -> T {
    if len(way).value() < 0.5 {
        1.0.into()
    } else {
        turn / (len(way) * len(v).at_least(1e-12))
    }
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

/// A use of the equations of a [`Constraint`], whose kinds differ in what they read and how many rows they give.
pub trait Equations {
    /// What the equations are evaluated in.
    type Number: Real;
    type Output;

    /// Takes the points and scalars a constraint reads and its residuals as a function of their values.
    fn of<const POINTS: usize, const SCALARS: usize, const ROWS: usize>(
        self,
        points: [PointHandle; POINTS],
        scalars: [ScalarHandle; SCALARS],
        residuals: impl Fn(
            [Vec2<Self::Number>; POINTS],
            [Self::Number; SCALARS],
        ) -> [Self::Number; ROWS],
    ) -> Self::Output;

    /// Takes the points and scalars a [`Constraint::Held`] holds, any number of them, with their values.
    fn held(
        self,
        points: &[(PointHandle, Vec2<f64>)],
        scalars: &[(ScalarHandle, f64)],
    ) -> Self::Output;
}

struct Operands;

impl Equations for Operands {
    type Number = f64;
    type Output = (Vec<PointHandle>, Vec<ScalarHandle>, usize);

    fn of<const POINTS: usize, const SCALARS: usize, const ROWS: usize>(
        self,
        points: [PointHandle; POINTS],
        scalars: [ScalarHandle; SCALARS],
        _: impl Fn([Vec2<f64>; POINTS], [f64; SCALARS]) -> [f64; ROWS],
    ) -> Self::Output {
        (points.to_vec(), scalars.to_vec(), ROWS)
    }

    fn held(
        self,
        points: &[(PointHandle, Vec2<f64>)],
        scalars: &[(ScalarHandle, f64)],
    ) -> Self::Output {
        (
            points.iter().map(|(p, _)| *p).collect(),
            scalars.iter().map(|(s, _)| *s).collect(),
            2 * points.len() + scalars.len(),
        )
    }
}

/// How far `sys` has each held point and scalar from its value.
pub fn held_gaps(
    sys: &System,
    points: &[(PointHandle, Vec2<f64>)],
    scalars: &[(ScalarHandle, f64)],
) -> Vec<f64> {
    points
        .iter()
        .flat_map(|&(p, at)| {
            let p = sys.point(p);
            [p.0 - at.0, p.1 - at.1]
        })
        .chain(scalars.iter().map(|&(s, value)| sys.scalar(s) - value))
        .collect()
}

struct Residuals<'a> {
    sys: &'a System,
    out: &'a mut Vec<f64>,
}

impl Equations for Residuals<'_> {
    type Number = f64;
    type Output = ();

    fn of<const POINTS: usize, const SCALARS: usize, const ROWS: usize>(
        self,
        points: [PointHandle; POINTS],
        scalars: [ScalarHandle; SCALARS],
        residuals: impl Fn([Vec2<f64>; POINTS], [f64; SCALARS]) -> [f64; ROWS],
    ) {
        let (points, scalars) = self.sys.values(points, scalars);
        self.out.extend_from_slice(&residuals(points, scalars));
    }

    fn held(self, points: &[(PointHandle, Vec2<f64>)], scalars: &[(ScalarHandle, f64)]) {
        self.out.extend(held_gaps(self.sys, points, scalars));
    }
}

impl Constraint {
    /// The points and scalars the residuals read, and how many there are.
    pub(crate) fn operands(&self) -> (Vec<PointHandle>, Vec<ScalarHandle>, usize) {
        self.equations(Operands)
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

    /// The point pairs whose direction the constraint reads, which mean nothing once a pair meets.
    pub(crate) fn directions(&self) -> Vec<(PointHandle, PointHandle)> {
        match *self {
            Self::Parallel { a, b }
            | Self::Collinear { a, b }
            | Self::Perpendicular { a, b }
            | Self::Angle { a, b, .. } => {
                vec![a, b]
            }
            Self::PointOnLine { a, b, .. }
            | Self::PointLineDistance { a, b, .. }
            | Self::TangentLineCircle { a, b, .. }
            | Self::Symmetric { a, b, .. } => vec![(a, b)],
            Self::PointOnEllipse { ellipse, .. } => vec![(ellipse.center, ellipse.major)],
            Self::TangentLineEllipse { a, b, ellipse }
            | Self::AlongEllipse { a, b, ellipse, .. } => {
                vec![(a, b), (ellipse.center, ellipse.major)]
            }
            _ => vec![],
        }
    }

    /// Whether its equations may repeat what others hold without over defining the system.
    pub(crate) const fn may_repeat(&self) -> bool {
        matches!(self, Self::Held { .. } | Self::Collinear { .. })
    }

    pub(crate) fn residuals(&self, sys: &System, out: &mut Vec<f64>) {
        self.equations(Residuals { sys, out });
    }

    /// Hands the equations of this constraint to `used`.
    #[inline]
    #[allow(clippy::too_many_lines, reason = "one arm for each constraint")]
    pub(crate) fn equations<U: Equations>(&self, used: U) -> U::Output {
        match *self {
            Self::Coincident(p, q) => used.of([p, q], [], |[p, q], []| [p.0 - q.0, p.1 - q.1]),
            Self::Horizontal(a, b) => used.of([a, b], [], |[a, b], []| [a.1 - b.1]),
            Self::Vertical(a, b) => used.of([a, b], [], |[a, b], []| [a.0 - b.0]),
            Self::Distance(p, q, value) => {
                used.of([p, q], [], |[p, q], []| [len(d(p, q)) - value.into()])
            }
            Self::HorizontalDistance(p, q, value) => {
                used.of([p, q], [], |[p, q], []| [q.0 - p.0 - value.into()])
            }
            Self::VerticalDistance(p, q, value) => {
                used.of([p, q], [], |[p, q], []| [q.1 - p.1 - value.into()])
            }
            Self::PointAtRadius {
                center,
                point,
                radius,
            } => used.of([center, point], [radius], |[center, point], [radius]| {
                [len(d(center, point)) - radius]
            }),
            Self::ScalarValue(s, value) => used.of([], [s], |[], [s]| [s - value.into()]),
            Self::EqualScalar(r1, r2) => used.of([], [r1, r2], |[], [r1, r2]| [r1 - r2]),
            Self::PointOnLine { point, a, b } => used.of([point, a, b], [], |[p, a, b], []| {
                let ab = d(a, b);
                [cross(ab, d(a, p)) / len(ab).at_least(1e-12)]
            }),
            Self::PointLineDistance { point, a, b, value } => {
                used.of([point, a, b], [], |[p, a, b], []| {
                    let ab = d(a, b);
                    [cross(ab, d(a, p)) / len(ab).at_least(1e-12) - value.into()]
                })
            }
            Self::Collinear { a, b } => {
                used.of([a.0, a.1, b.0, b.1], [], |[a0, a1, b0, b1], []| {
                    let (da, db) = (d(a0, a1), d(b0, b1));
                    [
                        cross(da, d(a0, b0)) / len(da).at_least(1e-12),
                        cross(da, db) / (len(da).at_least(1e-12) * len(db).at_least(1e-12)),
                    ]
                })
            }
            Self::Parallel { a, b } => used.of([a.0, a.1, b.0, b.1], [], |[a0, a1, b0, b1], []| {
                let (da, db) = (d(a0, a1), d(b0, b1));
                [cross(da, db) / (len(da).at_least(1e-12) * len(db).at_least(1e-12))]
            }),
            Self::Perpendicular { a, b } => {
                used.of([a.0, a.1, b.0, b.1], [], |[a0, a1, b0, b1], []| {
                    let (da, db) = (d(a0, a1), d(b0, b1));
                    [dot(da, db) / (len(da).at_least(1e-12) * len(db).at_least(1e-12))]
                })
            }
            Self::Angle { a, b, radians } => {
                used.of([a.0, a.1, b.0, b.1], [], |[a0, a1, b0, b1], []| {
                    let (da, db) = (d(a0, a1), d(b0, b1));
                    [wrap(cross(da, db).atan2(dot(da, db)) - radians.into())]
                })
            }
            Self::EqualLength { a, b } => {
                used.of([a.0, a.1, b.0, b.1], [], |[a0, a1, b0, b1], []| {
                    [len(d(a0, a1)) - len(d(b0, b1))]
                })
            }
            Self::TangentLineCircle {
                a,
                b,
                center,
                radius,
            } => used.of([a, b, center], [radius], |[a, b, c], [radius]| {
                let ab = d(a, b);
                [cross(ab, d(a, c)).abs() / len(ab).at_least(1e-12) - radius]
            }),
            Self::TangentCircles {
                c1,
                r1,
                c2,
                r2,
                internal,
            } => used.of([c1, c2], [r1, r2], |[c1, c2], [r1, r2]| {
                let target = if internal { (r1 - r2).abs() } else { r1 + r2 };
                [len(d(c1, c2)) - target]
            }),
            Self::PointOnEllipse { point, ellipse } => {
                let points = [point, ellipse.center, ellipse.major];
                used.of(points, [ellipse.minor], |[p, center, major], [minor]| {
                    let axes = Axes::of(center, major, minor);
                    let q = axes.local(d(center, p));
                    let share = len((q.0 / axes.radii.0, q.1 / axes.radii.1));
                    // The center itself has no ray, the shorter radius is the least it is off.
                    [if share.value() < 1e-12 {
                        let (one, other) = axes.radii;
                        -(if one.value() < other.value() {
                            one
                        } else {
                            other
                        })
                    } else {
                        len(q) - len(q) / share
                    }]
                })
            }
            Self::TangentLineEllipse { a, b, ellipse } => {
                let points = [a, b, ellipse.center, ellipse.major];
                used.of(points, [ellipse.minor], |[a, b, center, major], [minor]| {
                    let axes = Axes::of(center, major, minor);
                    let ab = d(a, b);
                    let length = len(ab).at_least(1e-12);
                    let along = axes.local((ab.0 / length, ab.1 / length));
                    // How far the ellipse reaches across the line.
                    let reach = len((axes.radii.0 * along.1, axes.radii.1 * along.0));
                    [cross(ab, d(a, center)).abs() / length - reach]
                })
            }
            Self::AlongEllipse {
                a,
                b,
                point,
                ellipse,
            } => {
                let points = [a, b, point, ellipse.center, ellipse.major];
                used.of(
                    points,
                    [ellipse.minor],
                    |[a, b, p, center, major], [minor]| {
                        let axes = Axes::of(center, major, minor);
                        let q = axes.local(d(center, p));
                        let ratio = axes.radii.1 / axes.radii.0;
                        let outward = (q.0 * ratio, q.1 / ratio);
                        let line = axes.local(d(a, b));
                        [dot(line, outward)
                            / (len(line).at_least(1e-12) * len(outward).at_least(1e-12))]
                    },
                )
            }
            Self::Touch {
                contact,
                other: Touched::Contact(a, b),
            } => {
                let points = [contact.0, contact.1, a, b];
                used.of(points, [], |[at, ahead, b, beyond], []| {
                    let (way, gap, along) = (d(at, ahead), d(at, b), d(b, beyond));
                    [
                        cross(way, gap) / len(way).at_least(1e-12),
                        if len(along).value() < 0.5 {
                            1.0.into()
                        } else {
                            sine(way, along, cross(way, along))
                        },
                        dot(way, gap) / len(way).at_least(1e-12),
                    ]
                })
            }
            Self::Touch {
                contact,
                other: Touched::Line(a, b),
            } => used.of([contact.0, contact.1, a, b], [], |[at, ahead, a, b], []| {
                let (way, ab) = (d(at, ahead), d(a, b));
                [
                    cross(ab, d(a, at)) / len(ab).at_least(1e-12),
                    sine(way, ab, cross(way, ab)),
                ]
            }),
            Self::Touch {
                contact,
                other: Touched::Circle { center, radius },
            } => {
                let points = [contact.0, contact.1, center];
                used.of(points, [radius], |[at, ahead, center], [radius]| {
                    let (way, spoke) = (d(at, ahead), d(center, at));
                    [len(spoke) - radius, sine(way, spoke, dot(way, spoke))]
                })
            }
            Self::Symmetric { p, q, a, b } => used.of([p, q, a, b], [], |[p, q, a, b], []| {
                let ab = d(a, b);
                let mid = (p.0.midpoint(q.0), p.1.midpoint(q.1));
                let norm = len(ab).at_least(1e-12);
                [cross(ab, d(a, mid)) / norm, dot(ab, d(q, p)) / norm]
            }),
            Self::Midpoint { p, a, b } => used.of([p, a, b], [], |[p, a, b], []| {
                [p.0 - a.0.midpoint(b.0), p.1 - a.1.midpoint(b.1)]
            }),
            Self::Held {
                ref points,
                ref scalars,
            } => used.held(points, scalars),
            Self::Drag { p, target, weight } => used.of([p], [], |[p], []| {
                let weight = U::Number::from(weight);
                [
                    weight * (p.0 - target.0.into()),
                    weight * (p.1 - target.1.into()),
                ]
            }),
        }
    }
}
