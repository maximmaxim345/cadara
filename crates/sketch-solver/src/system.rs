//! Variables of a constraint system and their handles.

use crate::constraint::Constraint;
use crate::curve::{self, Against, Contact, Curve, CurveHandle, PlacedCurve, Touch};
use crate::real::Real;
use crate::transform::{corner, plain_corner, Offset, Plain};
use std::sync::Arc;

/// The value of the variable in each slot.
type Vars<'a> = &'a dyn Fn(usize) -> f64;

/// Handle to a 2D point variable pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PointHandle(pub(crate) usize);

/// Handle to a scalar variable (radius, angle).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScalarHandle(pub(crate) usize);

/// How a point gets its position: its own variable pair, or computed from other points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PointDef {
    /// First var slot of the pair.
    Var(usize),
    /// `base` moved `distance` along the direction from `along.0` to `along.1`.
    Translated {
        base: PointHandle,
        along: (PointHandle, PointHandle),
        distance: f64,
    },
    /// `base` turned counterclockwise about `center`.
    Rotated {
        base: PointHandle,
        center: PointHandle,
        radians: f64,
    },
    /// `base` reflected across the infinite line through `axis`.
    Mirrored {
        base: PointHandle,
        axis: (PointHandle, PointHandle),
    },
    /// `base` moved `distance` along the left normal of `line`.
    LineOffset {
        base: PointHandle,
        line: (PointHandle, PointHandle),
        distance: f64,
    },
    /// `base` moved `delta` away from `center`.
    RadialOffset {
        base: PointHandle,
        center: PointHandle,
        delta: f64,
    },
    /// Where two offset curves meet nearest the places `near` moves to on them.
    Corner {
        near: PointHandle,
        first: OffsetCurve,
        second: OffsetCurve,
    },
    /// The place of `curve` in `contact`, or with `ahead` a unit further along the curve's direction there.
    OnCurve {
        curve: CurveHandle,
        contact: Contact,
        ahead: bool,
    },
}

impl PointDef {
    /// The point without where the search for its contact starts, which follows the values.
    pub(crate) const fn unseeded(&self) -> Self {
        match *self {
            Self::OnCurve {
                curve,
                contact,
                ahead,
            } => Self::OnCurve {
                curve,
                contact: contact.unseeded(),
                ahead,
            },
            def => def,
        }
    }
}

/// A [`Curve`] with the variables it is worked out from.
#[derive(Debug, Clone)]
pub struct CurveDef {
    pub points: Vec<PointHandle>,
    pub scalars: Vec<ScalarHandle>,
    shape: Arc<dyn Curve>,
}

/// A curve of the system moved to the side, which a corner point intersects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OffsetCurve {
    /// The line through `a` and `b` moved `distance` to its left.
    Line {
        a: PointHandle,
        b: PointHandle,
        distance: f64,
    },
    /// The circle about `center` through `through`, its radius changed by `delta`.
    Circle {
        center: PointHandle,
        through: PointHandle,
        delta: f64,
    },
    /// The start of `curve`, or with `end` its end. Its shape is moved already.
    Free { curve: CurveHandle, end: bool },
}

/// How a scalar gets its value: its own variable, or another scalar plus a constant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScalarDef {
    Var(usize),
    Offset { base: ScalarHandle, delta: f64 },
}

/// A 2D constraint system: variables plus constraints between them.
#[derive(Debug, Clone, Default)]
pub struct System {
    /// Flat variable vector, points occupy two consecutive slots.
    pub(crate) vars: Vec<f64>,
    /// Var indices that must not move (fixed points, driven scalars).
    pub(crate) frozen: Vec<bool>,
    points: Vec<PointDef>,
    scalars: Vec<ScalarDef>,
    curves: Vec<CurveDef>,
    pub(crate) constraints: Vec<Constraint>,
}

impl System {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a free 2D point variable.
    pub fn add_point(&mut self, x: f64, y: f64) -> PointHandle {
        self.push_point(x, y, false)
    }

    /// Adds an anchored 2D point excluded from solving.
    pub fn add_fixed_point(&mut self, x: f64, y: f64) -> PointHandle {
        self.push_point(x, y, true)
    }

    /// Adds a point without variables of its own: `base` moved `distance` along the line `along`.
    pub fn add_translated_point(
        &mut self,
        base: PointHandle,
        along: (PointHandle, PointHandle),
        distance: f64,
    ) -> PointHandle {
        self.push_def(PointDef::Translated {
            base,
            along,
            distance,
        })
    }

    /// Adds a point without variables of its own: `base` turned counterclockwise about `center`.
    pub fn add_rotated_point(
        &mut self,
        base: PointHandle,
        center: PointHandle,
        radians: f64,
    ) -> PointHandle {
        self.push_def(PointDef::Rotated {
            base,
            center,
            radians,
        })
    }

    /// Adds a point without variables of its own: `base` reflected across the line `axis`.
    pub fn add_mirrored_point(
        &mut self,
        base: PointHandle,
        axis: (PointHandle, PointHandle),
    ) -> PointHandle {
        self.push_def(PointDef::Mirrored { base, axis })
    }

    /// Adds a point without variables of its own: `base` moved `distance` along the left normal of `line`.
    pub fn add_line_offset_point(
        &mut self,
        base: PointHandle,
        line: (PointHandle, PointHandle),
        distance: f64,
    ) -> PointHandle {
        self.push_def(PointDef::LineOffset {
            base,
            line,
            distance,
        })
    }

    /// Adds a point without variables of its own: `base` moved `delta` away from `center`.
    pub fn add_radial_offset_point(
        &mut self,
        base: PointHandle,
        center: PointHandle,
        delta: f64,
    ) -> PointHandle {
        self.push_def(PointDef::RadialOffset {
            base,
            center,
            delta,
        })
    }

    /// Adds a point without variables of its own: where `first` and `second` meet nearest the places `near` moves to on them.
    pub fn add_corner_point(
        &mut self,
        near: PointHandle,
        first: OffsetCurve,
        second: OffsetCurve,
    ) -> PointHandle {
        self.push_def(PointDef::Corner {
            near,
            first,
            second,
        })
    }

    /// Adds the curve `shape` works out from these points and scalars.
    pub fn add_curve(
        &mut self,
        points: Vec<PointHandle>,
        scalars: Vec<ScalarHandle>,
        shape: Arc<dyn Curve>,
    ) -> CurveHandle {
        self.curves.push(CurveDef {
            points,
            scalars,
            shape,
        });
        CurveHandle(self.curves.len() - 1)
    }

    /// Adds two points without variables of their own: the place of `curve` in `contact`, and one a unit further along the curve's direction there.
    pub fn add_contact(
        &mut self,
        curve: CurveHandle,
        contact: Contact,
    ) -> (PointHandle, PointHandle) {
        let mut add = |ahead| {
            self.push_def(PointDef::OnCurve {
                curve,
                contact,
                ahead,
            })
        };
        (add(false), add(true))
    }

    /// The contact of `curve` with the line through `a` and `b` where they touch now, or come nearest to it.
    #[must_use]
    pub fn touching_line(&self, curve: CurveHandle, a: PointHandle, b: PointHandle) -> Contact {
        let seed = self.placed(curve).map_or(0.0, |placed| {
            curve::line_seed(&*placed, self.point(a), self.point(b))
        });
        Contact::AlongLine { line: (a, b), seed }
    }

    /// The contact of `curve` with the circle around `center` where they touch now, or come nearest to it.
    #[must_use]
    pub fn touching_circle(
        &self,
        curve: CurveHandle,
        center: PointHandle,
        radius: ScalarHandle,
    ) -> Contact {
        let seed = self.placed(curve).map_or(0.0, |placed| {
            curve::center_seed(&*placed, self.point(center), self.scalar(radius))
        });
        Contact::Around { center, seed }
    }

    /// The contacts of two curves with each other where they touch now, or come nearest to it.
    #[must_use]
    pub fn touching(&self, a: CurveHandle, b: CurveHandle) -> [Contact; 2] {
        let none = curve::Seeds {
            at: (0.0, 0.0),
            turn: 1.0,
        };
        let seeds = self
            .placed(a)
            .zip(self.placed(b))
            .map_or(none, |(a, b)| curve::beside_seeds(&*a, &*b));
        let back = curve::Seeds {
            at: (seeds.at.1, seeds.at.0),
            ..seeds
        };
        [
            Contact::Beside { other: b, seeds },
            Contact::Beside {
                other: a,
                seeds: back,
            },
        ]
    }

    fn placed(&self, curve: CurveHandle) -> Option<Box<dyn PlacedCurve>> {
        self.placed_at(curve, &|slot| self.vars[slot])
    }

    /// The curve with the variable of each slot at `var`.
    fn placed_at(&self, curve: CurveHandle, var: Vars<'_>) -> Option<Box<dyn PlacedCurve>> {
        let def = &self.curves[curve.0];
        let points: Vec<(f64, f64)> = def.points.iter().map(|p| self.point_at(*p, var)).collect();
        let scalars: Vec<f64> = def
            .scalars
            .iter()
            .map(|s| self.scalar_at(*s, var))
            .collect();
        def.shape.placed(&points, &scalars)
    }

    /// The curve and the contact whose two points these are, `None` for any other pair.
    fn contact_of(&self, a: PointHandle, b: PointHandle) -> Option<(CurveHandle, Contact)> {
        match (self.points[a.0], self.points[b.0]) {
            (
                PointDef::OnCurve {
                    curve,
                    contact,
                    ahead: false,
                },
                PointDef::OnCurve {
                    curve: same,
                    contact: again,
                    ahead: true,
                },
            ) if curve == same && contact == again => Some((curve, contact)),
            _ => None,
        }
    }

    /// The place on a curve whose two points these are, `None` for any other pair.
    pub(crate) fn touch(&self, (a, b): (PointHandle, PointHandle)) -> Option<Touch> {
        let (curve, contact) = self.contact_of(a, b)?;
        Some(self.contact(curve, contact, &|slot| self.vars[slot]))
    }

    /// The two points of a contact with the variable of each slot at `var`.
    fn contact_at<T: Real>(
        &self,
        curve: CurveHandle,
        contact: Contact,
        var: &(impl Fn(usize) -> T + ?Sized),
    ) -> [(T, T); 2] {
        let [x, y, ahead_x, ahead_y] = T::lifted(|read| {
            let touch = self.contact(curve, contact, &|slot| read(var(slot)));
            [touch.at.0, touch.at.1, touch.ahead.0, touch.ahead.1]
        });
        [(x, y), (ahead_x, ahead_y)]
    }

    /// The place of `curve` in `contact` with the variable of each slot at `var`. A curve without a shape is wherever it is asked for, so it holds nothing.
    fn contact(&self, curve: CurveHandle, contact: Contact, var: Vars<'_>) -> Touch {
        let point = |h: PointHandle| self.point_at(h, var);
        let along = |at: (f64, f64)| Touch {
            at,
            ahead: (at.0 + 1.0, at.1),
            is_end: false,
        };
        let placed = self.placed_at(curve, var);
        let Some(placed) = placed.as_deref() else {
            return along(match contact {
                Contact::Nearest(p) | Contact::AlongLine { line: (p, _), .. } => point(p),
                Contact::Around { center, .. } => point(center),
                Contact::Beside { .. } | Contact::End(_) => (0.0, 0.0),
            });
        };
        match contact {
            Contact::Nearest(p) => curve::contact(placed, &Against::Point(point(p))),
            Contact::AlongLine { line: (a, b), seed } => {
                curve::contact(placed, &Against::Line(point(a), point(b), seed))
            }
            Contact::Around { center, seed } => {
                curve::contact(placed, &Against::Center(point(center), seed))
            }
            Contact::Beside { other, seeds } => self.placed_at(other, var).as_deref().map_or_else(
                || along(placed.at(0.0)[0]),
                |other| curve::contact(placed, &Against::Curve(other, seeds)),
            ),
            Contact::End(end) => curve::contact(placed, &Against::End(end)),
        }
    }

    /// Adds a scalar without a variable of its own: `base` plus `delta`.
    pub fn add_offset_scalar(&mut self, base: ScalarHandle, delta: f64) -> ScalarHandle {
        self.scalars.push(ScalarDef::Offset { base, delta });
        ScalarHandle(self.scalars.len() - 1)
    }

    /// Adds a free scalar variable.
    pub fn add_scalar(&mut self, value: f64) -> ScalarHandle {
        self.push_scalar(value, false)
    }

    /// Adds an anchored scalar excluded from solving.
    pub fn add_fixed_scalar(&mut self, value: f64) -> ScalarHandle {
        self.push_scalar(value, true)
    }

    fn push_scalar(&mut self, value: f64, fixed: bool) -> ScalarHandle {
        self.scalars.push(ScalarDef::Var(self.vars.len()));
        self.vars.push(value);
        self.frozen.push(fixed);
        ScalarHandle(self.scalars.len() - 1)
    }

    pub fn constrain(&mut self, c: Constraint) {
        self.constraints.push(c);
    }

    #[must_use]
    #[inline]
    pub fn point(&self, h: PointHandle) -> (f64, f64) {
        match self.points[h.0] {
            PointDef::Var(slot) => (self.vars[slot], self.vars[slot + 1]),
            _ => self.point_at(h, &|slot| self.vars[slot]),
        }
    }

    /// The point with the variable of each slot at `var`.
    pub(crate) fn point_at<T: Real>(
        &self,
        h: PointHandle,
        var: &(impl Fn(usize) -> T + ?Sized),
    ) -> (T, T) {
        let point = |h: PointHandle| self.point_at(h, var);
        match self.points[h.0] {
            PointDef::Var(slot) => (var(slot), var(slot + 1)),
            PointDef::Translated {
                base,
                along,
                distance,
            } => crate::transform::translated(
                point(base),
                (point(along.0), point(along.1)),
                distance,
            ),
            PointDef::Rotated {
                base,
                center,
                radians,
            } => crate::transform::rotated(point(base), point(center), radians),
            PointDef::Mirrored { base, axis } => {
                crate::transform::mirrored(point(base), (point(axis.0), point(axis.1)))
            }
            PointDef::LineOffset {
                base,
                line,
                distance,
            } => {
                crate::transform::line_offset(point(base), (point(line.0), point(line.1)), distance)
            }
            PointDef::RadialOffset {
                base,
                center,
                delta,
            } => crate::transform::radial_offset(point(base), point(center), delta),
            PointDef::Corner {
                near,
                first,
                second,
            } => match (self.plain(first, var), self.plain(second, var)) {
                (Some(first), Some(second)) => plain_corner(point(near), first, second),
                _ => {
                    T::lifted(|read| self.free_corner(near, first, second, &|slot| read(var(slot))))
                        .into()
                }
            },
            PointDef::OnCurve {
                curve,
                contact,
                ahead,
            } => {
                let [at, on] = self.contact_at(curve, contact, var);
                if ahead {
                    on
                } else {
                    at
                }
            }
        }
    }

    /// `curve` with the variable of each slot at `var`, `None` for one whose corners need a search.
    fn plain<T: Real>(
        &self,
        curve: OffsetCurve,
        var: &(impl Fn(usize) -> T + ?Sized),
    ) -> Option<Plain<T>> {
        let point = |h: PointHandle| self.point_at(h, var);
        match curve {
            OffsetCurve::Line { a, b, distance } => Some(Plain::Line {
                from: point(a),
                to: point(b),
                distance,
            }),
            OffsetCurve::Circle {
                center,
                through,
                delta,
            } => Some(Plain::Circle {
                center: point(center),
                through: point(through),
                delta,
            }),
            OffsetCurve::Free { .. } => None,
        }
    }

    /// Where two offset curves meet, one of them a free one, with the variable of each slot at `var`.
    fn free_corner(
        &self,
        near: PointHandle,
        first: OffsetCurve,
        second: OffsetCurve,
        var: Vars<'_>,
    ) -> [f64; 2] {
        let placed = |curve: OffsetCurve| match curve {
            OffsetCurve::Free { curve, .. } => self.placed_at(curve, var),
            OffsetCurve::Line { .. } | OffsetCurve::Circle { .. } => None,
        };
        let near = self.point_at(near, var);
        let (own, other) = (placed(first), placed(second));
        let offsets =
            self.offset(first, own.as_deref(), var)
                .zip(self.offset(second, other.as_deref(), var));
        offsets
            .map_or(near, |(first, second)| corner(near, first, second))
            .into()
    }

    /// `curve` with the variable of each slot at `var`, `free` holding the shape of a free one. `None` for one that has none.
    fn offset<'a>(
        &self,
        curve: OffsetCurve,
        free: Option<&'a dyn PlacedCurve>,
        var: Vars<'_>,
    ) -> Option<Offset<'a>> {
        let point = |h: PointHandle| self.point_at(h, var);
        Some(match curve {
            OffsetCurve::Line { a, b, distance } => Offset::Line {
                from: point(a),
                to: point(b),
                distance,
            },
            OffsetCurve::Circle {
                center,
                through,
                delta,
            } => Offset::Circle {
                center: point(center),
                through: point(through),
                delta,
            },
            OffsetCurve::Free { end, .. } => Offset::Free { curve: free?, end },
        })
    }

    #[must_use]
    #[inline]
    pub fn scalar(&self, h: ScalarHandle) -> f64 {
        self.scalar_at(h, &|slot| self.vars[slot])
    }

    /// The scalar with the variable of each slot at `var`.
    pub(crate) fn scalar_at<T: Real>(
        &self,
        h: ScalarHandle,
        var: &(impl Fn(usize) -> T + ?Sized),
    ) -> T {
        match self.scalars[h.0] {
            ScalarDef::Var(slot) => var(slot),
            ScalarDef::Offset { base, delta } => self.scalar_at(base, var) + delta.into(),
        }
    }

    /// The values of `points` and `scalars`.
    pub(crate) fn values<const POINTS: usize, const SCALARS: usize>(
        &self,
        points: [PointHandle; POINTS],
        scalars: [ScalarHandle; SCALARS],
    ) -> ([(f64, f64); POINTS], [f64; SCALARS]) {
        let var = |slot: usize| self.vars[slot];
        (
            self.points_at(points, &var),
            scalars.map(|s| self.scalar_at(s, &var)),
        )
    }

    /// The points with the variable of each slot at `var`. Two after each other that are the two of one contact cost one look at the curve.
    #[inline]
    pub(crate) fn points_at<T: Real, const POINTS: usize>(
        &self,
        points: [PointHandle; POINTS],
        var: &impl Fn(usize) -> T,
    ) -> [(T, T); POINTS] {
        let mut out = [(T::from(0.0), T::from(0.0)); POINTS];
        let mut at = 0;
        while at < POINTS {
            let next = points.get(at + 1);
            if let Some((curve, contact)) = next.and_then(|next| self.contact_of(points[at], *next))
            {
                let [place, ahead] = self.contact_at(curve, contact, var);
                out[at] = place;
                out[at + 1] = ahead;
                at += 2;
            } else {
                out[at] = self.point_at(points[at], var);
                at += 1;
            }
        }
        out
    }

    /// The variables holding `points`, by their first of two, and `scalars`, `None` when one is computed.
    pub(crate) fn places<const POINTS: usize, const SCALARS: usize>(
        &self,
        points: [PointHandle; POINTS],
        scalars: [ScalarHandle; SCALARS],
    ) -> Option<([usize; POINTS], [usize; SCALARS])> {
        let mut out = ([0; POINTS], [0; SCALARS]);
        for (place, p) in out.0.iter_mut().zip(points) {
            let PointDef::Var(slot) = self.points[p.0] else {
                return None;
            };
            *place = slot;
        }
        for (place, s) in out.1.iter_mut().zip(scalars) {
            let ScalarDef::Var(slot) = self.scalars[s.0] else {
                return None;
            };
            *place = slot;
        }
        Some(out)
    }

    pub(crate) fn curve_defs(&self) -> &[CurveDef] {
        &self.curves
    }

    pub(crate) fn point_defs(&self) -> &[PointDef] {
        &self.points
    }

    pub(crate) fn scalar_defs(&self) -> &[ScalarDef] {
        &self.scalars
    }

    fn push_point(&mut self, x: f64, y: f64, fixed: bool) -> PointHandle {
        let slot = self.vars.len();
        self.vars.extend([x, y]);
        self.frozen.extend([fixed, fixed]);
        self.push_def(PointDef::Var(slot))
    }

    fn push_def(&mut self, def: PointDef) -> PointHandle {
        self.points.push(def);
        PointHandle(self.points.len() - 1)
    }
}
