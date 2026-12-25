//! Variables of a constraint system and their handles.

use crate::constraint::Constraint;
use crate::real::Real;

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

impl PointDef {
    /// The points this one is computed from.
    pub(crate) fn operands(&self) -> impl Iterator<Item = PointHandle> {
        let curve = |curve| match curve {
            OffsetCurve::Line { a, b, .. } => [a, b],
            OffsetCurve::Circle {
                center, through, ..
            } => [center, through],
        };
        let points = match *self {
            Self::Var(_) => [None; 5],
            Self::Translated { base, along, .. } => {
                [Some(base), Some(along.0), Some(along.1), None, None]
            }
            Self::Rotated { base, center, .. } | Self::RadialOffset { base, center, .. } => {
                [Some(base), Some(center), None, None, None]
            }
            Self::Mirrored { base, axis } => [Some(base), Some(axis.0), Some(axis.1), None, None],
            Self::LineOffset { base, line, .. } => {
                [Some(base), Some(line.0), Some(line.1), None, None]
            }
            Self::Corner {
                near,
                first,
                second,
            } => {
                let ([a, b], [c, d]) = (curve(first), curve(second));
                [near, a, b, c, d].map(Some)
            }
        };
        points.into_iter().flatten()
    }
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
            _ => self.point_at(h, &|slot| self.vars[slot]),
        }
    }

    /// The point with the variable of each slot at `var`.
    pub(crate) fn point_at<T: Real>(&self, h: PointHandle, var: &impl Fn(usize) -> T) -> (T, T) {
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
            } => crate::transform::corner(
                point(near),
                self.offset(first, var),
                self.offset(second, var),
            ),
        }
    }

    fn offset<T: Real>(
        &self,
        curve: OffsetCurve,
        var: &impl Fn(usize) -> T,
    ) -> crate::transform::Offset<T> {
        let point = |h: PointHandle| self.point_at(h, var);
        match curve {
            OffsetCurve::Line { a, b, distance } => crate::transform::Offset::Line {
                from: point(a),
                to: point(b),
                distance,
            },
            OffsetCurve::Circle {
                center,
                through,
                delta,
            } => crate::transform::Offset::Circle {
                center: point(center),
                through: point(through),
                delta,
            },
        }
    }

    #[must_use]
    #[inline]
    pub fn scalar(&self, h: ScalarHandle) -> f64 {
        self.scalar_at(h, &|slot| self.vars[slot])
    }

    /// The scalar with the variable of each slot at `var`.
    pub(crate) fn scalar_at<T: Real>(&self, h: ScalarHandle, var: &impl Fn(usize) -> T) -> T {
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
        let mut out = ([(0.0, 0.0); POINTS], [0.0; SCALARS]);
        for (value, &p) in out.0.iter_mut().zip(&points) {
            *value = self.point(p);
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
        let reads = 1 + def.operands().map(|p| self.reads[p.0]).sum::<u32>();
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
