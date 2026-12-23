//! Variables of a constraint system and their handles.

use crate::constraint::Constraint;
use crate::curve::{self, Against, Contact, Curve, CurveHandle, PlacedCurve, Touch};
use crate::placements::Placements;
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

    /// Both points of a pair, which costs one look at the curve where they are the two of one contact.
    pub(crate) fn pair(&self, (a, b): (PointHandle, PointHandle)) -> ((f64, f64), (f64, f64)) {
        let touch = self.touch((a, b));
        touch.map_or_else(|| (self.point(a), self.point(b)), |t| (t.at, t.ahead))
    }

    /// [`Self::pair`] of two pairs, which costs one search where they are the contacts of two curves with each other.
    pub(crate) fn pairs(
        &self,
        first: (PointHandle, PointHandle),
        second: (PointHandle, PointHandle),
    ) -> [((f64, f64), (f64, f64)); 2] {
        let together = || {
            let (a, Contact::Beside { other: b, seeds }) = self.contact_of(first)? else {
                return None;
            };
            let mirrored = Contact::Beside {
                other: a,
                seeds: seeds.mirrored(),
            };
            let is_mirrored = self.contact_of(second)? == (b, mirrored);
            let (a, b) = (is_mirrored.then(|| self.placed(a))??, self.placed(b)?);
            Some(curve::contacts(&*a, &*b, seeds).map(|t| (t.at, t.ahead)))
        };
        together().unwrap_or_else(|| [self.pair(first), self.pair(second)])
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
                Contact::Beside { .. } => (0.0, 0.0),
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
        }
    }

    pub(crate) fn curve_def(&self, curve: CurveHandle) -> &CurveDef {
        &self.curves[curve.0]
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
    pub fn point(&self, h: PointHandle) -> (f64, f64) {
        match self.points[h.0] {
            PointDef::Var(slot) => (self.vars[slot], self.vars[slot + 1]),
            PointDef::Translated {
                base,
                along,
                distance,
            } => crate::transform::translated(
                self.point(base),
                (self.point(along.0), self.point(along.1)),
                distance,
            ),
            PointDef::Rotated {
                base,
                center,
                radians,
            } => crate::transform::rotated(self.point(base), self.point(center), radians),
            PointDef::Mirrored { base, axis } => crate::transform::mirrored(
                self.point(base),
                (self.point(axis.0), self.point(axis.1)),
            ),
            PointDef::LineOffset {
                base,
                line,
                distance,
            } => crate::transform::line_offset(
                self.point(base),
                (self.point(line.0), self.point(line.1)),
                distance,
            ),
            PointDef::RadialOffset {
                base,
                center,
                delta,
            } => crate::transform::radial_offset(self.point(base), self.point(center), delta),
            PointDef::Corner {
                near,
                first,
                second,
            } => {
                crate::transform::corner(self.point(near), self.offset(first), self.offset(second))
            }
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
        }
    }

    fn offset(&self, curve: OffsetCurve) -> crate::transform::Offset {
        match curve {
            OffsetCurve::Line { a, b, distance } => crate::transform::Offset::Line {
                from: self.point(a),
                to: self.point(b),
                distance,
            },
            OffsetCurve::Circle {
                center,
                through,
                delta,
            } => crate::transform::Offset::Circle {
                center: self.point(center),
                through: self.point(through),
                delta,
            },
        }
    }

    #[must_use]
    pub fn scalar(&self, h: ScalarHandle) -> f64 {
        match self.scalars[h.0] {
            ScalarDef::Var(slot) => self.vars[slot],
            ScalarDef::Offset { base, delta } => self.scalar(base) + delta,
        }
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
