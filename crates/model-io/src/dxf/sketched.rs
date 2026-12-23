//! The curves of a drawing as the points, lines, arcs and circles of a sketch.

use crate::path2::{apart, curve_bounds, Curve2, LEVEL};
use modeling_module::operation::sketch::{Point2D, SketchChange, SketchEntity, SketchPoint};
use std::collections::{HashMap, HashSet};
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

/// Ends at most this far apart in millimeters share a point.
pub const SHARED: f64 = 0.01;

/// The most curves a sketch takes from a drawing. The sketch gets slow to edit above it: what is
/// free to move and the regions take seconds.
pub const MOST_SKETCHED: usize = 1_000;

/// The largest radius an arc or circle keeps, in millimeters. From 300 m on the solver no longer
/// holds the ends of every arc on it, and the sketch would open over defined.
const LARGEST_RADIUS: f64 = 2e5;

/// The farthest a drawing may reach from the origin, in millimeters. From 500 m on the solver
/// fails for some very short curves with a dimension, and from 700 m on for arcs of any size.
const FARTHEST_OUT: f64 = 2.5e5;

/// The curves of a drawing with one point where ends meet.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sketched {
    pub points: Vec<[f64; 2]>,
    pub curves: Vec<SketchedCurve>,
    /// The least and the greatest corner of a box around the curves, `None` without any.
    pub bounds: Option<[[f64; 2]; 2]>,
    /// Curves left out for a radius no sketch can solve.
    pub huge: usize,
}

/// A curve over places in [`Sketched::points`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SketchedCurve {
    Line([usize; 2]),
    /// Counterclockwise from the first end to the second.
    Arc {
        center: usize,
        ends: [usize; 2],
    },
    Circle {
        center: usize,
        radius: f64,
    },
}

impl SketchedCurve {
    /// Where it ends, `None` for a circle.
    #[must_use]
    pub const fn ends(&self) -> Option<[usize; 2]> {
        match self {
            Self::Line(ends) | Self::Arc { ends, .. } => Some(*ends),
            Self::Circle { .. } => None,
        }
    }
}

impl Sketched {
    /// `curves` with their coordinates times `scale`, moved by `by` afterwards, in millimeters.
    ///
    /// Ends within [`SHARED`] share a point. Curves shorter than that and copies of others are
    /// dropped. An arc of a huge radius that leaves its chord by less becomes a line.
    #[must_use]
    pub fn of<'a>(curves: impl IntoIterator<Item = &'a Curve2>, scale: f64, by: [f64; 2]) -> Self {
        let placed = |p: [f64; 2]| [p[0].mul_add(scale, by[0]), p[1].mul_add(scale, by[1])];
        let mut points = Points::default();
        let mut sketched = Vec::new();
        let mut seen = HashSet::new();
        let mut taken = Vec::new();
        let mut huge = 0;
        for curve in curves {
            let ends = [curve.start(), curve.end()].map(placed);
            let line = |points: &mut Points| {
                let ends = ends.map(|end| points.at(end));
                (ends[0] != ends[1]).then_some(SketchedCurve::Line(ends))
            };
            let found = match curve {
                Curve2::Line(_) => line(&mut points),
                Curve2::Arc { radius, sweep, .. } if radius * scale > LARGEST_RADIUS => {
                    let off_chord = 2.0 * radius * scale * (sweep / 4.0).sin().powi(2);
                    if sweep.abs() < PI && off_chord < SHARED {
                        line(&mut points)
                    } else {
                        huge += 1;
                        None
                    }
                }
                Curve2::Arc {
                    center,
                    radius,
                    sweep,
                    ..
                } => {
                    let (center, radius) = (placed(*center), radius * scale);
                    if curve.closed() || radius * (TAU - sweep.abs()) < SHARED {
                        (radius >= SHARED).then(|| SketchedCurve::Circle {
                            center: points.center(center),
                            radius,
                        })
                    } else {
                        let [mut from, mut to] = ends;
                        if *sweep < 0.0 {
                            (from, to) = (to, from);
                        }
                        points.arc(center, radius, [from, to], sweep.abs())
                    }
                }
                // A drawing is read as single lines and arcs.
                Curve2::Polyline(_) => None,
            };
            if let Some(found) = found.filter(|found| seen.insert(key(found))) {
                sketched.push(found);
                taken.push(curve);
            }
        }
        let mut found = Self {
            points: points.all,
            curves: sketched,
            bounds: curve_bounds(taken).map(|corners| corners.map(placed)),
            huge,
        };
        found.drop_unused();
        found
    }

    /// Points no curve is left at, of a dropped one.
    fn drop_unused(&mut self) {
        let mut at = vec![None; self.points.len()];
        let mut points = Vec::new();
        let mut keep = |old: &mut usize| {
            *old = *at[*old].get_or_insert_with(|| {
                points.push(self.points[*old]);
                points.len() - 1
            });
        };
        for curve in &mut self.curves {
            match curve {
                SketchedCurve::Line(ends) => ends.iter_mut().for_each(&mut keep),
                SketchedCurve::Arc { center, ends } => {
                    keep(center);
                    ends.iter_mut().for_each(&mut keep);
                }
                SketchedCurve::Circle { center, .. } => keep(center),
            }
        }
        self.points = points;
    }

    /// How many ends of its curves meet no other end.
    #[must_use]
    pub fn loose_ends(&self) -> usize {
        let mut uses = vec![0_usize; self.points.len()];
        for end in self.curves.iter().filter_map(SketchedCurve::ends).flatten() {
            uses[end] += 1;
        }
        uses.into_iter().filter(|uses| *uses == 1).count()
    }

    /// Whether a sketch can solve it where it lies.
    #[must_use]
    pub fn in_reach(&self) -> bool {
        let corners = self.bounds.iter().flatten().flatten();
        corners.copied().all(|value| value.abs() <= FARTHEST_OUT)
    }

    /// The middle of the box around it.
    #[must_use]
    pub fn middle(&self) -> [f64; 2] {
        self.bounds.map_or([0.0; 2], |[low, high]| {
            [0, 1].map(|axis| f64::midpoint(low[axis], high[axis]))
        })
    }

    /// What adds it to a sketch at its real size, with an `id` for every point and curve.
    pub fn changes(&self, mut id: impl FnMut() -> Uuid) -> Vec<SketchChange> {
        let ids: Vec<Uuid> = self.points.iter().map(|_| id()).collect();
        let points = ids.iter().zip(&self.points).map(|(id, [x, y])| {
            let point = SketchPoint {
                pos: Point2D { x: *x, y: *y },
                fixed: false,
            };
            SketchChange::AddPoint { id: *id, point }
        });
        let mut changes: Vec<SketchChange> = points.collect();
        changes.extend(self.curves.iter().map(|curve| SketchChange::AddEntity {
            id: id(),
            entity: match *curve {
                SketchedCurve::Line([start, end]) => SketchEntity::Line {
                    start: ids[start],
                    end: ids[end],
                },
                SketchedCurve::Arc {
                    center,
                    ends: [start, end],
                } => SketchEntity::Arc {
                    center: ids[center],
                    start: ids[start],
                    end: ids[end],
                },
                SketchedCurve::Circle { center, radius } => SketchEntity::Circle {
                    center: ids[center],
                    radius,
                },
            },
        }));
        changes.push(SketchChange::KeepSize);
        changes
    }
}

/// The point nearest to `center` as far from `a` as from `b`, as sharing a point moves an end.
fn between(center: [f64; 2], a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    let chord = apart(a, b);
    let along = [0, 1].map(|axis| (b[axis] - a[axis]) / chord);
    let middle = [0, 1].map(|axis| f64::midpoint(a[axis], b[axis]));
    let off = (middle[0] - center[0]).mul_add(along[0], (middle[1] - center[1]) * along[1]);
    [0, 1].map(|axis| off.mul_add(along[axis], center[axis]))
}

/// The same for curves that draw the same.
fn key(curve: &SketchedCurve) -> (u8, [usize; 3], i64) {
    match *curve {
        SketchedCurve::Line([a, b]) => (0, [a.min(b), a.max(b), 0], 0),
        SketchedCurve::Arc { center, ends } => (1, [ends[0], ends[1], center], 0),
        SketchedCurve::Circle { center, radius } => (2, [center, 0, 0], (radius / LEVEL) as i64),
    }
}

/// Points found again by where they lie.
#[derive(Default)]
struct Points {
    all: Vec<[f64; 2]>,
    /// The point of every place an end came to, by the bits of the place.
    places: HashMap<[u64; 2], usize>,
    ends: HashMap<[i64; 2], Vec<usize>>,
    /// The ends of arcs that share none.
    own: HashMap<[u64; 2], usize>,
    centers: HashMap<[i64; 2], usize>,
}

/// Adding 0 makes one of the two zeros.
fn bits(p: [f64; 2]) -> [u64; 2] {
    p.map(|v| (v + 0.0).to_bits())
}

impl Points {
    /// The point an end at `p` came to before, else the nearest end within [`SHARED`], else a new
    /// one at `p`.
    fn at(&mut self, p: [f64; 2]) -> usize {
        if let Some(known) = self.places.get(&bits(p)) {
            return *known;
        }
        let [x, y] = p.map(|v| (v / SHARED).floor() as i64);
        let around = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| [dx, dy]));
        let near = around
            .filter_map(|[dx, dy]| {
                let cell = [x.saturating_add(dx), y.saturating_add(dy)];
                self.ends.get(&cell)
            })
            .flatten()
            .map(|at| (apart(self.all[*at], p), *at))
            .filter(|(apart, _)| *apart <= SHARED)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let at = near.map_or_else(
            || {
                let at = self.push(p);
                self.ends.entry([x, y]).or_default().push(at);
                at
            },
            |(_, at)| at,
        );
        self.places.insert(bits(p), at);
        at
    }

    /// The arc counterclockwise from the first of `ends` to the second.
    fn arc(
        &mut self,
        center: [f64; 2],
        radius: f64,
        ends: [[f64; 2]; 2],
        sweep: f64,
    ) -> Option<SketchedCurve> {
        let shared = ends.map(|end| self.at(end));
        let moved = if shared[0] == shared[1] {
            if sweep <= PI || radius < SHARED {
                return None;
            }
            None
        } else {
            let [a, b] = shared.map(|end| self.all[end]);
            Some(between(center, a, b))
                .filter(|moved| sweep <= PI || apart(*moved, center) <= 2.0 * SHARED)
        };
        // Nearly a whole turn: sharing its close ends would close it or shift all of it.
        let (center, ends) = moved.map_or_else(
            || (center, ends.map(|end| self.own(end))),
            |moved| (moved, shared),
        );
        Some(SketchedCurve::Arc {
            center: self.center(center),
            ends,
        })
    }

    fn own(&mut self, p: [f64; 2]) -> usize {
        if let Some(known) = self.own.get(&bits(p)) {
            return *known;
        }
        let at = self.push(p);
        self.own.insert(bits(p), at);
        at
    }

    fn push(&mut self, p: [f64; 2]) -> usize {
        self.all.push(p);
        self.all.len() - 1
    }

    /// The center at `p`. Circles around one share it.
    fn center(&mut self, p: [f64; 2]) -> usize {
        let cell = p.map(|v| (v / (10.0 * LEVEL)).round() as i64);
        *self.centers.entry(cell).or_insert_with(|| {
            self.all.push(p);
            self.all.len() - 1
        })
    }
}
