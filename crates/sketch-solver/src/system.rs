//! Variables of a constraint system and their handles.

use crate::constraint::Constraint;
use crate::curve::{self, Against, Contact, Curve, CurveHandle, PlacedCurve, Touch};
use crate::placements::Placements;
use crate::real::Real;
use crate::transform::{corner, plain_corner, Offset, Plain};
use std::sync::Arc;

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
    /// The same without where a search on a curve starts, which changes the place it finds but not what is read.
    pub(crate) const fn unseeded(self) -> Self {
        match self {
            Self::OnCurve {
                curve,
                contact,
                ahead,
            } => Self::OnCurve {
                curve,
                contact: contact.unseeded(),
                ahead,
            },
            other => other,
        }
    }
}

/// A [`Curve`] with the variables it is worked out from.
#[derive(Debug, Clone)]
pub struct CurveDef {
    pub points: Vec<PointHandle>,
    pub scalars: Vec<ScalarHandle>,
    shape: Arc<dyn Curve>,
    placements: Placements,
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

/// The most points one computed point may read, counting one as often as it is read, and the most
/// scalars one computed scalar may read. Copies of copies multiply it, and one that would read more
/// holds still where it is.
const MAX_READS: u32 = 1_000;

/// A 2D constraint system: variables plus constraints between them.
#[derive(Debug, Clone, Default)]
pub struct System {
    /// Flat variable vector, points occupy two consecutive slots.
    pub(crate) vars: Vec<f64>,
    /// Var indices that must not move (fixed points, driven scalars).
    pub(crate) frozen: Vec<bool>,
    points: Vec<PointDef>,
    /// How many points each point reads, itself included.
    reads: Vec<u32>,
    scalars: Vec<ScalarDef>,
    /// How many scalars each scalar reads, itself included.
    scalar_reads: Vec<u32>,
    curves: Vec<CurveDef>,
    pub(crate) constraints: Vec<Constraint>,
}

/// The values of the variables a system works its points and scalars out from.
pub trait Values {
    type Number: Real;

    fn var(&self, slot: usize) -> Self::Number;

    /// The point `h`, which is a place on a curve or a corner of a free one.
    fn place(&self, h: PointHandle) -> (Self::Number, Self::Number);
}

/// The variables as they are.
impl Values for System {
    type Number = f64;

    fn var(&self, slot: usize) -> f64 {
        self.vars[slot]
    }

    fn place(&self, h: PointHandle) -> (f64, f64) {
        match self.points[h.0] {
            PointDef::OnCurve {
                curve,
                contact,
                ahead,
            } => {
                let touch = self.contact(curve, contact);
                if ahead {
                    touch.ahead
                } else {
                    touch.at
                }
            }
            PointDef::Corner {
                near,
                first,
                second,
            } => self.free_corner(near, first, second),
            _ => unreachable!("only a place on a curve is asked for"),
        }
    }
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
            placements: Placements::default(),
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
        [
            Contact::Beside { other: b, seeds },
            Contact::Beside {
                other: a,
                seeds: seeds.mirrored(),
            },
        ]
    }

    fn placed(&self, curve: CurveHandle) -> Option<Arc<dyn PlacedCurve>> {
        let def = &self.curves[curve.0];
        let mut values = Vec::with_capacity(2 * def.points.len() + def.scalars.len());
        values.extend(
            def.points
                .iter()
                .flat_map(|p| <[f64; 2]>::from(self.point(*p))),
        );
        values.extend(def.scalars.iter().map(|s| self.scalar(*s)));
        def.placements.at(values, |values| {
            let (points, scalars) = values.split_at(2 * def.points.len());
            let points: Vec<(f64, f64)> = points
                .as_chunks()
                .0
                .iter()
                .copied()
                .map(<(f64, f64)>::from)
                .collect();
            def.shape.placed(&points, scalars).map(Arc::from)
        })
    }

    /// The positions of `points` into `out`. The two points of a contact beside each other cost one look at the curve, and the contacts of two curves with each other one search.
    fn points_together(&self, points: &[PointHandle], out: &mut [(f64, f64)]) {
        let mut at = 0;
        while at < points.len() {
            let both = match points[at..] {
                [a, b, c, d, ..] => self.beside((a, b), (c, d)),
                _ => None,
            };
            let one = || match points[at..] {
                [a, b, ..] => self.touch((a, b)),
                _ => None,
            };
            if let Some([one, other]) = both {
                out[at..at + 4].copy_from_slice(&[one.at, one.ahead, other.at, other.ahead]);
                at += 4;
            } else if let Some(touch) = one() {
                out[at..at + 2].copy_from_slice(&[touch.at, touch.ahead]);
                at += 2;
            } else {
                out[at] = self.point(points[at]);
                at += 1;
            }
        }
    }

    /// The positions of `points`.
    pub(crate) fn points_at(&self, points: &[PointHandle]) -> Vec<(f64, f64)> {
        let mut out = vec![(0.0, 0.0); points.len()];
        self.points_together(points, &mut out);
        out
    }

    /// The places of two pairs that are the contacts of two curves with each other, `None` for any others.
    fn beside(
        &self,
        first: (PointHandle, PointHandle),
        second: (PointHandle, PointHandle),
    ) -> Option<[Touch; 2]> {
        let (a, Contact::Beside { other: b, seeds }) = self.contact_of(first)? else {
            return None;
        };
        let mirrored = Contact::Beside {
            other: a,
            seeds: seeds.mirrored(),
        };
        let is_mirrored = self.contact_of(second)? == (b, mirrored);
        let (a, b) = (is_mirrored.then(|| self.placed(a))??, self.placed(b)?);
        Some(curve::contacts(&*a, &*b, seeds))
    }

    /// The place on a curve whose two points these are, `None` for any other pair.
    pub(crate) fn touch(&self, pair: (PointHandle, PointHandle)) -> Option<Touch> {
        let (curve, contact) = self.contact_of(pair)?;
        Some(self.contact(curve, contact))
    }

    /// The curve and the contact whose two points these are.
    fn contact_of(&self, (a, b): (PointHandle, PointHandle)) -> Option<(CurveHandle, Contact)> {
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

    /// The place of `curve` in `contact`. A curve without a shape is wherever it is asked for, so it holds nothing.
    fn contact(&self, curve: CurveHandle, contact: Contact) -> Touch {
        let along = |at: (f64, f64)| Touch {
            param: 0.0,
            at,
            ahead: (at.0 + 1.0, at.1),
            is_end: false,
        };
        let placed = self.placed(curve);
        let Some(placed) = placed.as_deref() else {
            return along(match contact {
                Contact::Nearest(p) | Contact::AlongLine { line: (p, _), .. } => self.point(p),
                Contact::Around { center, .. } => self.point(center),
                Contact::Beside { .. } | Contact::End(_) => (0.0, 0.0),
            });
        };
        match contact {
            Contact::Nearest(p) => {
                let known = &self.curves[curve.0].placements;
                let against = Against::Point(self.point(p), known.nearest(p.0));
                let touch = curve::contact(placed, &against);
                known.found(p.0, touch.param);
                touch
            }
            Contact::AlongLine { line: (a, b), seed } => {
                curve::contact(placed, &Against::Line(self.point(a), self.point(b), seed))
            }
            Contact::Around { center, seed } => {
                curve::contact(placed, &Against::Center(self.point(center), seed))
            }
            Contact::Beside { other, seeds } => self.placed(other).as_deref().map_or_else(
                || along(placed.at(0.0)[0]),
                |other| curve::contact(placed, &Against::Curve(other, seeds)),
            ),
            Contact::End(end) => curve::contact(placed, &Against::End(end)),
        }
    }

    pub(crate) fn curve_def(&self, curve: CurveHandle) -> &CurveDef {
        &self.curves[curve.0]
    }

    /// Adds a scalar without a variable of its own: `base` plus `delta`.
    pub fn add_offset_scalar(&mut self, base: ScalarHandle, delta: f64) -> ScalarHandle {
        let reads = 1 + self.scalar_reads[base.0];
        if reads > MAX_READS {
            return self.push_scalar(self.scalar(base) + delta, true);
        }
        self.scalars.push(ScalarDef::Offset { base, delta });
        self.scalar_reads.push(reads);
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
        self.scalar_reads.push(1);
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
            _ => self.point_by(h, self),
        }
    }

    /// The point with the variables at `values`.
    pub(crate) fn point_by<V: Values>(&self, h: PointHandle, values: &V) -> (V::Number, V::Number) {
        let point = |h: PointHandle| self.point_by(h, values);
        match self.points[h.0] {
            PointDef::Var(slot) => (values.var(slot), values.var(slot + 1)),
            PointDef::OnCurve { .. } => values.place(h),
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
            } => match (self.plain(first, values), self.plain(second, values)) {
                (Some(first), Some(second)) => plain_corner(point(near), first, second),
                _ => values.place(h),
            },
        }
    }

    /// `curve` with its points at `values`, `None` for one whose corners need a search.
    fn plain<V: Values>(&self, curve: OffsetCurve, values: &V) -> Option<Plain<V::Number>> {
        let point = |h: PointHandle| self.point_by(h, values);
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

    /// Where two offset curves meet, one of them a free one.
    fn free_corner(
        &self,
        near: PointHandle,
        first: OffsetCurve,
        second: OffsetCurve,
    ) -> (f64, f64) {
        let placed = |curve: OffsetCurve| match curve {
            OffsetCurve::Free { curve, .. } => self.placed(curve),
            OffsetCurve::Line { .. } | OffsetCurve::Circle { .. } => None,
        };
        let near = self.point(near);
        let (own, other) = (placed(first), placed(second));
        let offsets = self
            .offset(first, own.as_deref())
            .zip(self.offset(second, other.as_deref()));
        offsets.map_or(near, |(first, second)| corner(near, first, second))
    }

    /// `curve` where its points are, `free` holding the shape of a free one. `None` for one that has none.
    fn offset<'a>(
        &self,
        curve: OffsetCurve,
        free: Option<&'a dyn PlacedCurve>,
    ) -> Option<Offset<'a>> {
        Some(match curve {
            OffsetCurve::Line { a, b, distance } => Offset::Line {
                from: self.point(a),
                to: self.point(b),
                distance,
            },
            OffsetCurve::Circle {
                center,
                through,
                delta,
            } => Offset::Circle {
                center: self.point(center),
                through: self.point(through),
                delta,
            },
            OffsetCurve::Free { end, .. } => Offset::Free { curve: free?, end },
        })
    }

    #[must_use]
    #[inline]
    pub fn scalar(&self, h: ScalarHandle) -> f64 {
        self.scalar_by(h, self)
    }

    /// The scalar with the variables at `values`.
    pub(crate) fn scalar_by<V: Values>(&self, h: ScalarHandle, values: &V) -> V::Number {
        match self.scalars[h.0] {
            ScalarDef::Var(slot) => values.var(slot),
            ScalarDef::Offset { base, delta } => self.scalar_by(base, values) + delta.into(),
        }
    }

    /// The values of `points` and `scalars`.
    pub(crate) fn values<const POINTS: usize, const SCALARS: usize>(
        &self,
        points: [PointHandle; POINTS],
        scalars: [ScalarHandle; SCALARS],
    ) -> ([(f64, f64); POINTS], [f64; SCALARS]) {
        let mut out = ([(0.0, 0.0); POINTS], [0.0; SCALARS]);
        if self.has_curves() {
            self.points_together(&points, &mut out.0);
        } else {
            for (value, &p) in out.0.iter_mut().zip(&points) {
                *value = self.point(p);
            }
        }
        for (value, &s) in out.1.iter_mut().zip(&scalars) {
            *value = self.scalar(s);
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

    pub(crate) fn point_defs(&self) -> &[PointDef] {
        &self.points
    }

    /// The curves, by what they read.
    pub(crate) fn curve_operands(&self) -> impl Iterator<Item = (&[PointHandle], &[ScalarHandle])> {
        self.curves
            .iter()
            .map(|c| (c.points.as_slice(), c.scalars.as_slice()))
    }

    pub(crate) const fn has_curves(&self) -> bool {
        !self.curves.is_empty()
    }

    pub(crate) fn is_on_curve(&self, p: PointHandle) -> bool {
        matches!(
            self.points[p.0],
            PointDef::OnCurve { .. }
                | PointDef::Corner {
                    first: OffsetCurve::Free { .. },
                    ..
                }
                | PointDef::Corner {
                    second: OffsetCurve::Free { .. },
                    ..
                }
        )
    }

    /// Whether one of `points` may be a place on a curve, whose work is shared by all that ask for it with the same values.
    pub(crate) fn may_share_curves(&self, points: &[PointHandle]) -> bool {
        let is_computed = |p: &PointHandle| !matches!(self.points[p.0], PointDef::Var(_));
        self.has_curves() && points.iter().any(is_computed)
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

    /// The points and scalars `def` is computed from.
    pub(crate) fn operands_of(&self, def: PointDef) -> (Vec<PointHandle>, Vec<ScalarHandle>) {
        let mut points = Vec::new();
        let mut curves = Vec::new();
        match def {
            PointDef::Var(_) => {}
            PointDef::Translated { base, along, .. } => points.extend([base, along.0, along.1]),
            PointDef::Rotated { base, center, .. }
            | PointDef::RadialOffset { base, center, .. } => points.extend([base, center]),
            PointDef::Mirrored { base, axis } => points.extend([base, axis.0, axis.1]),
            PointDef::LineOffset { base, line, .. } => points.extend([base, line.0, line.1]),
            PointDef::Corner {
                near,
                first,
                second,
            } => {
                points.push(near);
                for curve in [first, second] {
                    match curve {
                        OffsetCurve::Free { curve, .. } => curves.push(curve),
                        OffsetCurve::Line { a, b, .. } => points.extend([a, b]),
                        OffsetCurve::Circle {
                            center, through, ..
                        } => points.extend([center, through]),
                    }
                }
            }
            PointDef::OnCurve { curve, contact, .. } => {
                curves.push(curve);
                match contact {
                    Contact::Nearest(p) | Contact::Around { center: p, .. } => points.push(p),
                    Contact::AlongLine { line, .. } => points.extend(<[_; 2]>::from(line)),
                    Contact::Beside { other, .. } => curves.push(other),
                    Contact::End(_) => {}
                }
            }
        }
        let mut scalars = Vec::new();
        for curve in curves {
            let def = self.curve_def(curve);
            points.extend(&def.points);
            scalars.extend(&def.scalars);
        }
        (points, scalars)
    }

    fn push_def(&mut self, def: PointDef) -> PointHandle {
        let (points, scalars) = self.operands_of(def);
        let points = points.iter().map(|p| self.reads_of(*p));
        let scalars = scalars.iter().map(|s| self.scalar_reads_of(*s));
        let reads = 1 + points.chain(scalars).sum::<u32>();
        self.points.push(def);
        self.reads.push(reads);
        let handle = PointHandle(self.points.len() - 1);
        if reads > MAX_READS {
            let (x, y) = self.point(handle);
            self.points[handle.0] = PointDef::Var(self.vars.len());
            self.reads[handle.0] = 1;
            self.vars.push(x);
            self.vars.push(y);
            self.frozen.extend([true, true]);
        }
        handle
    }

    /// How many points evaluating `h` reads, itself included.
    pub(crate) fn reads_of(&self, h: PointHandle) -> u32 {
        self.reads[h.0]
    }

    /// How many scalars evaluating `h` reads, itself included.
    pub(crate) fn scalar_reads_of(&self, h: ScalarHandle) -> u32 {
        self.scalar_reads[h.0]
    }
}
