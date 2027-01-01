//! Sketch curves split at their intersections into fragments, assembled into regions with stable identity.

// Builds and the sketch tools read regions, replay never does, so they may use the platform's math library.
#![allow(clippy::disallowed_methods)]

use crate::curve_crossings::{self, Track};
use crate::free_curve::{distance_to, sampled, Chain, Cubic};
use crate::inputs::ProjectInputs;
use crate::operation::open_chain::Span;
use crate::operation::sketch::{Point2D, Sketch, SketchEntity};
use crate::operation::sketch_pattern::PatternKind;
use crate::operation::sketch_text::{PlacedSide, PlacedText};
use crate::oval::{Oval, OvalPart};
use crate::topo::name::{CurveFragmentKey, FragmentStart, RegionKey};
use region_walls::RegionWalls;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;
use uuid::Uuid;

mod region_lookup;
mod region_walls;
mod trim_gaps;

pub use region_lookup::{PickedRegions, RegionLookup};

/// Positions closer than this are the same profile vertex.
pub(crate) const POINT_TOLERANCE: f64 = 1e-7;

/// Loops with absolute area below this are degenerate.
const AREA_EPS: f64 = 1e-12;

/// The complete 2D decomposition of one sketch.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Profile {
    pub fragments: Vec<CurveFragment>,
    pub regions: Vec<ProfileRegion>,
    /// Whether `regions` lacks a closed loop whose area is too large for a number.
    pub too_large: bool,
    /// Texts lie over the curves: their letters neither cut a curve nor open a hole in its regions.
    pub texts: Vec<TextProfile>,
}

/// The ends of the curves of a sketch that encloses nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LooseEnds {
    /// Where one curve ends and no other goes on.
    pub ends: Vec<Point2D>,
    /// Whether the curves look like a shape meant to close: three or more of them, or two ends that nearly meet.
    pub meant_closed: bool,
}

/// How near two loose ends lie for a shape that nearly closes, as a share of its size.
const NEARLY_CLOSED: f64 = 0.1;

/// The letters of one text.
#[derive(Debug, Clone, PartialEq)]
pub struct TextProfile {
    pub text: Uuid,
    /// The sides and areas of the letters.
    pub letters: Profile,
    /// A box around each of the areas, as the lowest and highest corner.
    boxes: Vec<[f64; 4]>,
}

/// One piece of a sketch entity between two intersections.
#[derive(Debug, Clone, PartialEq)]
pub struct CurveFragment {
    pub key: CurveFragmentKey,
    /// Every start its key could have, one per curve cutting where it starts, `Own` for its own end or for a full circle cut only there, the key's start first.
    pub starts: Vec<FragmentStart>,
    /// Every key the fragments of other entities lying on this one could have, which it stands for.
    pub collapsed: Vec<CurveFragmentKey>,
    pub start: ProfileVertex,
    pub end: ProfileVertex,
    pub curve: FragmentCurve,
    /// Whether it is a full circle or a piece of one, not of an arc.
    pub of_circle: bool,
    /// The curve that cut an arc trimmed from a circle where this piece starts, until that corner
    /// got a fillet or a chamfer.
    pub rounded: Option<Uuid>,
}

/// Endpoint identity of a fragment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProfileVertex {
    /// Some when the vertex comes from a sketch point.
    pub point: Option<Uuid>,
    /// Deterministic for intersection-only vertices.
    pub ordinal: u32,
}

/// Geometry of one fragment.
#[derive(Debug, Clone, PartialEq)]
pub enum FragmentCurve {
    Line {
        from: Point2D,
        to: Point2D,
    },
    /// Counterclockwise from `start` to `end` angle, `end > start`,
    /// `end - start <= TAU` (a full circle spans exactly `TAU`).
    Arc {
        center: Point2D,
        radius: f64,
        start: f64,
        end: f64,
    },
    /// Cubic pieces joined end to end, a part of one spline.
    Spline {
        pieces: Vec<Cubic>,
    },
    Ellipse(OvalPart),
}

impl CurveFragment {
    /// Whether `key` names this fragment, or one lying on it.
    pub(crate) fn is_named(&self, key: &CurveFragmentKey) -> bool {
        (self.key.entity == key.entity && self.starts.contains(&key.start))
            || self.collapsed.contains(key)
    }

    /// Whether the curve of `entity` runs along this fragment.
    pub(crate) fn runs_along(&self, entity: Uuid) -> bool {
        self.key.entity == entity || self.collapsed.iter().any(|key| key.entity == entity)
    }
}

impl FragmentCurve {
    /// Points along the curve from its start to its end, `per_turn` of them for a whole circle.
    #[must_use]
    pub fn points(&self, per_turn: usize) -> Vec<Point2D> {
        match *self {
            Self::Spline { ref pieces } => sampled(pieces, per_turn),
            Self::Ellipse(ref part) => part.points(per_turn),
            Self::Line { from, to } => vec![from, to],
            Self::Arc {
                center,
                radius,
                start,
                end,
            } => {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_precision_loss
                )]
                let steps = (((end - start) / TAU * per_turn as f64).ceil() as usize).max(2);
                (0..=steps)
                    .map(|i| {
                        #[allow(clippy::cast_precision_loss)]
                        let angle = (end - start).mul_add(i as f64 / steps as f64, start);
                        Point2D::new(
                            radius.mul_add(angle.cos(), center.x),
                            radius.mul_add(angle.sin(), center.y),
                        )
                    })
                    .collect()
            }
        }
    }

    pub(crate) fn ends(&self) -> (Point2D, Point2D) {
        let (start, end, _) = curve_samples(self);
        (start, end)
    }

    /// Distance from `p` to the nearest point of the curve.
    pub(crate) fn distance(&self, p: Point2D) -> f64 {
        match *self {
            Self::Spline { ref pieces } => distance_to(pieces, p),
            Self::Ellipse(ref part) => part.nearest(p).1,
            Self::Line { from, to } => segment_distance(p, from, to),
            Self::Arc {
                center,
                radius,
                start,
                end,
            } => {
                let angle = (p.y - center.y).atan2(p.x - center.x);
                if (angle - start).rem_euclid(TAU) <= end - start {
                    (p.distance(center) - radius).abs()
                } else {
                    let (a, b) = self.ends();
                    p.distance(a).min(p.distance(b))
                }
            }
        }
    }
}

/// Where `entity` meets the segment from `a` to `b`.
pub(crate) fn segment_crossings(
    sketch: &Sketch,
    a: Point2D,
    b: Point2D,
    entity: &SketchEntity,
) -> Vec<Point2D> {
    crossings(sketch, &EntityGeom::Line { a, b }, entity)
}

/// Where `entity` meets the full circle around `center`.
#[must_use]
pub fn circle_crossings(
    sketch: &Sketch,
    center: Point2D,
    radius: f64,
    entity: &SketchEntity,
) -> Vec<Point2D> {
    let circle = EntityGeom::Arc {
        c: center,
        r: radius,
        start: 0.0,
        sweep: TAU,
    };
    crossings(sketch, &circle, entity)
}

/// Where `entity` meets the ellipse or part of one `part`.
#[must_use]
pub fn oval_crossings(sketch: &Sketch, part: OvalPart, entity: &SketchEntity) -> Vec<Point2D> {
    crossings(sketch, &EntityGeom::Ellipse(part), entity)
}

fn crossings(sketch: &Sketch, carrier: &EntityGeom, entity: &SketchEntity) -> Vec<Point2D> {
    let Some(geom) = entity_geom(sketch, entity) else {
        return Vec::new();
    };
    if geom.meets_by_tracks() || carrier.meets_by_tracks() {
        return meetings(carrier, &geom)
            .into_iter()
            .map(|(p, _, _)| p)
            .collect();
    }
    intersections(carrier, &geom)
        .into_iter()
        .filter(|p| carrier.touch_param(*p).is_some() && geom.touch_param(*p).is_some())
        .collect()
}

/// One closed chain of fragments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileLoop {
    /// Fragments in traversal order with their direction (true = forward).
    pub fragments: Vec<(CurveFragmentKey, bool)>,
}

/// One enclosed area of the sketch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileRegion {
    pub key: RegionKey,
    pub outer: ProfileLoop,
    pub holes: Vec<ProfileLoop>,
    /// A point strictly inside the region.
    pub probe: Point2D,
    /// The text a letter's area is part of, which is picked as a whole.
    pub text: Option<Uuid>,
}

/// Persistent reference to one profile region, resolved on every rebuild.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegionRef {
    /// Semantic profile region selected at pick time.
    pub key: RegionKey,
    /// Sketch-plane point inside the region at selection time.
    pub probe: Point2D,
    /// Bounding curve fragments at selection time (sorted), the repair fallback.
    pub boundary: Vec<CurveFragmentKey>,
    /// The sketch pattern instance the region belongs to, when it is a copy or follows the count.
    pub pattern: Option<crate::operation::sketch_pattern::PatternRegion>,
    /// The regions the pick covered when the user accepted it as found again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accepted: Vec<RegionKey>,
    /// Whether the pick is lost once no region keeps half of its boundary, instead of taking the one at its point. False for picks saved before it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub must_keep_half: bool,
    /// Whether its curves bounded every region of its sketch, so that a sketch without any of them was drawn again and the pick takes its only region. False for picks saved before it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole_sketch: bool,
}

impl RegionRef {
    /// A pick made now of the region `key`, clicked at `probe`, which a step stores through [`Sketch::region_picks`].
    #[must_use]
    pub fn new(key: RegionKey, probe: Point2D) -> Self {
        Self {
            boundary: key.boundary.clone(),
            key,
            probe,
            pattern: None,
            accepted: Vec::new(),
            must_keep_half: true,
            whole_sketch: false,
        }
    }

    /// The pick as its region is looked up. Once an outline drawn in place of its own is accepted, that one finds the region and its key only names it, also when the curves of the key come back.
    #[must_use]
    pub fn sought(&self) -> Cow<'_, Self> {
        if !self.whole_sketch || self.boundary == self.key.boundary {
            return Cow::Borrowed(self);
        }
        let key = RegionKey {
            sketch: self.key.sketch,
            boundary: self.boundary.clone(),
            ordinal: 0,
        };
        Cow::Owned(Self {
            key,
            ..self.clone()
        })
    }
}

impl Eq for RegionRef {}

impl std::hash::Hash for RegionRef {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key.hash(state);
        self.probe.hash(state);
        self.boundary.hash(state);
        self.pattern.hash(state);
        self.accepted.hash(state);
        self.must_keep_half.hash(state);
        self.whole_sketch.hash(state);
    }
}

/// Resolved geometry of one sketch entity, parametrized for splitting.
#[derive(Debug, Clone)]
pub(crate) enum EntityGeom {
    /// Parameter t in [0, 1].
    Line { a: Point2D, b: Point2D },
    /// Parameter is the ccw angle offset from `start`, in [0, sweep].
    /// A full circle has `start = 0`, `sweep = TAU`.
    Arc {
        c: Point2D,
        r: f64,
        start: f64,
        sweep: f64,
    },
    /// Parameter counts the pieces, so it is whole at their joints.
    Spline(Arc<Chain>),
    /// Parameter is the angle offset from the start of the part.
    Ellipse(OvalPart),
}

/// An axis aligned box around a curve or a polygon.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    low: Point2D,
    high: Point2D,
}

impl Bounds {
    fn of(points: &[Point2D]) -> Self {
        let (min, max) = (f64::INFINITY, f64::NEG_INFINITY);
        points.iter().fold(
            Self {
                low: Point2D::new(min, min),
                high: Point2D::new(max, max),
            },
            |Self { low, high }, p| Self {
                low: Point2D::new(low.x.min(p.x), low.y.min(p.y)),
                high: Point2D::new(high.x.max(p.x), high.y.max(p.y)),
            },
        )
    }

    /// Whether more than `margin` lies between this box and `other`.
    fn apart(&self, other: &Self, margin: f64) -> bool {
        other.low.x > self.high.x + margin
            || self.low.x > other.high.x + margin
            || other.low.y > self.high.y + margin
            || self.low.y > other.high.y + margin
    }

    /// At most the distance from `p` to anything in this box, negative inside it.
    fn distance(&self, p: Point2D) -> f64 {
        let beside = (self.low.x - p.x).max(p.x - self.high.x);
        beside.max(self.low.y - p.y).max(p.y - self.high.y)
    }

    /// A distance far above the rounding of anything computed inside the box.
    fn slack(&self) -> f64 {
        let reach = [self.low.x, self.low.y, self.high.x, self.high.y]
            .into_iter()
            .fold(1e3, |reach: f64, v| reach.max(v.abs()));
        reach * 1e-7
    }
}

fn sub(a: Point2D, b: Point2D) -> (f64, f64) {
    (a.x - b.x, a.y - b.y)
}

fn cross(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0.mul_add(b.1, -(a.1 * b.0))
}

impl EntityGeom {
    fn bounds(&self) -> Bounds {
        let [left, low, right, high] = self.corners();
        Bounds::of(&[Point2D::new(left, low), Point2D::new(right, high)])
    }

    /// The directions of shorter lines are too coarse for [`line_line`] to tell how far apart they lie.
    fn is_tiny_line(&self) -> bool {
        matches!(*self, Self::Line { a, b } if a.distance(b) < 1e-2)
    }

    fn point_at(&self, param: f64) -> Point2D {
        match *self {
            Self::Spline(ref chain) => chain.at(param),
            Self::Ellipse(ref part) => part.at(param),
            Self::Line { a, b } => Point2D::new(
                (b.x - a.x).mul_add(param, a.x),
                (b.y - a.y).mul_add(param, a.y),
            ),
            Self::Arc { c, r, start, .. } => {
                let angle = start + param;
                Point2D::new(r.mul_add(angle.cos(), c.x), r.mul_add(angle.sin(), c.y))
            }
        }
    }

    const fn full_circle(c: Point2D, r: f64) -> Self {
        Self::Arc {
            c,
            r,
            start: 0.0,
            sweep: TAU,
        }
    }

    /// The whole circle or ellipse an arc is a part of, another curve as it is.
    fn closed_up(&self) -> Self {
        match *self {
            Self::Arc { c, r, .. } => Self::full_circle(c, r),
            Self::Ellipse(OvalPart { oval, .. }) => Self::Ellipse(OvalPart {
                oval,
                start: 0.0,
                sweep: TAU,
            }),
            Self::Line { .. } | Self::Spline(_) => self.clone(),
        }
    }

    /// The two ends with their parameters, none for a closed curve.
    fn ends(&self) -> Vec<(Point2D, f64)> {
        if self.is_closed() {
            return Vec::new();
        }
        vec![
            (self.point_at(0.0), 0.0),
            (self.point_at(self.param_end()), self.param_end()),
        ]
    }

    /// The parameter of `p` when it lies on the curve within [`POINT_TOLERANCE`].
    fn touch_param(&self, p: Point2D) -> Option<f64> {
        let param = self.param_of(p, POINT_TOLERANCE)?;
        (self.point_at(param).distance(p) <= POINT_TOLERANCE).then_some(param)
    }

    fn param_end(&self) -> f64 {
        match *self {
            Self::Line { .. } => 1.0,
            Self::Arc { sweep, .. } => sweep,
            Self::Spline(ref chain) => chain.end(),
            Self::Ellipse(ref part) => part.sweep,
        }
    }

    /// Whether the curve runs back into itself without an end.
    fn is_closed(&self) -> bool {
        match self {
            Self::Spline(chain) => chain.is_closed(),
            Self::Ellipse(part) => part.is_whole(),
            _ => self.is_full_circle(),
        }
    }

    /// The direction the curve runs at `param`, of any length.
    fn runs(&self, param: f64) -> (f64, f64) {
        match *self {
            Self::Line { a, b } => sub(b, a),
            Self::Arc { start, .. } => {
                let angle = start + param;
                (-angle.sin(), angle.cos())
            }
            Self::Spline(ref chain) => {
                let direction = chain.direction(param);
                (direction.x, direction.y)
            }
            Self::Ellipse(ref part) => {
                let direction = part.oval.direction(part.start + param);
                (direction.x, direction.y)
            }
        }
    }

    /// Whether a closed curve runs counterclockwise, `None` for one with ends.
    fn runs_counterclockwise(&self) -> Option<bool> {
        match self {
            Self::Spline(chain) => chain.is_closed().then(|| chain.area() > 0.0),
            _ => self.is_closed().then_some(true),
        }
    }

    const fn is_full_circle(&self) -> bool {
        matches!(*self, Self::Arc { sweep, .. } if sweep >= TAU)
    }

    /// Whether crossings with it are searched for step by step. Two lines or circles have formulas.
    const fn meets_by_tracks(&self) -> bool {
        matches!(self, Self::Spline(_) | Self::Ellipse(_))
    }

    /// The lowest and highest corner of a box around the curve, around the whole circle or ellipse for an arc.
    fn corners(&self) -> [f64; 4] {
        match *self {
            Self::Line { a, b } => [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)],
            Self::Arc { c, r, .. } => [c.x - r, c.y - r, c.x + r, c.y + r],
            Self::Spline(ref chain) => chain.bounds(),
            Self::Ellipse(ref part) => part.oval.bounds(),
        }
    }

    /// Whether two parameters mark one place of the curve, not two branches crossing there.
    fn same_place(&self, p: f64, q: f64) -> bool {
        if self.point_at(p).distance(self.point_at(q)) >= POINT_TOLERANCE {
            return false;
        }
        let Self::Spline(chain) = self else {
            return true;
        };
        let near = |middle: f64| chain.at(middle).distance(chain.at(p)) < 10.0 * POINT_TOLERANCE;
        near(f64::midpoint(p, q))
            || (chain.is_closed() && {
                let middle = f64::midpoint(p, q) + chain.end() / 2.0;
                near(middle % chain.end())
            })
    }

    /// Parameter of a point known to lie on the curve, `None` when outside
    /// the parameter range (arcs) or off the segment (lines).
    fn param_of(&self, p: Point2D, tolerance: f64) -> Option<f64> {
        match *self {
            Self::Spline(ref chain) => {
                if curve_crossings::apart(&chain.bounds(), &[p.x, p.y, p.x, p.y]) {
                    return None;
                }
                let (param, distance) = chain.nearest(p);
                (distance <= tolerance).then_some(param)
            }
            Self::Ellipse(ref part) => {
                let (param, distance) = part.nearest(p);
                (distance <= tolerance).then_some(param)
            }
            Self::Line { a, b } => {
                let len = a.distance(b);
                if len < POINT_TOLERANCE {
                    return None;
                }
                let t = (p.x - a.x).mul_add(b.x - a.x, (p.y - a.y) * (b.y - a.y)) / len.powi(2);
                let slack = tolerance / len;
                (-slack..=1.0 + slack)
                    .contains(&t)
                    .then(|| t.clamp(0.0, 1.0))
            }
            Self::Arc {
                c, r, start, sweep, ..
            } => {
                let angle = (p.y - c.y).atan2(p.x - c.x);
                let mut offset = (angle - start).rem_euclid(TAU);
                let slack = tolerance / r;
                // Map points at the seam of a full sweep onto both ends.
                if offset > sweep {
                    if (offset - TAU).abs() < slack {
                        offset = 0.0;
                    } else if (offset - sweep).abs() < slack {
                        offset = sweep;
                    } else {
                        return None;
                    }
                }
                Some(offset)
            }
        }
    }
}

/// Whether two ellipses are one within the point tolerance, counted from the same axis.
pub(crate) fn same_oval(a: &Oval, b: &Oval) -> bool {
    let near = |p: Point2D, q: Point2D| p.distance(q) < POINT_TOLERANCE;
    near(a.center, b.center) && near(a.first, b.first) && near(a.second, b.second)
}

/// Whether two circles, each a center and a radius, are one within the point tolerance.
pub(crate) fn same_circle((c1, r1): (Point2D, f64), (c2, r2): (Point2D, f64)) -> bool {
    c1.distance(c2) < POINT_TOLERANCE && (r1 - r2).abs() < POINT_TOLERANCE
}

/// Split-point candidates of two entity geometries: proper intersections,
/// plus curve endpoints when the geometries overlap along a shared span.
/// Callers keep only candidates lying on both curves.
fn intersections(a: &EntityGeom, b: &EntityGeom) -> Vec<Point2D> {
    match (a, b) {
        (EntityGeom::Line { a: a1, b: b1 }, EntityGeom::Line { a: a2, b: b2 }) => {
            line_line(*a1, *b1, *a2, *b2)
        }
        (EntityGeom::Line { a: la, b: lb }, EntityGeom::Arc { c, r, .. })
        | (EntityGeom::Arc { c, r, .. }, EntityGeom::Line { a: la, b: lb }) => {
            line_circle(*la, *lb, *c, *r)
        }
        (EntityGeom::Arc { c: c1, r: r1, .. }, EntityGeom::Arc { c: c2, r: r2, .. }) => {
            if same_circle((*c1, *r1), (*c2, *r2)) {
                // Same circle: split each arc at the other's endpoints, the
                // coincident spans deduplicate into one fragment later.
                return [a, b]
                    .iter()
                    .filter(|g| !g.is_full_circle())
                    .flat_map(|g| [g.point_at(0.0), g.point_at(g.param_end())])
                    .collect();
            }
            circle_circle(*c1, *r1, *c2, *r2)
        }
        _ => meetings(a, b).into_iter().map(|(p, _, _)| p).collect(),
    }
}

/// Where two curves meet, with the parameter on each.
fn meetings(a: &EntityGeom, b: &EntityGeom) -> Vec<(Point2D, f64, f64)> {
    if !a.meets_by_tracks() && !b.meets_by_tracks() {
        return intersections(a, b)
            .into_iter()
            .filter_map(|p| {
                Some((
                    p,
                    a.param_of(p, POINT_TOLERANCE)?,
                    b.param_of(p, POINT_TOLERANCE)?,
                ))
            })
            .collect();
    }
    if curve_crossings::apart(&a.corners(), &b.corners()) {
        return Vec::new();
    }
    let mut found: Vec<(Point2D, f64, f64)> = Vec::new();
    let (tracks_a, tracks_b) = (tracks(a), tracks(b));
    for (track_a, box_a, start_a, scale_a) in &tracks_a {
        for (track_b, box_b, start_b, scale_b) in &tracks_b {
            if curve_crossings::apart(box_a, box_b) {
                continue;
            }
            for m in curve_crossings::meetings(track_a, track_b) {
                let on = (
                    scale_a.mul_add(m.on[0], *start_a),
                    scale_b.mul_add(m.on[1], *start_b),
                );
                // Pieces sharing a joint both meet the other curve there.
                if !found
                    .iter()
                    .any(|(_, s, t)| a.same_place(*s, on.0) && b.same_place(*t, on.1))
                {
                    found.push((m.at, on.0, on.1));
                }
            }
        }
    }
    found
}

/// The parts of a curve [`curve_crossings::meetings`] takes, each with a box around it, its first parameter and how many it covers.
fn tracks(geom: &EntityGeom) -> Vec<(Track<'_>, [f64; 4], f64, f64)> {
    match geom {
        EntityGeom::Line { a, b } => vec![(Track::Line { a: *a, b: *b }, geom.corners(), 0.0, 1.0)],
        EntityGeom::Arc { c, r, start, sweep } => vec![(
            Track::Arc {
                center: *c,
                radius: *r,
                start: *start,
                sweep: *sweep,
            },
            geom.corners(),
            0.0,
            *sweep,
        )],
        EntityGeom::Ellipse(part) => vec![(Track::Ellipse(part), geom.corners(), 0.0, part.sweep)],
        EntityGeom::Spline(chain) => chain
            .pieces()
            .iter()
            .enumerate()
            .map(|(i, piece)| {
                #[allow(clippy::cast_precision_loss)]
                let start = i as f64;
                (Track::Cubic(piece), piece.bounds(), start, 1.0)
            })
            .collect(),
    }
}

fn line_line(a1: Point2D, b1: Point2D, a2: Point2D, b2: Point2D) -> Vec<Point2D> {
    let d1 = sub(b1, a1);
    let d2 = sub(b2, a2);
    let denom = cross(d1, d2);
    let offset = sub(a2, a1);
    if denom.abs() < 1e-12 {
        // Parallel lines only meet on a shared line, where splitting at all
        // four endpoints handles touching and overlapping spans alike.
        if cross(d1, offset).abs() > POINT_TOLERANCE {
            return vec![];
        }
        return vec![a1, b1, a2, b2];
    }
    let t = cross(offset, d2) / denom;
    let u = cross(offset, d1) / denom;
    let tol = 1e-9;
    if (-tol..=1.0 + tol).contains(&t) && (-tol..=1.0 + tol).contains(&u) {
        vec![Point2D::new(d1.0.mul_add(t, a1.x), d1.1.mul_add(t, a1.y))]
    } else {
        vec![]
    }
}

fn line_circle(line_a: Point2D, line_b: Point2D, center: Point2D, radius: f64) -> Vec<Point2D> {
    let dir = sub(line_b, line_a);
    let len = dir.0.hypot(dir.1);
    if len < POINT_TOLERANCE {
        return vec![];
    }
    let unit = (dir.0 / len, dir.1 / len);
    let offset = sub(center, line_a);
    // Foot of the perpendicular from the center, and the center's distance to the line.
    let along = offset.0.mul_add(unit.0, offset.1 * unit.1);
    let off_line = cross(unit, offset).abs();
    if off_line > radius + POINT_TOLERANCE {
        return vec![];
    }
    // A touch within the tolerance counts as one point, solved tangencies are never exact.
    let half_chord = if (off_line - radius).abs() <= POINT_TOLERANCE {
        0.0
    } else {
        radius.mul_add(radius, -(off_line * off_line)).sqrt()
    };
    let mut out = Vec::new();
    for s in if half_chord == 0.0 {
        vec![along]
    } else {
        vec![along - half_chord, along + half_chord]
    } {
        if (-POINT_TOLERANCE..=len + POINT_TOLERANCE).contains(&s) {
            out.push(Point2D::new(
                unit.0.mul_add(s, line_a.x),
                unit.1.mul_add(s, line_a.y),
            ));
        }
    }
    out
}

/// Intersections of two distinct circles (coincident circles are split at
/// arc endpoints by the caller instead).
fn circle_circle(c1: Point2D, r1: f64, c2: Point2D, r2: f64) -> Vec<Point2D> {
    let d = c1.distance(c2);
    if d < POINT_TOLERANCE {
        return vec![];
    }
    let (outer, inner) = (r1 + r2, (r1 - r2).abs());
    if d > outer + POINT_TOLERANCE || d < inner - POINT_TOLERANCE {
        return vec![];
    }
    let ux = (c2.x - c1.x) / d;
    let uy = (c2.y - c1.y) / d;
    // A touch within the tolerance counts as one point, on the line through
    // both centers at `r1` from `c1`, away from `c2` when `c1`'s circle holds `c2`'s.
    if (d - outer).abs() <= POINT_TOLERANCE || (d - inner).abs() <= POINT_TOLERANCE {
        let side = if (d - inner).abs() <= POINT_TOLERANCE && r2 > r1 {
            -1.0
        } else {
            1.0
        };
        return vec![Point2D::new(
            (ux * side).mul_add(r1, c1.x),
            (uy * side).mul_add(r1, c1.y),
        )];
    }
    // Distance from c1 to the chord line along the center axis.
    let along = (d.mul_add(d, r1.mul_add(r1, -(r2 * r2)))) / (2.0 * d);
    let h = r1.mul_add(r1, -(along * along)).max(0.0).sqrt();
    let base = Point2D::new(ux.mul_add(along, c1.x), uy.mul_add(along, c1.y));
    vec![
        Point2D::new((-uy).mul_add(h, base.x), ux.mul_add(h, base.y)),
        Point2D::new(uy.mul_add(h, base.x), (-ux).mul_add(h, base.y)),
    ]
}

/// Deterministic id for positions: sketch point id when close to one,
/// otherwise an ordinal assigned by sorted position.
struct VertexInterner {
    /// Sketch points (id, position).
    sketch_points: Vec<(Uuid, Point2D)>,
    /// Deduplicated intersection-only positions, sorted by (x, y).
    virtual_positions: Vec<Point2D>,
}

impl VertexInterner {
    fn new(sketch: &Sketch, mut candidates: Vec<Point2D>) -> Self {
        let sketch_points: Vec<(Uuid, Point2D)> =
            sketch.points.iter().map(|(id, p)| (*id, p.pos)).collect();
        candidates.retain(|p| {
            sketch_points
                .iter()
                .all(|(_, sp)| p.distance(*sp) >= POINT_TOLERANCE)
        });
        candidates.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        let mut virtual_positions: Vec<Point2D> = Vec::new();
        for p in candidates {
            if virtual_positions
                .iter()
                .all(|q| p.distance(*q) >= POINT_TOLERANCE)
            {
                virtual_positions.push(p);
            }
        }
        Self {
            sketch_points,
            virtual_positions,
        }
    }

    fn vertex(&self, p: Point2D) -> ProfileVertex {
        if let Some((id, _)) = self
            .sketch_points
            .iter()
            .find(|(_, sp)| p.distance(*sp) < POINT_TOLERANCE)
        {
            return ProfileVertex {
                point: Some(*id),
                ordinal: 0,
            };
        }
        let ordinal = self
            .virtual_positions
            .iter()
            .position(|q| p.distance(*q) < POINT_TOLERANCE)
            .unwrap_or(usize::MAX);
        ProfileVertex {
            point: None,
            ordinal: u32::try_from(ordinal).unwrap_or(u32::MAX),
        }
    }
}

/// Resolves an entity to parametric geometry, skipping dangling or degenerate ones.
pub(crate) fn entity_geom(sketch: &Sketch, entity: &SketchEntity) -> Option<EntityGeom> {
    let pos = |id: &Uuid| sketch.point_position(*id);
    match entity {
        SketchEntity::Line { start, end } => {
            let (a, b) = (pos(start)?, pos(end)?);
            (a.distance(b) > POINT_TOLERANCE).then_some(EntityGeom::Line { a, b })
        }
        SketchEntity::Circle { center, radius } => {
            let c = pos(center)?;
            (*radius > POINT_TOLERANCE).then_some(EntityGeom::Arc {
                c,
                r: *radius,
                start: 0.0,
                sweep: TAU,
            })
        }
        SketchEntity::Arc { center, start, end } => {
            let (c, s, e) = (pos(center)?, pos(start)?, pos(end)?);
            let r = c.distance(s);
            if r <= POINT_TOLERANCE {
                return None;
            }
            let start_angle = (s.y - c.y).atan2(s.x - c.x);
            let end_angle = (e.y - c.y).atan2(e.x - c.x);
            let sweep = (end_angle - start_angle).rem_euclid(TAU);
            (sweep > 1e-9).then_some(EntityGeom::Arc {
                c,
                r,
                start: start_angle,
                sweep,
            })
        }
        SketchEntity::Spline { .. } | SketchEntity::Curve(_) => Chain::of(sketch, entity)
            .map(Arc::new)
            .map(EntityGeom::Spline),
        SketchEntity::Ellipse { .. } | SketchEntity::EllipticalArc { .. } => {
            OvalPart::of(sketch, entity).map(EntityGeom::Ellipse)
        }
        // A text is many curves and no single one, `Profile::texts` holds them. The walk replaces projected edges with lines before profiles run.
        SketchEntity::Text(_) | SketchEntity::Projected { .. } => None,
    }
}

/// Whether curve `over` runs along all of curve `under`.
pub(crate) fn runs_along(over: &EntityGeom, under: &EntityGeom) -> bool {
    // A line or round through a few points of another is the same curve, a spline or ellipse may wind in between.
    let steps = if over.meets_by_tracks() || under.meets_by_tracks() {
        32u32
    } else {
        4
    };
    (0..=steps).all(|step| {
        let at = under.point_at(under.param_end() * f64::from(step) / f64::from(steps));
        over.touch_param(at).is_some()
    })
}

/// How a cut is told from the other cuts by the same entity.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Order {
    /// By its place among them.
    Along(f64),
    /// By a number of its own.
    Named(u32),
}

/// The cuts at a split point, each with its order.
type Cuts = Vec<(Option<Uuid>, Order)>;

/// A split point's parameter with every cut there.
type SplitPoint = (f64, Cuts);

/// Every start the fragment beginning at each split point takes when one
/// entity cutting there (`None` for the entity's own end) names it, counting
/// the cuts by that entity before this one in its order, the `missing` ones
/// too. The first is its key: the lowest `rank` wins, then the own end, then
/// the smallest id.
fn fragment_starts(
    splits: &[SplitPoint],
    missing: &[Cuts],
    rank: impl Fn(Option<Uuid>) -> u8,
) -> Vec<Vec<FragmentStart>> {
    let order_in = |cuts: &Cuts, by: Uuid| {
        cuts.iter()
            .find(|(c, _)| *c == Some(by))
            .map(|(_, order)| *order)
    };
    let order_at = |i: usize, by: Uuid| order_in(&splits[i].1, by);
    (0..splits.len())
        .map(|i| {
            let mut cutters: Vec<Option<Uuid>> = splits[i].1.iter().map(|(c, _)| *c).collect();
            cutters.sort_unstable_by_key(|cutter| (rank(*cutter), *cutter));
            cutters.dedup();
            cutters
                .into_iter()
                .map(|cutter| {
                    cutter.map_or(FragmentStart::Own, |by| {
                        let mine = match order_at(i, by).expect("the cutter cuts here") {
                            Order::Along(at) => at,
                            Order::Named(nth) => return FragmentStart::Cut { by, nth },
                        };
                        let earlier = (0..splits.len())
                            .filter(|&j| j != i)
                            .filter_map(|j| match order_at(j, by)? {
                                Order::Along(order) => Some((order, j)),
                                Order::Named(_) => None,
                            })
                            .filter(|&(order, j)| order.total_cmp(&mine).then(j.cmp(&i)).is_lt())
                            .count();
                        let missing = (missing.iter())
                            .filter_map(|cuts| order_in(cuts, by))
                            .filter(|order| matches!(order, Order::Along(at) if *at < mine))
                            .count();
                        let nth = u32::try_from(earlier + missing)
                            .expect("an entity has fewer than u32::MAX cuts");
                        FragmentStart::Cut { by, nth }
                    })
                })
                .collect()
        })
        .collect()
}

/// Parameter intervals between consecutive split parameters. Closed curves
/// wrap around, an unsplit one is one span all the way round.
fn parameter_spans(geom: &EntityGeom, unique: &[f64]) -> Vec<(f64, f64)> {
    if geom.is_closed() {
        let round = geom.param_end();
        match unique.len() {
            0 => vec![(0.0, round)],
            1 => vec![(unique[0], unique[0] + round)],
            _ => {
                let mut spans: Vec<(f64, f64)> = unique.windows(2).map(|w| (w[0], w[1])).collect();
                spans.push((unique[unique.len() - 1], unique[0] + round));
                spans
            }
        }
    } else {
        unique.windows(2).map(|w| (w[0], w[1])).collect()
    }
}

/// A split parameter on a curve, the entity cutting there and the order of that cut among its cuts.
type Cut = (f64, Option<Uuid>, Order);

/// Which way the curve `on` runs across the closed curve `around` at their parameters: `Some(true)` into it, `None` where it only touches.
fn runs_into(on: (&EntityGeom, f64), around: (&EntityGeom, f64)) -> Option<bool> {
    let (own, border) = (on.0.runs(on.1), around.0.runs(around.1));
    let turn = cross(border, own);
    let least = 1e-6 * own.0.hypot(own.1) * border.0.hypot(border.1);
    let counterclockwise = around.0.runs_counterclockwise()?;
    (turn.abs() > least).then_some((turn > 0.0) == counterclockwise)
}

/// Numbers for the cuts at `params` of the closed curve `entity`, counted from its start.
///
/// That count shifts when the points of a spline change or an ellipse turns, so each number also holds between which points, on which pieces or in which quarters all of the cuts lie and, where `ways` tells it, whether the curve runs into the other one there.
/// Once a cut moves into another one the numbers are new. Only where all of the cuts move on until that list reads the same again does a number go to another cut.
fn cut_numbers(
    sketch: &Sketch,
    entity: Uuid,
    geom: &EntityGeom,
    params: &[f64],
    ways: &[Option<bool>],
) -> Vec<Order> {
    /// More cuts than two curves have in a sketch whose regions show.
    const PLACES: u32 = 11;
    // An offset copy counts by its source, as its own pieces come and go with its distance.
    let source = sketch
        .pattern_copy(entity)
        .filter(|copy| {
            sketch
                .pattern(copy.pattern)
                .is_some_and(|p| matches!(p.kind, PatternKind::Offset { .. }))
        })
        .and_then(|copy| {
            Some((
                copy.source,
                entity_geom(sketch, &sketch.entity(copy.source)?)?,
            ))
        });
    if let Some((source, own)) = source {
        let params: Vec<f64> = params
            .iter()
            .map(|p| geom.point_at(*p))
            .map(|p| match &own {
                EntityGeom::Spline(chain) => chain.nearest(p).0,
                EntityGeom::Ellipse(part) => part.nearest(p).0,
                EntityGeom::Line { .. } | EntityGeom::Arc { .. } => 0.0,
            })
            .collect();
        return cut_numbers(sketch, source, &own, &params, ways);
    }
    let through = sketch.spline_points(entity).unwrap_or_default();
    let copies = sketch.pattern_copies();
    // What a cut lies behind. A copy counts by the points of its source, as their curves share their names in a picked pattern.
    let behind = |param: f64| -> Uuid {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a place on the curve in quarters is small and positive"
        )]
        let (gap, gaps) = match geom {
            EntityGeom::Spline(chain) => (chain.passed(param), chain.pieces().len()),
            _ => ((param / FRAC_PI_2) as usize, 4),
        };
        through.get(gap).map_or_else(
            || Uuid::from_u128((gaps as u128) << 64 | gap as u128),
            |p| {
                let source = copies.iter().find(|(id, _)| *id == p.point);
                source.map_or(p.point, |(_, copy)| copy.source)
            },
        )
    };
    // A cut on a border counts to what follows it, whichever side of it the rounding puts it.
    let params: Vec<f64> = params
        .iter()
        .map(|p| (p + 1e-6) % geom.param_end())
        .collect();
    let mut order: Vec<usize> = (0..params.len()).collect();
    order.sort_by(|a, b| params[*a].total_cmp(&params[*b]));
    // FNV-1a, which gives the same number in every version.
    let mut gaps: u64 = 0xcbf2_9ce4_8422_2325;
    for at in &order {
        let way = ways[*at].map_or(0, |into| 1 + u8::from(into));
        for byte in behind(params[*at]).into_bytes().into_iter().chain([way]) {
            gaps = (gaps ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    #[allow(clippy::cast_possible_truncation, reason = "a part of a hash is one")]
    let gaps = (gaps >> 32) as u32;
    let mut numbers = vec![Order::Named(0); params.len()];
    for (place, at) in (0..).zip(order) {
        // The highest bit keeps them apart from counted cuts.
        numbers[at] = Order::Named((1 << 31) | (gaps << PLACES) | (place % (1 << PLACES)));
    }
    numbers
}

/// Keeps the way in and out apart from counted cuts, so a curve that is opened or closed passes no name on.
const WAY: u32 = 1 << 30;

/// The orders of the places `found` where the closed curves `i` and `j`, not both circles, meet: of the cut on `i` and of that on `j`. `crossed` tells which of the two cross themselves.
fn closed_orders(
    sketch: &Sketch,
    [i, j]: [&(Uuid, EntityGeom); 2],
    crossed: [bool; 2],
    found: &[(Point2D, f64, f64)],
) -> Vec<(Order, Order)> {
    // A curve across itself has no side that stays its inside, so nothing runs into it.
    let ways_of = |first: bool| -> Vec<Option<bool>> {
        let (on, around, crossed) = if first {
            (&i.1, &j.1, crossed[1])
        } else {
            (&j.1, &i.1, crossed[0])
        };
        let ways = found.iter().map(|(_, p, q)| {
            let (own, other) = if first { (*p, *q) } else { (*q, *p) };
            runs_into((on, own), (around, other)).filter(|_| !crossed)
        });
        ways.collect()
    };
    let ways = [ways_of(true), ways_of(false)];
    // One of two cuts leads in and the other out, wherever either curve starts.
    if let [[Some(a), Some(b)], [Some(c), Some(d)]] = [&ways[0][..], &ways[1][..]] {
        if a != b && c != d {
            let way = |into: &bool| Order::Named(WAY | u32::from(!into));
            return vec![(way(a), way(c)), (way(b), way(d))];
        }
    }
    // Both by the same curve, a spline before an ellipse and else the one whose source has the smaller id, so copies agree with their sources.
    let rank = |(id, geom): &(Uuid, EntityGeom)| {
        let kind = match geom {
            EntityGeom::Spline(_) => 0,
            EntityGeom::Ellipse(_) => 1,
            _ => 2,
        };
        (
            kind,
            sketch.pattern_copy(*id).map_or(*id, |copy| copy.source),
        )
    };
    let by_first = rank(i) <= rank(j);
    let (id, geom) = if by_first { i } else { j };
    let params: Vec<f64> = found
        .iter()
        .map(|(_, p, q)| if by_first { *p } else { *q })
        .collect();
    let numbers = cut_numbers(sketch, *id, geom, &params, &ways[usize::from(!by_first)]);
    numbers.into_iter().map(|number| (number, number)).collect()
}

/// Where each curve splits, plus the split positions no sketch point holds. An
/// arc in `circles` orders and cuts other curves as the circle it was trimmed from.
#[allow(clippy::too_many_lines)]
fn split_parameters(
    sketch: &Sketch,
    geoms: &[(Uuid, EntityGeom)],
    circles: &HashMap<Uuid, Uuid>,
) -> (Vec<Vec<Cut>>, Vec<Point2D>) {
    let name = |i: usize| circles.get(&geoms[i].0).copied().unwrap_or(geoms[i].0);
    // Arcs of one circle meet each other as plain arcs.
    let apart = |i: usize, j: usize| name(i) != name(j);
    let cutter = |i: usize, j: usize| Some(if apart(i, j) { name(j) } else { geoms[j].0 });
    // The order of a cut of curve `i` among the cuts by the same entity `j`: its parameter along
    // that entity, or along the cut one when the cutter is closed, whose parameter depends on
    // where it starts. Two full circles go by side.
    let order = |(i, along_i): (usize, f64), (j, along_j): (usize, f64), p: Point2D| {
        let round =
            |k: usize| geoms[k].1.is_closed() || apart(i, j) && circles.contains_key(&geoms[k].0);
        Order::Along(match (&geoms[i].1, &geoms[j].1) {
            (EntityGeom::Arc { c: ci, .. }, EntityGeom::Arc { c: cj, .. })
                if round(i) && round(j) =>
            {
                side_of(*ci, *cj, p)
            }
            _ if round(j) => along_i,
            _ => along_j,
        })
    };
    let mut split_params: Vec<Vec<Cut>> = geoms
        .iter()
        .map(|(_, g)| {
            if g.is_closed() {
                vec![]
            } else {
                vec![
                    (0.0, None, Order::Along(0.0)),
                    (g.param_end(), None, Order::Along(0.0)),
                ]
            }
        })
        .collect();
    let own_crossings: Vec<Vec<curve_crossings::Meeting>> = geoms
        .iter()
        .map(|(_, geom)| match geom {
            EntityGeom::Spline(chain) => curve_crossings::self_meetings(chain),
            _ => vec![],
        })
        .collect();
    // Curve `k` with an arc trimmed from a circle as the whole circle.
    let whole = |k: usize| match &geoms[k] {
        (id, geom) if circles.contains_key(id) => (*id, geom.closed_up()),
        other => other.clone(),
    };
    // Where two closed curves meet that are not both circles, with the orders of both cuts. An arc
    // trimmed from a circle has the numbers of the whole circle.
    let numbered = |i: usize, j: usize| -> Vec<(Point2D, (Order, Order))> {
        let rounds = [i, j].map(|k| matches!(geoms[k].1, EntityGeom::Arc { .. }));
        if rounds == [true; 2] {
            return Vec::new();
        }
        let (a, b) = (whole(i), whole(j));
        if !a.1.is_closed() || !b.1.is_closed() {
            return Vec::new();
        }
        let found = meetings(&a.1, &b.1);
        if found.is_empty() {
            return Vec::new();
        }
        let crossed = [i, j].map(|k| !own_crossings[k].is_empty());
        let orders = closed_orders(sketch, [&a, &b], crossed, &found);
        found.iter().map(|(p, _, _)| *p).zip(orders).collect()
    };
    let number_at = |numbers: &[(Point2D, (Order, Order))], p: Point2D| {
        let near = numbers
            .iter()
            .min_by(|(a, _), (b, _)| a.distance(p).total_cmp(&b.distance(p)));
        near.filter(|(at, _)| at.distance(p) < POINT_TOLERANCE)
            .map(|(_, orders)| *orders)
    };
    let mut crossing_points: Vec<Point2D> = Vec::new();
    let boxes: Vec<(Bounds, f64, bool)> = geoms
        .iter()
        .map(|(_, g)| {
            let bounds = g.bounds();
            (bounds, bounds.slack(), g.is_tiny_line())
        })
        .collect();
    let meet = |i: usize, j: usize| {
        let ((a, slack_a, tiny_a), (b, slack_b, tiny_b)) = (&boxes[i], &boxes[j]);
        *tiny_a || *tiny_b || !a.apart(b, slack_a.max(*slack_b))
    };
    for i in 0..geoms.len() {
        for j in (i + 1)..geoms.len() {
            if !meet(i, j) {
                continue;
            }
            let numbers = numbered(i, j);
            for (p, pi, pj) in meetings(&geoms[i].1, &geoms[j].1) {
                let (at_i, at_j) = ((i, pi), (j, pj));
                let (order_i, order_j) = number_at(&numbers, p)
                    .unwrap_or_else(|| (order(at_i, at_j, p), order(at_j, at_i, p)));
                split_params[i].push((pi, cutter(i, j), order_i));
                split_params[j].push((pj, cutter(j, i), order_j));
                crossing_points.push(p);
            }
        }
    }
    for (i, (id, geom)) in geoms.iter().enumerate() {
        if matches!(geom, EntityGeom::Spline(_)) {
            let found = &own_crossings[i];
            if found.is_empty() {
                continue;
            }
            // Each cut goes by the other time the curve passes there, on a closed one by numbers that hold where it starts.
            let passes: Vec<f64> = found.iter().flat_map(|m| m.on).collect();
            let orders = if geom.is_closed() {
                cut_numbers(sketch, *id, geom, &passes, &vec![None; passes.len()])
            } else {
                let others = found.iter().flat_map(|m| [m.on[1], m.on[0]]);
                others.map(Order::Along).collect()
            };
            for (at, order) in passes.into_iter().zip(orders) {
                split_params[i].push((at, Some(*id), order));
            }
            crossing_points.extend(found.iter().map(|m| m.at));
        }
    }
    // Endpoints lying on another curve split it, whether or not the
    // intersection math found the touch (tangent ends, T-junctions).
    for i in 0..geoms.len() {
        for j in 0..geoms.len() {
            if i == j || !meet(i, j) {
                continue;
            }
            for (end, along_j) in geoms[j].1.ends() {
                let Some(pi) = geoms[i].1.touch_param(end) else {
                    continue;
                };
                let order = number_at(&numbered(i, j), end)
                    .map_or_else(|| order((i, pi), (j, along_j), end), |(order, _)| order);
                split_params[i].push((pi, cutter(i, j), order));
                crossing_points.push(end);
            }
        }
    }
    // Sketch points cover the endpoints shared between entities, full-circle
    // anchors need a virtual position, and so does an arc end its radius puts
    // off its end point.
    for (idx, (_, g)) in geoms.iter().enumerate() {
        if g.is_closed() && split_params[idx].is_empty() {
            crossing_points.push(g.point_at(0.0));
        }
        crossing_points.extend(g.ends().into_iter().map(|(end, _)| end));
    }
    (split_params, crossing_points)
}

/// The cuts each curve has besides its `splits` when every arc in `circles` is the whole circle it
/// lies on now, with the radius its start point gives it. That is the circle it was trimmed from,
/// at another size after an edit of its radius. Counting them keeps the numbers of the others
/// whatever is left of the circle.
fn missing_cuts(
    sketch: &Sketch,
    geoms: &[(Uuid, EntityGeom)],
    splits: &[Vec<SplitPoint>],
    circles: &HashMap<Uuid, Uuid>,
) -> Vec<Vec<Cuts>> {
    if circles.is_empty() {
        return vec![Vec::new(); geoms.len()];
    }
    let whole: Vec<(Uuid, EntityGeom)> = (geoms.iter())
        .map(|(id, geom)| {
            let whole = (circles.contains_key(id)).then(|| geom.closed_up());
            (*id, whole.unwrap_or_else(|| geom.clone()))
        })
        .collect();
    let (mut params, _) = split_parameters(sketch, &whole, circles);
    (whole.iter().zip(&mut params))
        .zip(geoms.iter().zip(splits))
        .map(|(((_, whole), params), ((_, geom), splits))| {
            let mut all = group_splits(whole, params);
            for (at, cuts) in &mut all {
                let at = whole.point_at(*at);
                let here = |p: f64| geom.point_at(p).distance(at) < POINT_TOLERANCE;
                if let Some((_, there)) = splits.iter().find(|(p, _)| here(*p)) {
                    cuts.retain(|(by, _)| there.iter().all(|(cutter, _)| cutter != by));
                }
            }
            all.into_iter().map(|(_, cuts)| cuts).collect()
        })
        .collect()
}

/// Whether a spline or a closed chain of drawn curves, joined end to end without a branch, crosses or touches itself.
#[must_use]
pub(crate) fn chain_crosses_itself(sketch: &Sketch) -> bool {
    let geoms: Vec<EntityGeom> = sketch
        .entities
        .iter()
        .filter(|(id, _)| !sketch.construction.contains(id))
        .filter_map(|(_, entity)| entity_geom(sketch, entity))
        .collect();
    if geoms.iter().any(|geom| {
        matches!(geom, EntityGeom::Spline(chain) if !curve_crossings::self_meetings(chain).is_empty())
    }) {
        return true;
    }
    let geoms: Vec<EntityGeom> = geoms.into_iter().filter(|geom| !geom.is_closed()).collect();
    let mut joints: Vec<Point2D> = Vec::new();
    let mut joint = |p: Point2D| {
        joints
            .iter()
            .position(|q| q.distance(p) < POINT_TOLERANCE)
            .unwrap_or_else(|| {
                joints.push(p);
                joints.len() - 1
            })
    };
    let ends: Vec<[usize; 2]> = geoms
        .iter()
        .map(|g| [joint(g.point_at(0.0)), joint(g.point_at(g.param_end()))])
        .collect();
    let mut degree = vec![0; joints.len()];
    let mut chain: Vec<usize> = (0..joints.len()).collect();
    let root = |chain: &[usize], mut j: usize| {
        while chain[j] != j {
            j = chain[j];
        }
        j
    };
    for &[a, b] in &ends {
        degree[a] += 1;
        degree[b] += 1;
        let (ra, rb) = (root(&chain, a), root(&chain, b));
        chain[ra] = rb;
    }
    let mut open = vec![false; joints.len()];
    for (j, d) in degree.iter().enumerate() {
        if *d != 2 {
            open[root(&chain, j)] = true;
        }
    }
    let mut closed: std::collections::BTreeMap<usize, Vec<&EntityGeom>> =
        std::collections::BTreeMap::new();
    for (geom, [end, _]) in geoms.iter().zip(&ends) {
        let r = root(&chain, *end);
        if !open[r] {
            closed.entry(r).or_default().push(geom);
        }
    }
    closed.values().any(|curves| {
        curves
            .iter()
            .enumerate()
            .any(|(i, a)| curves[i + 1..].iter().any(|b| meet_apart(a, b)))
    })
}

/// Whether the `curves` of `sketch` and the straight `tails` joined to them meet anywhere but where they join.
#[must_use]
pub(crate) fn path_meets_itself(
    sketch: &Sketch,
    curves: &[Uuid],
    tails: &[(Point2D, Point2D)],
) -> bool {
    /// Well above how far a tangent solved to the solver's tolerance crosses its circle from the joint.
    const JOINT: f64 = 1e-4;
    let geoms: Vec<EntityGeom> = curves
        .iter()
        .filter_map(|id| entity_geom(sketch, &sketch.entity(*id)?))
        .chain(tails.iter().map(|&(a, b)| EntityGeom::Line { a, b }))
        .collect();
    let near_joint = |p: Point2D, a: &EntityGeom, b: &EntityGeom| {
        a.ends().iter().any(|(end, _)| {
            end.distance(p) < JOINT && b.ends().iter().any(|(e, _)| e.distance(*end) < 1e-6)
        })
    };
    geoms.iter().enumerate().any(|(i, a)| {
        geoms[i + 1..].iter().any(|b| {
            intersections(a, b).into_iter().any(|p| {
                a.param_of(p, POINT_TOLERANCE).is_some()
                    && b.param_of(p, POINT_TOLERANCE).is_some()
                    && !near_joint(p, a, b)
            })
        })
    })
}

/// Whether lines and arcs joined end to end meet anywhere but where they join, `closed` when the
/// last one ends where the first starts.
#[must_use]
pub(crate) fn spans_meet(spans: &[Span], closed: bool) -> bool {
    let geoms: Vec<EntityGeom> = spans
        .iter()
        .map(|span| match *span {
            Span::Line { from, to } => EntityGeom::Line { a: from, b: to },
            Span::Arc {
                center,
                radius,
                from,
                sweep,
            } => EntityGeom::Arc {
                c: center,
                r: radius,
                start: from + sweep.min(0.0),
                sweep: sweep.abs(),
            },
        })
        .collect();
    // Two curves that join smoothly but for the solver's tolerance cross again close to their joint.
    let blur = |geom: &EntityGeom| match geom {
        EntityGeom::Line { .. } | EntityGeom::Spline(_) | EntityGeom::Ellipse(_) => 1e-4,
        EntityGeom::Arc { r, .. } => (r * 1e-3).max(1e-4),
    };
    let last = geoms.len().saturating_sub(1);
    geoms.iter().enumerate().any(|(i, a)| {
        geoms.iter().enumerate().skip(i + 1).any(|(j, b)| {
            let joint = if j == i + 1 {
                Some(spans[i].at(1.0))
            } else {
                (closed && i == 0 && j == last).then(|| spans[j].at(1.0))
            };
            let blur = blur(a).max(blur(b));
            met(a, b)
                .into_iter()
                .any(|p| joint.is_none_or(|joint| joint.distance(p) > blur))
        })
    })
}

/// Whether two curves meet anywhere but at an end they share.
fn meet_apart(a: &EntityGeom, b: &EntityGeom) -> bool {
    let shared = |p: Point2D| {
        [a, b].iter().all(|g| {
            g.ends()
                .iter()
                .any(|(end, _)| end.distance(p) < POINT_TOLERANCE)
        })
    };
    met(a, b).into_iter().any(|p| !shared(p))
}

/// Where two curves cross and where one ends on the other.
fn met(a: &EntityGeom, b: &EntityGeom) -> Vec<Point2D> {
    let crossings = meetings(a, b).into_iter().map(|(p, _, _)| p);
    let touches = a
        .ends()
        .into_iter()
        .filter(|(end, _)| b.touch_param(*end).is_some())
        .chain(
            b.ends()
                .into_iter()
                .filter(|(end, _)| a.touch_param(*end).is_some()),
        )
        .map(|(end, _)| end);
    crossings.chain(touches).collect()
}

/// Orders the two crossings of full circles by the side of the line from `own` to `other` they lie on.
fn side_of(own: Point2D, other: Point2D, p: Point2D) -> f64 {
    let cross = (other.x - own.x).mul_add(p.y - own.y, -((other.y - own.y) * (p.x - own.x)));
    if cross > 0.0 {
        0.0
    } else {
        1.0
    }
}

/// Most points where curves of a sketch cross for its regions to be found while drawing it.
pub const REGION_CROSSING_LIMIT: usize = 1500;

/// Most points where curves of a sketch cross for a build to find its regions, about ten seconds of work.
pub const MAX_CROSSINGS: usize = 20_000;

/// Whether the curves of `sketch` cross at more than [`REGION_CROSSING_LIMIT`] points, ends two curves share left out.
#[must_use]
pub fn too_busy_for_regions(sketch: &Sketch) -> bool {
    crosses_more_than(sketch, REGION_CROSSING_LIMIT)
}

/// Whether the curves of `sketch` cross at more than `limit` points, ends two curves share left out.
fn crosses_more_than(sketch: &Sketch, limit: usize) -> bool {
    let geoms: Vec<(EntityGeom, Bounds)> = sketch
        .entities
        .iter()
        .filter(|(id, _)| !sketch.construction.contains(id))
        .filter_map(|(_, e)| entity_geom(sketch, e))
        .map(|g| {
            let bounds = g.bounds();
            (g, bounds)
        })
        .collect();
    let mut crossings = 0;
    for (i, (a, box_a)) in geoms.iter().enumerate() {
        for (b, box_b) in &geoms[i + 1..] {
            if box_a.apart(box_b, POINT_TOLERANCE) {
                continue;
            }
            let shared = |p: Point2D| {
                [a, b].iter().all(|g| {
                    g.ends()
                        .iter()
                        .any(|(end, _)| end.distance(p) < POINT_TOLERANCE)
                })
            };
            crossings += meetings(a, b)
                .into_iter()
                .filter(|(p, _, _)| !shared(*p))
                .count();
            if crossings > limit {
                return true;
            }
        }
    }
    false
}

/// [`profile_with_texts`] while `sketch` is not [`too_busy_for_regions`].
#[must_use]
pub fn shown_profile(
    sketch_id: Uuid,
    sketch: &Sketch,
    inputs: &dyn ProjectInputs,
) -> Option<Profile> {
    shown_profile_after(&Profile::default(), sketch_id, sketch, inputs)
}

/// [`shown_profile`] of a sketch that had the profile `last` before a change, the same but found
/// faster the fewer regions the change touched.
#[must_use]
pub fn shown_profile_after(
    last: &Profile,
    sketch_id: Uuid,
    sketch: &Sketch,
    inputs: &dyn ProjectInputs,
) -> Option<Profile> {
    (!too_busy_for_regions(sketch)).then(|| with_texts(last, sketch_id, sketch, inputs))
}

/// [`build_profile`] with the letters of the texts of `sketch`.
#[must_use]
pub fn profile_with_texts(sketch_id: Uuid, sketch: &Sketch, inputs: &dyn ProjectInputs) -> Profile {
    bounded_profile(sketch_id, sketch, inputs).unwrap_or_default()
}

/// [`profile_with_texts`], `None` for a sketch whose curves cross at more than [`MAX_CROSSINGS`] points.
pub(crate) fn bounded_profile(
    sketch_id: Uuid,
    sketch: &Sketch,
    inputs: &dyn ProjectInputs,
) -> Option<Profile> {
    (!crosses_more_than(sketch, MAX_CROSSINGS))
        .then(|| with_texts(&Profile::default(), sketch_id, sketch, inputs))
}

fn with_texts(
    last: &Profile,
    sketch_id: Uuid,
    sketch: &Sketch,
    inputs: &dyn ProjectInputs,
) -> Profile {
    let texts = sketch
        .entities
        .iter()
        .filter(|(id, entity)| {
            matches!(entity, SketchEntity::Text(_)) && !sketch.construction.contains(id)
        })
        .filter_map(|(id, _)| {
            Some(text_profile(
                sketch_id,
                *id,
                sketch.placed_text(*id, inputs)?,
            ))
        })
        .collect();
    Profile {
        texts,
        ..profile_after(last, sketch_id, sketch)
    }
}

/// Builds deterministic curve fragments and regions, coincident curve spans collapsing into one fragment. Leaves out the texts, and is empty for a sketch whose curves cross at more than [`MAX_CROSSINGS`] points.
#[must_use]
pub fn build_profile(sketch_id: Uuid, sketch: &Sketch) -> Profile {
    if crosses_more_than(sketch, MAX_CROSSINGS) {
        return Profile::default();
    }
    profile_after(&Profile::default(), sketch_id, sketch)
}

fn profile_after(last: &Profile, sketch_id: Uuid, sketch: &Sketch) -> Profile {
    let geoms: Vec<(Uuid, EntityGeom)> = sketch
        .entities
        .iter()
        .filter(|(id, _)| !sketch.construction.contains(id))
        .filter_map(|(id, e)| entity_geom(sketch, e).map(|g| (*id, g)))
        .collect();

    let fragments = cut_curves(sketch, &geoms, |crossing_points| {
        let interner = VertexInterner::new(sketch, crossing_points);
        move |p| interner.vertex(p)
    });

    Profile::of(sketch_id, fragments, &KnownProbes::new(last))
}

/// The named pieces of the curves `geoms`, `vertices` making from the points where they meet what gives the vertex at each end.
fn cut_curves<V: Fn(Point2D) -> ProfileVertex>(
    sketch: &Sketch,
    geoms: &[(Uuid, EntityGeom)],
    vertices: impl FnOnce(Vec<Point2D>) -> V,
) -> Vec<CurveFragment> {
    // Each split parameter with the entity cutting there, `None` for the entity's own ends.
    let circles = sketch.circles_of_arcs();
    let (mut split_params, crossing_points) = split_parameters(sketch, geoms, &circles);
    let splits: Vec<Vec<SplitPoint>> = (geoms.iter().zip(&mut split_params))
        .map(|((_, geom), params)| group_splits(geom, params))
        .collect();
    let missing = missing_cuts(sketch, geoms, &splits, &circles);
    let vertex = vertices(crossing_points);

    let mut fragments = Vec::new();
    for (idx, (entity_id, geom)) in geoms.iter().enumerate() {
        let unique = &splits[idx];
        let mut starts = if unique.is_empty() {
            vec![vec![FragmentStart::Own]]
        } else {
            let circle = circles.get(entity_id);
            // The whole circle had no end of its own and no other arcs beside it.
            fragment_starts(unique, &missing[idx], |cutter| match (circle, cutter) {
                (None, _) => 0,
                (_, None) => 1,
                (_, Some(by)) => 2 * u8::from(circles.get(&by) == circle),
            })
        };
        // A full circle cut at one point is still the whole circle, so it also keeps its uncut start.
        if let [only] = starts.as_mut_slice() {
            if geom.is_closed() && only[0] != FragmentStart::Own {
                only.push(FragmentStart::Own);
            }
        }
        let rounded = circles.get(entity_id).and_then(|_| {
            let other = sketch.rounded_with(*entity_id)?;
            Some(circles.get(&other).copied().unwrap_or(other))
        });
        let unique: Vec<f64> = unique.iter().map(|(p, _)| *p).collect();
        let spans = parameter_spans(geom, &unique);
        for ((p0, p1), starts) in spans.iter().zip(starts) {
            if p1 - p0 <= 1e-12 {
                continue;
            }
            let start_point = geom.point_at(*p0);
            let end_point = geom.point_at(p1.rem_euclid(if geom.is_closed() {
                geom.param_end()
            } else {
                f64::INFINITY
            }));
            let curve = span_curve(geom, *p0, *p1);
            fragments.push(CurveFragment {
                key: CurveFragmentKey {
                    entity: *entity_id,
                    start: starts[0],
                },
                starts,
                collapsed: Vec::new(),
                start: vertex(start_point),
                end: vertex(end_point),
                curve,
                of_circle: geom.is_full_circle(),
                rounded: rounded.filter(|_| *p0 == 0.0),
            });
        }
    }
    fragments.sort_by_key(|f| f.key);
    dedupe_coincident(fragments)
}

/// The sides and areas of the letters of `text`, which cut each other nowhere.
fn text_profile(sketch_id: Uuid, text: Uuid, placed: PlacedText) -> TextProfile {
    let mut profile = Profile::default();
    let mut boxes: Vec<[f64; 4]> = Vec::new();
    let own = |entity: Uuid| CurveFragmentKey {
        entity,
        start: FragmentStart::Own,
    };
    for area in placed.letters.into_iter().flat_map(|letter| letter.areas) {
        let mut loops: Vec<ProfileLoop> = Vec::new();
        let mut polygons: Vec<Vec<Point2D>> = Vec::new();
        let mut boundary: Vec<CurveFragmentKey> = Vec::new();
        for outline in area {
            let first = profile.fragments.len();
            let sides = outline.len();
            let corner = |side: usize| ProfileVertex {
                point: None,
                ordinal: u32::try_from(first + side % sides).unwrap_or(u32::MAX),
            };
            let mut fragments: Vec<(CurveFragmentKey, bool)> =
                outline.iter().map(|(side, _)| (own(*side), true)).collect();
            boundary.extend(fragments.iter().map(|(key, _)| *key));
            for (side, (id, shape)) in outline.into_iter().enumerate() {
                profile.fragments.push(CurveFragment {
                    key: own(id),
                    starts: vec![FragmentStart::Own],
                    start: corner(side),
                    end: corner(side + 1),
                    curve: match shape {
                        PlacedSide::Line(from, to) => FragmentCurve::Line { from, to },
                        PlacedSide::Curve(pieces) => FragmentCurve::Spline { pieces },
                    },
                    collapsed: Vec::new(),
                    of_circle: false,
                    rounded: None,
                });
            }
            // The outline of an area runs counterclockwise and that of a hole clockwise, also in a mirrored text.
            let placed = &profile.fragments[first..];
            let area: f64 = placed.iter().map(|side| directed_area(side, true)).sum();
            let forward = (area > 0.0) == loops.is_empty();
            if forward {
                polygons.push(
                    placed
                        .iter()
                        .flat_map(|side| polyline(side, true))
                        .collect(),
                );
            } else {
                fragments.reverse();
                for (_, forward) in &mut fragments {
                    *forward = false;
                }
                let back = placed.iter().rev();
                polygons.push(back.flat_map(|side| polyline(side, false)).collect());
            }
            loops.push(ProfileLoop { fragments });
        }
        let holes = loops.split_off(1);
        let outer = loops.remove(0);
        let Some(probe) = representative_point(&polygons[0], &polygons[1..]) else {
            continue;
        };
        boxes.push(box_around(&polygons[0]));
        boundary.sort_unstable();
        profile.regions.push(ProfileRegion {
            key: RegionKey {
                sketch: sketch_id,
                boundary,
                ordinal: 0,
            },
            outer,
            holes,
            probe,
            text: Some(text),
        });
    }
    TextProfile {
        text,
        letters: profile,
        boxes,
    }
}

/// The lowest and highest corner of a box around `points`.
fn box_around(points: &[Point2D]) -> [f64; 4] {
    let empty = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    points.iter().fold(empty, |[left, low, right, high], p| {
        [left.min(p.x), low.min(p.y), right.max(p.x), high.max(p.y)]
    })
}

/// The split points of a curve sorted along it, cuts at the same position merged.
fn group_splits(geom: &EntityGeom, params: &mut [Cut]) -> Vec<SplitPoint> {
    params.sort_by(|(a, _, _), (b, _, _)| a.total_cmp(b));
    let mut unique: Vec<SplitPoint> = Vec::new();
    for &(p, by, order) in params.iter() {
        let same = unique.iter_mut().find(|(q, _)| geom.same_place(p, *q));
        match same {
            Some((_, cutters)) => cutters.push((by, order)),
            None => unique.push((p, vec![(by, order)])),
        }
    }
    unique
}

/// The part of a curve between two parameters.
fn span_curve(geom: &EntityGeom, p0: f64, p1: f64) -> FragmentCurve {
    match *geom {
        EntityGeom::Spline(ref chain) => FragmentCurve::Spline {
            pieces: chain.part(p0, p1),
        },
        EntityGeom::Ellipse(ref part) => FragmentCurve::Ellipse(OvalPart {
            oval: part.oval,
            start: part.start + p0,
            sweep: p1 - p0,
        }),
        EntityGeom::Line { .. } => FragmentCurve::Line {
            from: geom.point_at(p0),
            to: geom.point_at(p1),
        },
        EntityGeom::Arc { c, r, start, .. } => FragmentCurve::Arc {
            center: c,
            radius: r,
            start: start + p0,
            end: start + p1,
        },
    }
}

/// One piece of an entity between its ends and the points other entities cut it at.
pub(crate) struct Piece {
    pub(crate) curve: FragmentCurve,
    /// Where it starts and ends in the parameter of the entity.
    pub(crate) span: (f64, f64),
    /// The entities cutting the entity at the start and at the end of the piece.
    pub(crate) cutters: [Vec<Uuid>; 2],
}

/// The pieces of `entity` split at its crossings with every other entity,
/// construction included, in order along it.
pub(crate) fn pieces(sketch: &Sketch, entity: Uuid) -> Vec<Piece> {
    let geoms: Vec<(Uuid, EntityGeom)> = sketch
        .entities
        .iter()
        .filter_map(|(id, e)| entity_geom(sketch, e).map(|g| (*id, g)))
        .collect();
    let Some(index) = geoms.iter().position(|(id, _)| *id == entity) else {
        return Vec::new();
    };
    let geom = geoms[index].1.clone();
    let (mut split_params, _) = split_parameters(sketch, &geoms, &HashMap::new());
    let unique = group_splits(&geom, &mut split_params[index]);
    let cutters = |i: usize| -> Vec<Uuid> {
        unique
            .get(i % unique.len().max(1))
            .map_or_default(|(_, cuts)| cuts.iter().filter_map(|(by, _)| *by).collect())
    };
    let params: Vec<f64> = unique.iter().map(|(p, _)| *p).collect();
    parameter_spans(&geom, &params)
        .into_iter()
        .enumerate()
        .filter(|(_, (p0, p1))| p1 - p0 > 1e-12)
        .map(|(i, (p0, p1))| Piece {
            curve: span_curve(&geom, p0, p1),
            span: (p0, p1),
            cutters: [cutters(i), cutters(i + 1)],
        })
        .collect()
}

/// Curve spans that are found by a coincident one.
#[derive(Default)]
struct Spans {
    samples: Vec<CurveSamples>,
    /// Coincident curves share their midpoint, so only spans in the cells around it can match.
    /// Places too far out for a cell of their own share the last one.
    cells: HashMap<(i64, i64), Vec<usize>>,
}

impl Spans {
    fn cell((_, _, middle): CurveSamples) -> (i64, i64) {
        #[allow(clippy::cast_possible_truncation)]
        let along = |v: f64| (v / POINT_TOLERANCE).floor() as i64;
        (along(middle.x), along(middle.y))
    }

    /// The index of the first span coincident with `samples`.
    fn find(&self, samples: CurveSamples) -> Option<usize> {
        let (x, y) = Self::cell(samples);
        (x.saturating_sub(1)..=x.saturating_add(1))
            .flat_map(|x| (y.saturating_sub(1)..=y.saturating_add(1)).map(move |y| (x, y)))
            .filter_map(|cell| self.cells.get(&cell))
            .flatten()
            .copied()
            .find(|&i| coincident_samples(self.samples[i], samples))
    }

    fn push(&mut self, samples: CurveSamples) {
        let cell = self.cells.entry(Self::cell(samples)).or_default();
        cell.push(self.samples.len());
        self.samples.push(samples);
    }
}

/// Coincident spans from different entities become one shared fragment,
/// so adjacent regions meet on it instead of stacking duplicate walls.
fn dedupe_coincident(fragments: Vec<CurveFragment>) -> Vec<CurveFragment> {
    let mut kept: Vec<CurveFragment> = Vec::new();
    let mut spans = Spans::default();
    for fragment in fragments {
        let samples = curve_samples(&fragment.curve);
        if let Some(i) = spans.find(samples) {
            let entity = fragment.key.entity;
            let keys = fragment.starts.into_iter();
            let keys = keys.map(|start| CurveFragmentKey { entity, start });
            kept[i].collapsed.extend(keys);
        } else {
            spans.push(samples);
            kept.push(fragment);
        }
    }
    kept
}

type CurveSamples = (Point2D, Point2D, Point2D);

/// Start, end, and midpoint of a fragment curve, its geometric fingerprint.
fn curve_samples(curve: &FragmentCurve) -> CurveSamples {
    match curve {
        FragmentCurve::Spline { pieces } => {
            let ends = |p: &Cubic| (p.control[0], p.control[3]);
            let (first, last) = (ends(&pieces[0]), ends(&pieces[pieces.len() - 1]));
            // The middle of the parameter is the same place whichever way the curve runs.
            let mut left = pieces.iter().map(|p| p.span).sum::<f64>() / 2.0;
            let middle = pieces
                .iter()
                .find_map(|p| {
                    if left <= p.span {
                        return Some(p.at(left / p.span));
                    }
                    left -= p.span;
                    None
                })
                .unwrap_or(last.1);
            (first.0, last.1, middle)
        }
        FragmentCurve::Ellipse(part) => {
            (part.at(0.0), part.at(part.sweep), part.at(part.sweep / 2.0))
        }
        FragmentCurve::Line { from, to } => (
            *from,
            *to,
            Point2D::new(f64::midpoint(from.x, to.x), f64::midpoint(from.y, to.y)),
        ),
        FragmentCurve::Arc {
            center,
            radius,
            start,
            end,
        } => {
            let at = |angle: f64| {
                Point2D::new(
                    radius.mul_add(angle.cos(), center.x),
                    radius.mul_add(angle.sin(), center.y),
                )
            };
            (at(*start), at(*end), at(f64::midpoint(*start, *end)))
        }
    }
}

/// Whether two fragment curves trace the same span, in either direction.
fn coincident_samples((a0, a1, am): CurveSamples, (b0, b1, bm): CurveSamples) -> bool {
    if am.distance(bm) >= POINT_TOLERANCE {
        return false;
    }
    (a0.distance(b0) < POINT_TOLERANCE && a1.distance(b1) < POINT_TOLERANCE)
        || (a0.distance(b1) < POINT_TOLERANCE && a1.distance(b0) < POINT_TOLERANCE)
}

impl Profile {
    fn of(sketch_id: Uuid, fragments: Vec<CurveFragment>, known: &KnownProbes) -> Self {
        let (regions, too_large) = assemble_regions(sketch_id, &fragments, known);
        Self {
            fragments,
            regions,
            too_large,
            texts: Vec::new(),
        }
    }

    /// How far the curves around `region` go from the origin at most.
    pub(crate) fn reach(&self, region: &ProfileRegion) -> f64 {
        region
            .outer
            .fragments
            .iter()
            .filter_map(|(key, _)| find_fragment(self, *key))
            .map(|fragment| match &fragment.curve {
                FragmentCurve::Line { from, to } => from
                    .distance(Point2D::default())
                    .max(to.distance(Point2D::default())),
                FragmentCurve::Arc { center, radius, .. } => {
                    center.distance(Point2D::default()) + radius
                }
                // A curve stays within its control points.
                FragmentCurve::Spline { pieces } => pieces
                    .iter()
                    .flat_map(|piece| piece.control)
                    .map(|control| control.distance(Point2D::default()))
                    .fold(0.0, f64::max),
                FragmentCurve::Ellipse(part) => {
                    let [a, b] = part.oval.radii();
                    part.oval.center.distance(Point2D::default()) + a.max(b)
                }
            })
            .fold(0.0, f64::max)
    }

    /// Piece `key` of a curve or letter.
    #[must_use]
    pub fn fragment(&self, key: &CurveFragmentKey) -> Option<&CurveFragment> {
        std::iter::once(self)
            .chain(self.texts.iter().map(|text| &text.letters))
            .flat_map(|part| &part.fragments)
            .find(|fragment| fragment.key == *key)
    }

    /// The regions of the curves and then of the letters of each text.
    pub fn all_regions(&self) -> impl Iterator<Item = &ProfileRegion> {
        self.regions
            .iter()
            .chain(self.texts.iter().flat_map(|text| &text.letters.regions))
    }

    /// Where the curves end without another going on there, `None` once anything is enclosed or
    /// while there are no curves.
    #[must_use]
    pub fn loose_ends(&self) -> Option<LooseEnds> {
        if self.too_large || self.all_regions().next().is_some() {
            return None;
        }
        let mut met: HashMap<ProfileVertex, (usize, Point2D)> = HashMap::new();
        for fragment in &self.fragments {
            let (start, end) = fragment.curve.ends();
            for (vertex, at) in [(fragment.start, start), (fragment.end, end)] {
                met.entry(vertex).or_insert((0, at)).0 += 1;
            }
        }
        let mut loose: Vec<(ProfileVertex, Point2D)> = met
            .iter()
            .filter(|(_, (curves, _))| *curves == 1)
            .map(|(vertex, (_, at))| (*vertex, *at))
            .collect();
        loose.sort_by_key(|(vertex, _)| *vertex);
        let ends: Vec<Point2D> = loose.into_iter().map(|(_, at)| at).collect();
        if ends.is_empty() {
            return None;
        }
        let curves: HashSet<Uuid> = self.fragments.iter().map(|f| f.key.entity).collect();
        let nearly_meet = || {
            let points: Vec<Point2D> = self
                .fragments
                .iter()
                .flat_map(|fragment| fragment.curve.points(16))
                .collect();
            let [left, low, right, high] = box_around(&points);
            let near = NEARLY_CLOSED * (right - left).hypot(high - low);
            ends.iter()
                .enumerate()
                .any(|(i, a)| ends[i + 1..].iter().any(|b| a.distance(*b) < near))
        };
        Some(LooseEnds {
            meant_closed: curves.len() >= 3 || nearly_meet(),
            ends,
        })
    }

    /// The pick of `region` at `probe`, of the whole text for a letter.
    #[must_use]
    pub fn pick(&self, region: &ProfileRegion, probe: Point2D) -> RegionRef {
        let text = region
            .text
            .and_then(|text| self.texts.iter().find(|t| t.text == text));
        let (key, probe) = text.map_or_else(
            || (region.key.clone(), probe),
            |text| {
                let first = text.letters.regions.first();
                (
                    RegionKey::of_text(region.key.sketch, text.text),
                    first.map_or(probe, |r| r.probe),
                )
            },
        );
        let bounds = |k: &CurveFragmentKey| key.boundary.iter().any(|own| own.entity == k.entity);
        let whole_sketch = region.text.is_none()
            && (self.regions.iter()).all(|r| r.key.boundary.iter().all(bounds));
        RegionRef {
            whole_sketch,
            ..RegionRef::new(key, probe)
        }
    }

    /// Whether all of letter `letter` lies in one of the regions `areas`.
    pub(crate) fn holds_letter(&self, areas: &[RegionKey], letter: &RegionKey) -> bool {
        let Some((text, region)) = self.texts.iter().find_map(|text| {
            let region = text.letters.regions.iter().find(|r| r.key == *letter)?;
            Some((&text.letters, region))
        }) else {
            return false;
        };
        let loops = |profile: &Self, region: &ProfileRegion| -> Vec<Vec<Point2D>> {
            std::iter::once(&region.outer)
                .chain(&region.holes)
                .map(|l| region_loop_polygon(profile, l))
                .collect()
        };
        let sides = loops(text, region);
        self.regions
            .iter()
            .filter(|area| areas.contains(&area.key))
            .any(|area| {
                let borders = loops(self, area);
                // A slot that crosses a stem, or a hole within the letter, leaves its corners on the area.
                let crossed = borders.iter().flat_map(|l| polygon_edges(l)).any(|border| {
                    sides
                        .iter()
                        .flat_map(|l| polygon_edges(l))
                        .any(|side| segments_cross(border, side))
                });
                let mut holes = borders[1..].iter().filter_map(|hole| hole.first());
                !crossed
                    && sides[0].iter().all(|p| region_contains(self, area, *p))
                    && !holes.any(|p| region_contains(text, region, *p))
            })
    }

    /// The current regions a stored region pick covers, all pieces when a curve split it.
    #[must_use]
    pub fn covered_by(&self, r: &RegionRef) -> Vec<&ProfileRegion> {
        if let Some(text) = r.key.text() {
            return self
                .texts
                .iter()
                .filter(|t| t.text == text)
                .flat_map(|t| &t.letters.regions)
                .collect();
        }
        if let Some(exact) = self.regions.iter().find(|reg| reg.key == r.key) {
            return vec![exact];
        }
        if r.must_keep_half {
            let same = |reg: &&ProfileRegion| self.same_outline(&r.key, &reg.key);
            return RegionWalls::new(self, &r.boundary, |_| true)
                .picked(r.probe)
                .map(|side| side.regions)
                .or_else(|| Some(vec![self.regions.iter().find(same)?]))
                .or_else(|| self.between_renumbered_cuts(r))
                .unwrap_or_default();
        }
        // The piece at the start of an arc trimmed from a circle goes by the curve cutting there, the whole circle went by its own start.
        let by_own_start = |reg: &ProfileRegion, k: &CurveFragmentKey| {
            let own = |key: &CurveFragmentKey| {
                key.entity == k.entity
                    && find_fragment(self, *key).is_some_and(|f| !f.of_circle && f.is_named(k))
            };
            k.start == FragmentStart::Own && reg.key.boundary.iter().any(own)
        };
        let kept = |reg: &ProfileRegion| {
            let bounds =
                |k: &&CurveFragmentKey| reg.key.boundary.contains(k) || by_own_start(reg, k);
            r.boundary.iter().filter(bounds).count()
        };
        let keeps_half = |reg: &ProfileRegion| 2 * kept(reg) >= r.boundary.len();
        // A probe moved out of its region by changed geometry lands where few of the stored walls are.
        let start = match self.area_containing(r.probe) {
            Some(region) if keeps_half(region) => Some(region),
            probed => {
                let most = self.regions.iter().rev().max_by_key(|reg| kept(reg));
                most.filter(|reg| kept(reg) > 0 && keeps_half(reg))
                    .or(probed)
            }
        };
        let Some(start) = start else {
            return Vec::new();
        };
        let walls: Vec<Uuid> = r.boundary.iter().map(|k| k.entity).collect();
        let mut covered = vec![start];
        let mut next = 0;
        while let Some(region) = covered.get(next).copied() {
            next += 1;
            for other in &self.regions {
                let across = region
                    .key
                    .boundary
                    .iter()
                    .any(|k| !walls.contains(&k.entity) && other.key.boundary.contains(k));
                if across && covered.iter().all(|c| c.key != other.key) {
                    covered.push(other);
                }
            }
        }
        // A wall gone means the start region absorbed a neighbor, whose other walls must hold.
        let split = walls.iter().all(|wall| {
            covered
                .iter()
                .any(|c| c.key.boundary.iter().any(|k| k.entity == *wall))
        });
        if split {
            covered
        } else {
            vec![start]
        }
    }

    /// The regions a new pick covers without the copies a pattern no longer makes, which don't count against it as long as its other walls enclose them.
    fn around_removed_copies(&self, sketch: &Sketch, r: &RegionRef) -> Option<Vec<&ProfileRegion>> {
        let removed = |k: &CurveFragmentKey| sketch.removed_copy_of(k.entity).is_some();
        if !r.must_keep_half || !r.boundary.iter().any(removed) {
            return None;
        }
        let made: Vec<_> = r.boundary.iter().filter(|k| !removed(k)).copied().collect();
        // A piece starting at such a copy is one only because of it.
        let counts = |k: &CurveFragmentKey| !matches!(k.start, FragmentStart::Cut { by, .. } if sketch.removed_copy_of(by).is_some());
        let walls = RegionWalls::new(self, &made, counts);
        walls.enclosing(r.probe).map(|side| side.regions)
    }

    /// The region that took the place of `r` when all of its sketch was drawn again: the only one left, around its point.
    pub(crate) fn drawn_again(&self, r: &RegionRef) -> Option<&ProfileRegion> {
        let [only] = self.regions.as_slice() else {
            return None;
        };
        let gone = |k: &CurveFragmentKey| self.pieces(k.entity).next().is_none();
        (r.whole_sketch && r.boundary.iter().all(gone) && region_contains(self, only, r.probe))
            .then_some(only)
    }

    /// The regions at the point of a new pick with a closed spline whose cuts got new numbers, as long as its curves and no others enclose them.
    fn between_renumbered_cuts(&self, r: &RegionRef) -> Option<Vec<&ProfileRegion>> {
        let renumbered = |key: &CurveFragmentKey| {
            let FragmentStart::Cut { by, nth } = key.start else {
                return false;
            };
            let numbered = |start: &FragmentStart| matches!(*start, FragmentStart::Cut { by: cutter, nth } if cutter == by && nth >= WAY);
            let now = || {
                self.pieces(key.entity)
                    .any(|f| f.starts.iter().any(numbered))
            };
            (nth >= WAY || now()) && !self.fragments.iter().any(|f| self.stands_for(f, key))
        };
        if !r.boundary.iter().any(renumbered) {
            return None;
        }
        let walls = RegionWalls::new(self, &r.boundary, |_| true);
        walls.enclosed_at(r.probe).map(|side| side.regions)
    }

    fn pieces(&self, entity: Uuid) -> impl Iterator<Item = &CurveFragment> {
        self.fragments
            .iter()
            .filter(move |f| f.key.entity == entity)
    }

    /// Whether a region with the stored `boundary` held the whole circle `entity`.
    fn held_whole_circle(&self, boundary: &[CurveFragmentKey], entity: Uuid) -> bool {
        // A key names the smallest curve cutting where it starts, so starts cut only by curves above every other wall show the region held the whole circle.
        self.pieces(entity).any(|f| f.of_circle)
            && boundary
                .iter()
                .filter(|s| s.entity == entity)
                .all(|s| match s.start {
                    FragmentStart::Own => true,
                    FragmentStart::Cut { by, .. } => {
                        boundary.iter().all(|w| w.entity == entity || w.entity < by)
                    }
                })
    }

    /// The current regions `r` picks in `sketch`, [`RegionLookup::pick`] for a single pick.
    #[must_use]
    pub fn picked_by(&self, sketch: &Sketch, r: &RegionRef) -> Option<Vec<&ProfileRegion>> {
        Some(RegionLookup::new(self, sketch).pick(r)?.regions)
    }

    /// The region bounded by the stored pick's fragments, a stored first piece of a curve also counting as a fragment of another curve that runs along it.
    #[must_use]
    pub fn traced_region(&self, sketch: &Sketch, r: &RegionRef) -> Option<&ProfileRegion> {
        let stored = &r.key.boundary;
        self.regions.iter().find(|region| {
            let boundary = &region.key.boundary;
            boundary.len() == stored.len()
                && stored.iter().all(|key| {
                    boundary.contains(key)
                        || key.start == FragmentStart::Own
                            && boundary.iter().any(|other| {
                                !stored.contains(other)
                                    && self.tracing(sketch, other).contains(&key.entity)
                            })
                })
        })
    }

    /// The walls a stored `boundary` names, each with the fragments standing for it now. Its pieces along lines lying on each other are one wall, since rounding decides how often those cut each other.
    fn standing_walls(
        &self,
        boundary: &[CurveFragmentKey],
    ) -> BTreeMap<CurveFragmentKey, Vec<CurveFragmentKey>> {
        let mut walls: BTreeMap<CurveFragmentKey, Vec<CurveFragmentKey>> = BTreeMap::new();
        for key in boundary {
            let line = self.lying_on(key.entity);
            let first = boundary.iter().find(|k| line.contains(&k.entity));
            let wall = first.filter(|_| line.len() > 1).unwrap_or(key);
            let stand = self.fragments.iter().filter(|f| self.stands_for(f, key));
            let stand = stand.map(|f| f.key);
            walls.entry(*wall).or_default().extend(stand);
        }
        walls
    }

    /// `entity` and the lines on it, directly or by another one.
    fn lying_on(&self, entity: Uuid) -> Vec<Uuid> {
        let mut line = vec![entity];
        let mut next = 0;
        while let Some(entity) = line.get(next).copied() {
            next += 1;
            let shared = self.fragments.iter().filter(|f| {
                !f.collapsed.is_empty()
                    && matches!(f.curve, FragmentCurve::Line { .. })
                    && f.runs_along(entity)
            });
            for key in shared.flat_map(|f| f.collapsed.iter().chain([&f.key])) {
                if !line.contains(&key.entity) {
                    line.push(key.entity);
                }
            }
        }
        line
    }

    /// Whether `fragment` is the piece a stored key names, or lies on its line when rounding placed the cut the key names.
    fn stands_for(&self, fragment: &CurveFragment, key: &CurveFragmentKey) -> bool {
        let line = |entity: Uuid| {
            self.fragments
                .iter()
                .filter(|f| f.runs_along(entity))
                .all(|f| matches!(f.curve, FragmentCurve::Line { .. }))
        };
        // Rounding decides whether two lines lying on each other also cross on the way, so such a cut comes and goes and counts the others anew.
        let slipped = || {
            matches!(key.start, FragmentStart::Cut { by, .. }
                if line(key.entity) && line(by) && self.fragments.iter().any(|f| f.runs_along(key.entity) && f.runs_along(by)))
        };
        // The corner that named the first piece of a trimmed circle is gone once it is rounded.
        let rounded = || {
            fragment.key.entity == key.entity
                && matches!(key.start, FragmentStart::Cut { by, .. } if fragment.rounded == Some(by))
                && !self.fragments.iter().any(|f| f.is_named(key))
        };
        fragment.is_named(key) || fragment.runs_along(key.entity) && slipped() || rounded()
    }

    /// Whether `now` has the outline of `stored`, cut at more points or with pieces named by another curve crossing where they start, such as where another curve touches it, or by another curve lying on them.
    pub(crate) fn same_outline(&self, stored: &RegionKey, now: &RegionKey) -> bool {
        let outline = || {
            self.fragments
                .iter()
                .filter(|f| now.boundary.contains(&f.key))
        };
        stored.boundary.iter().all(|k| {
            outline().any(|f| self.stands_for(f, k))
                || self.held_whole_circle(&stored.boundary, k.entity)
                    && self.pieces(k.entity).all(|f| now.boundary.contains(&f.key))
        }) && outline().all(|f| stored.boundary.iter().any(|s| f.runs_along(s.entity)))
    }

    /// The other entities whose curves run along fragment `key`, the ones its coincident spans collapsed into it.
    #[must_use]
    pub fn tracing(&self, sketch: &Sketch, key: &CurveFragmentKey) -> Vec<Uuid> {
        let Some(fragment) = self.fragments.iter().find(|f| f.key == *key) else {
            return Vec::new();
        };
        let samples: [Point2D; 3] = curve_samples(&fragment.curve).into();
        sketch
            .entities
            .iter()
            .filter(|(id, _)| *id != key.entity && !sketch.construction.contains(id))
            .filter(|(_, entity)| {
                entity_geom(sketch, entity)
                    .is_some_and(|geom| samples.iter().all(|p| geom.touch_param(*p).is_some()))
            })
            .map(|(id, _)| *id)
            .collect()
    }

    /// The regions inside an even number of hole loops, the profiles a tool picks by default so holes stay open and islands in them fill.
    #[must_use]
    pub fn filled_regions(&self) -> Vec<&ProfileRegion> {
        let holes: Vec<Vec<Point2D>> = self
            .regions
            .iter()
            .flat_map(|region| &region.holes)
            .map(|hole| region_loop_polygon(self, hole))
            .collect();
        self.regions
            .iter()
            .filter(|region| {
                holes
                    .iter()
                    .filter(|hole| point_in_polygon(hole, region.probe))
                    .count()
                    % 2
                    == 0
            })
            .collect()
    }

    /// [`Profile::filled_regions`] of `sketch` with each Offset copy drawing a wall beside its source.
    ///
    /// Each region is judged by its probe: inside an outward copy of an outline and outside that
    /// outline it is filled when it lies inside an even number of the other loops of the curves
    /// without such copies, elsewhere when those curves fill it, and never inside an inward copy of
    /// an outline. An outline is a source loop those curves fill just inside. Copies of an open chain
    /// have no outline to stand beside, so they bound regions like any other curve.
    #[must_use]
    pub fn offset_filled_regions(&self, sketch: &Sketch) -> Vec<&ProfileRegion> {
        let offsets: Vec<(Uuid, &[Uuid])> = sketch
            .patterns
            .iter()
            .filter(|(_, pattern)| matches!(pattern.kind, PatternKind::Offset { .. }))
            .map(|(id, pattern)| (*id, pattern.sources.as_slice()))
            .collect();
        if offsets.is_empty() {
            return self.filled_regions();
        }
        let copy_of = |entity: Uuid| sketch.pattern_copy(entity);
        let source_loops: Vec<Vec<(Vec<Uuid>, Vec<Point2D>)>> = offsets
            .iter()
            .map(|(_, sources)| {
                self.keeping(|fragment| sources.contains(&fragment.key.entity))
                    .closed_loops()
            })
            .collect();
        let copies_a_loop = |entity: Uuid| {
            copy_of(entity).is_some_and(|copy| {
                offsets.iter().zip(&source_loops).any(|((id, _), loops)| {
                    *id == copy.pattern && loops.iter().any(|(of, _)| of.contains(&copy.source))
                })
            })
        };
        let without_offsets = self.keeping(|fragment| !copies_a_loop(fragment.key.entity));
        let filled_without = without_offsets.filled_regions();
        let fills = |p: Point2D| {
            without_offsets
                .region_containing(p)
                .is_some_and(|region| filled_without.iter().any(|f| f.key == region.key))
        };
        let loops = without_offsets.closed_loops();
        let mut walls: Vec<Wall> = Vec::new();
        for ((id, _), source_loops) in offsets.iter().zip(&source_loops) {
            let copies = self.keeping(|fragment| {
                copy_of(fragment.key.entity).is_some_and(|copy| copy.pattern == *id)
            });
            for (entities, copy) in copies.closed_loops() {
                let mut from: Vec<Uuid> = entities
                    .iter()
                    .filter_map(|entity| copy_of(*entity).map(|copy| copy.source))
                    .collect();
                from.sort_unstable();
                from.dedup();
                let Some((_, source)) = source_loops.iter().find(|(e, _)| *e == from) else {
                    continue;
                };
                if outline(source, fills) {
                    let outward = polygon_area(&copy).abs() > polygon_area(source).abs();
                    let holes = loops
                        .iter()
                        .map(|(_, polygon)| polygon)
                        .filter(|polygon| !source.iter().all(|v| point_in_polygon(polygon, *v)))
                        .cloned()
                        .collect();
                    walls.push(Wall {
                        copy,
                        source: source.clone(),
                        outward,
                        holes,
                    });
                }
            }
        }
        self.regions
            .iter()
            .filter(|region| {
                let p = region.probe;
                let mut rings = walls.iter().filter(|wall| {
                    wall.outward
                        && point_in_polygon(&wall.copy, p)
                        && !point_in_polygon(&wall.source, p)
                });
                let ring = rings.next().map(|wall| {
                    wall.holes
                        .iter()
                        .filter(|hole| point_in_polygon(hole, p))
                        .count()
                        % 2
                        == 0
                });
                let cut = walls
                    .iter()
                    .any(|wall| !wall.outward && point_in_polygon(&wall.copy, p));
                ring.unwrap_or_else(|| fills(p)) && !cut
            })
            .collect()
    }

    /// The profile of the fragments `keep` holds.
    fn keeping(&self, keep: impl Fn(&CurveFragment) -> bool) -> Self {
        let fragments: Vec<CurveFragment> =
            self.fragments.iter().filter(|f| keep(f)).cloned().collect();
        Self::of(Uuid::nil(), fragments, &KnownProbes::default())
    }

    /// Each closed loop with the sorted entities it runs along.
    fn closed_loops(&self) -> Vec<(Vec<Uuid>, Vec<Point2D>)> {
        self.regions
            .iter()
            .map(|region| {
                let mut entities: Vec<Uuid> = region
                    .outer
                    .fragments
                    .iter()
                    .map(|(key, _)| key.entity)
                    .collect();
                entities.sort_unstable();
                entities.dedup();
                (entities, region_loop_polygon(self, &region.outer))
            })
            .collect()
    }

    /// The regions of `sketch` lying in a filled region of its drawn curves, or every filled region when those close none, or the letters of its texts when no curve closes any.
    ///
    /// A projected piece counts as drawn when both its ends are ends of drawn curves, so it closes them, and when an Offset copies it, so its copy draws a wall beside it.
    /// Both read Offset copies as [`Profile::offset_filled_regions`] does.
    #[must_use]
    pub fn drawn_filled_regions(&self, sketch: &Sketch) -> Vec<&ProfileRegion> {
        if self.regions.is_empty() {
            return self.all_regions().collect();
        }
        let offset = |id: Uuid| {
            sketch.patterns.iter().any(|(_, pattern)| {
                matches!(pattern.kind, PatternKind::Offset { .. }) && pattern.sources.contains(&id)
            })
        };
        let drawn = |id: Uuid| {
            !sketch.construction.contains(&id) && (!sketch.is_projected(id) || offset(id))
        };
        let ends: Vec<Point2D> = sketch
            .entities
            .iter()
            .filter(|(id, _)| drawn(*id))
            .filter_map(|(_, entity)| entity_geom(sketch, entity))
            .filter(|geom| !geom.is_closed())
            .flat_map(|geom| [geom.point_at(0.0), geom.point_at(geom.param_end())])
            .collect();
        let drawn_end = |p: Point2D| ends.iter().any(|end| end.distance(p) < POINT_TOLERANCE);
        let fragments: Vec<CurveFragment> = self
            .fragments
            .iter()
            .filter(|fragment| {
                let (start, end) = fragment.curve.ends();
                drawn(fragment.key.entity)
                    || self.tracing(sketch, &fragment.key).into_iter().any(drawn)
                    || (drawn_end(start) && drawn_end(end))
            })
            .cloned()
            .collect();
        let drawn_profile = Self::of(Uuid::nil(), fragments, &KnownProbes::default());
        let drawn_filled = drawn_profile.offset_filled_regions(sketch);
        if drawn_filled.is_empty() {
            return self.offset_filled_regions(sketch);
        }
        self.regions
            .iter()
            .filter(|region| {
                drawn_filled
                    .iter()
                    .any(|filled| region_contains(&drawn_profile, filled, region.probe))
            })
            .collect()
    }

    /// The smallest region of the curves containing the point, `None` when the point lies in no enclosed area.
    #[must_use]
    pub fn area_containing(&self, p: Point2D) -> Option<&ProfileRegion> {
        smallest_containing(self.regions.iter().map(|region| (self, region)), p)
    }

    /// The smallest region or letter containing the point, which a click there picks.
    #[must_use]
    pub fn region_containing(&self, p: Point2D) -> Option<&ProfileRegion> {
        let areas = self.regions.iter().map(|region| (self, region));
        let letters = self.texts.iter().flat_map(|text| {
            let boxed = text.letters.regions.iter().zip(&text.boxes);
            boxed
                .filter(|(_, [left, low, right, high])| {
                    (*left..=*right).contains(&p.x) && (*low..=*high).contains(&p.y)
                })
                .map(|(region, _)| (&text.letters, region))
        });
        smallest_containing(areas.chain(letters), p)
    }
}

/// The smallest of the regions containing `p`, each with the profile it is of.
fn smallest_containing<'a>(
    regions: impl Iterator<Item = (&'a Profile, &'a ProfileRegion)>,
    p: Point2D,
) -> Option<&'a ProfileRegion> {
    let mut best: Option<(&ProfileRegion, f64)> = None;
    for (part, region) in regions {
        if !region_contains(part, region, p) {
            continue;
        }
        let area = loop_area(part, &region.outer).abs();
        if best.is_none_or(|(_, a)| area < a) {
            best = Some((region, area));
        }
    }
    best.map(|(region, _)| region)
}

/// Whether two straight lines cross away from their ends.
fn segments_cross((a, b): (Point2D, Point2D), (c, d): (Point2D, Point2D)) -> bool {
    let side =
        |a: Point2D, b: Point2D, p: Point2D| cross((b.x - a.x, b.y - a.y), (p.x - a.x, p.y - a.y));
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

/// Union of the selected regions: fragments bounding two selected regions
/// are interior seams and drop out, and the remaining boundary
/// re-assembles. Assembled areas lying outside the selection (possible
/// when selected regions are disjoint) are discarded.
pub(crate) fn merge_profile_regions(
    sketch_id: Uuid,
    profile: &Profile,
    selected: &[&ProfileRegion],
) -> Vec<ProfileRegion> {
    let mut counts: std::collections::HashMap<CurveFragmentKey, usize> =
        std::collections::HashMap::new();
    for region in selected {
        let loops = std::iter::once(&region.outer).chain(region.holes.iter());
        for (key, _) in loops.flat_map(|l| l.fragments.iter()) {
            *counts.entry(*key).or_default() += 1;
        }
    }
    let boundary: Vec<CurveFragment> = profile
        .fragments
        .iter()
        .filter(|f| counts.get(&f.key) == Some(&1))
        .cloned()
        .collect();
    let merged = assemble_regions(sketch_id, &boundary, &KnownProbes::default()).0;
    merged
        .into_iter()
        .filter(|m| {
            selected
                .iter()
                .any(|s| region_contains(profile, s, m.probe))
        })
        .collect()
}

/// A fragment traversed in one direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HalfEdge {
    fragment: usize,
    forward: bool,
}

const fn fragment_endpoints(f: &CurveFragment) -> (ProfileVertex, ProfileVertex) {
    (f.start, f.end)
}

const fn half_edge_origin(fragments: &[CurveFragment], h: HalfEdge) -> ProfileVertex {
    let (s, e) = fragment_endpoints(&fragments[h.fragment]);
    if h.forward {
        s
    } else {
        e
    }
}

const fn half_edge_target(fragments: &[CurveFragment], h: HalfEdge) -> ProfileVertex {
    let (s, e) = fragment_endpoints(&fragments[h.fragment]);
    if h.forward {
        e
    } else {
        s
    }
}

/// Departure direction: angle from the origin toward the point a fixed arc
/// length along the curve, so arcs tangent there sort by curvature.
/// Deterministic tie-breaking comes from the fragment order.
fn departure_angle(fragments: &[CurveFragment], h: HalfEdge) -> f64 {
    let fragment = &fragments[h.fragment];
    match &fragment.curve {
        FragmentCurve::Line { from, to } => {
            let (a, b) = if h.forward { (from, to) } else { (to, from) };
            (b.y - a.y).atan2(b.x - a.x)
        }
        FragmentCurve::Spline { pieces } => {
            let piece = if h.forward {
                pieces[0]
            } else {
                pieces[pieces.len() - 1].reversed()
            };
            let speed = piece.first(0.0).distance(Point2D::default());
            let (a, b) = (piece.at(0.0), piece.at((1e-4 / speed.max(1e-4)).min(0.5)));
            (b.y - a.y).atan2(b.x - a.x)
        }
        FragmentCurve::Ellipse(part) => {
            let (from, way) = if h.forward {
                (0.0, 1.0)
            } else {
                (part.sweep, -1.0)
            };
            let speed = part
                .oval
                .direction(part.start + from)
                .distance(Point2D::default());
            let step = (1e-4 / speed.max(1e-3)).min(part.sweep / 2.0);
            let (a, b) = (part.at(from), part.at(from + step.copysign(way)));
            (b.y - a.y).atan2(b.x - a.x)
        }
        FragmentCurve::Arc {
            center,
            radius,
            start,
            end,
        } => {
            let delta = 1e-4 / radius.max(1e-3);
            let (origin_angle, sample_angle) = if h.forward {
                (*start, start + delta)
            } else {
                (*end, end - delta)
            };
            let at = |angle: f64| {
                Point2D::new(
                    radius.mul_add(angle.cos(), center.x),
                    radius.mul_add(angle.sin(), center.y),
                )
            };
            let a = at(origin_angle);
            let b = at(sample_angle);
            (b.y - a.y).atan2(b.x - a.x)
        }
    }
}

/// Signed area contribution of one directed fragment (Green's theorem).
fn directed_area(fragment: &CurveFragment, forward: bool) -> f64 {
    let raw = match &fragment.curve {
        FragmentCurve::Spline { pieces } => pieces.iter().map(Cubic::area).sum(),
        FragmentCurve::Ellipse(part) => part.area(),
        FragmentCurve::Line { from, to } => cross((from.x, from.y), (to.x, to.y)) / 2.0,
        FragmentCurve::Arc {
            center,
            radius,
            start,
            end,
        } => {
            let sweep = end - start;
            0.5 * (radius * radius).mul_add(
                sweep,
                radius
                    * center.x.mul_add(
                        end.sin() - start.sin(),
                        -(center.y * (end.cos() - start.cos())),
                    ),
            )
        }
    };
    if forward {
        raw
    } else {
        -raw
    }
}

/// Polyline approximation of one directed fragment, excluding the end point.
fn polyline(fragment: &CurveFragment, forward: bool) -> Vec<Point2D> {
    match &fragment.curve {
        FragmentCurve::Spline { .. } | FragmentCurve::Ellipse(_) => {
            let mut points = fragment.curve.points(256);
            if !forward {
                points.reverse();
            }
            points.pop();
            points
        }
        FragmentCurve::Line { from, to } => {
            if forward {
                vec![*from]
            } else {
                vec![*to]
            }
        }
        FragmentCurve::Arc {
            center,
            radius,
            start,
            end,
        } => {
            let sweep = end - start;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let steps = ((sweep / TAU * 256.0).ceil() as usize).max(2);
            (0..steps)
                .map(|i| {
                    #[allow(clippy::cast_precision_loss)]
                    let t = i as f64 / steps as f64;
                    let angle = if forward {
                        sweep.mul_add(t, *start)
                    } else {
                        sweep.mul_add(-t, *end)
                    };
                    Point2D::new(
                        radius.mul_add(angle.cos(), center.x),
                        radius.mul_add(angle.sin(), center.y),
                    )
                })
                .collect()
        }
    }
}

/// The edges of a closed polyline, the last one back to the start.
fn polygon_edges(polygon: &[Point2D]) -> impl Iterator<Item = (Point2D, Point2D)> + '_ {
    polygon
        .iter()
        .copied()
        .zip(polygon.iter().copied().cycle().skip(1))
}

/// An Offset copy's closed loop beside the outline it copies.
struct Wall {
    copy: Vec<Point2D>,
    source: Vec<Point2D>,
    outward: bool,
    /// The closed loops of the curves without offset copies that don't enclose `source`.
    holes: Vec<Vec<Point2D>>,
}

/// Whether `fills` holds just inside the closed polygon somewhere along it.
fn outline(polygon: &[Point2D], fills: impl Fn(Point2D) -> bool) -> bool {
    let step = (polygon.len() / 8).max(1);
    polygon_edges(polygon).step_by(step).any(|(a, b)| {
        let length = a.distance(b);
        if length <= POINT_TOLERANCE {
            return false;
        }
        let middle = Point2D::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y));
        let nudge = 1e-4 / length;
        let side = Point2D::new(
            (a.y - b.y).mul_add(nudge, middle.x),
            (b.x - a.x).mul_add(nudge, middle.y),
        );
        let inside = if point_in_polygon(polygon, side) {
            side
        } else {
            Point2D::new(
                2.0f64.mul_add(middle.x, -side.x),
                2.0f64.mul_add(middle.y, -side.y),
            )
        };
        fills(inside)
    })
}

/// Even-odd point-in-polygon over a closed polyline.
fn point_in_polygon(polygon: &[Point2D], point: Point2D) -> bool {
    let mut inside = false;
    for (seg_a, seg_b) in polygon_edges(polygon) {
        if (seg_a.y > point.y) != (seg_b.y > point.y) {
            let crossing_x =
                (seg_b.x - seg_a.x) * (point.y - seg_a.y) / (seg_b.y - seg_a.y) + seg_a.x;
            if point.x < crossing_x {
                inside = !inside;
            }
        }
    }
    inside
}

struct LoopData {
    keys: Vec<CurveFragmentKey>,
    half_edges: Vec<HalfEdge>,
    area: f64,
    polygon: Vec<Point2D>,
}

fn loop_polygon(fragments: &[CurveFragment], half_edges: &[HalfEdge]) -> Vec<Point2D> {
    half_edges
        .iter()
        .flat_map(|h| polyline(&fragments[h.fragment], h.forward))
        .collect()
}

fn find_fragment(profile: &Profile, key: CurveFragmentKey) -> Option<&CurveFragment> {
    profile.fragments.iter().find(|f| f.key == key)
}

fn loop_area(profile: &Profile, l: &ProfileLoop) -> f64 {
    let polygon = region_loop_polygon(profile, l);
    polygon_area(&polygon)
}

fn polygon_area(polygon: &[Point2D]) -> f64 {
    polygon_edges(polygon)
        .map(|(a, b)| cross((a.x, a.y), (b.x, b.y)))
        .sum::<f64>()
        / 2.0
}

/// Polygonization of a region loop from its stored fragment directions.
fn region_loop_polygon(profile: &Profile, l: &ProfileLoop) -> Vec<Point2D> {
    let mut points = Vec::new();
    for (key, forward) in &l.fragments {
        let Some(fragment) = find_fragment(profile, *key) else {
            continue;
        };
        points.extend(polyline(fragment, *forward));
    }
    points
}

pub(crate) fn region_contains(profile: &Profile, region: &ProfileRegion, p: Point2D) -> bool {
    if !point_in_polygon(&region_loop_polygon(profile, &region.outer), p) {
        return false;
    }
    region
        .holes
        .iter()
        .all(|hole| !point_in_polygon(&region_loop_polygon(profile, hole), p))
}

/// Iteratively drops dangling fragments (an endpoint used only once) from the `alive` ones.
fn prune_dangles(fragments: &[CurveFragment], mut alive: Vec<bool>) -> Vec<bool> {
    for (alive, f) in alive.iter_mut().zip(fragments) {
        *alive &= f.start != f.end || !matches!(f.curve, FragmentCurve::Line { .. });
    }
    loop {
        let mut degree: std::collections::HashMap<ProfileVertex, usize> =
            std::collections::HashMap::new();
        for (i, f) in fragments.iter().enumerate() {
            if !alive[i] {
                continue;
            }
            if f.start == f.end {
                *degree.entry(f.start).or_default() += 2;
            } else {
                *degree.entry(f.start).or_default() += 1;
                *degree.entry(f.end).or_default() += 1;
            }
        }
        let mut changed = false;
        for (i, f) in fragments.iter().enumerate() {
            if alive[i]
                && (degree.get(&f.start).copied().unwrap_or(0) < 2
                    || degree.get(&f.end).copied().unwrap_or(0) < 2)
            {
                alive[i] = false;
                changed = true;
            }
        }
        if !changed {
            return alive;
        }
    }
}

/// Traverses all half-edges into closed loops.
fn traverse_loops(fragments: &[CurveFragment], alive: &[bool]) -> Vec<LoopData> {
    // Outgoing half-edges per vertex, sorted counterclockwise by departure.
    let mut outgoing: std::collections::HashMap<ProfileVertex, Vec<HalfEdge>> =
        std::collections::HashMap::new();
    for (i, _) in fragments.iter().enumerate().filter(|(i, _)| alive[*i]) {
        for forward in [true, false] {
            let h = HalfEdge {
                fragment: i,
                forward,
            };
            outgoing
                .entry(half_edge_origin(fragments, h))
                .or_default()
                .push(h);
        }
    }
    for list in outgoing.values_mut() {
        list.sort_by(|a, b| {
            departure_angle(fragments, *a)
                .total_cmp(&departure_angle(fragments, *b))
                .then_with(|| (a.fragment, a.forward).cmp(&(b.fragment, b.forward)))
        });
    }

    // Face traversal: next(h) is the clockwise neighbor of h's twin at the
    // target vertex, yielding bounded faces as counterclockwise loops.
    let next = |h: HalfEdge| -> HalfEdge {
        let target = half_edge_target(fragments, h);
        let twin = HalfEdge {
            fragment: h.fragment,
            forward: !h.forward,
        };
        let list = &outgoing[&target];
        let idx = list
            .iter()
            .position(|x| *x == twin)
            .expect("twin is registered at its origin vertex");
        list[(idx + list.len() - 1) % list.len()]
    };

    let mut visited: std::collections::HashSet<(usize, bool)> = std::collections::HashSet::new();
    let mut loops: Vec<LoopData> = Vec::new();
    let mut starts: Vec<HalfEdge> = outgoing.values().flatten().copied().collect();
    starts.sort_by_key(|h| (h.fragment, !h.forward));
    for start in starts {
        if visited.contains(&(start.fragment, start.forward)) {
            continue;
        }
        let mut chain = Vec::new();
        let mut h = start;
        loop {
            if !visited.insert((h.fragment, h.forward)) {
                break;
            }
            chain.push(h);
            h = next(h);
            if h == start {
                break;
            }
        }
        let area: f64 = chain
            .iter()
            .map(|h| directed_area(&fragments[h.fragment], h.forward))
            .sum();
        let polygon = loop_polygon(fragments, &chain);
        loops.push(LoopData {
            keys: chain.iter().map(|h| fragments[h.fragment].key).collect(),
            half_edges: chain,
            area,
            polygon,
        });
    }
    loops
}

/// A circle that forms a whole loop, in either direction.
const fn loop_circle(fragments: &[CurveFragment], outline: &LoopData) -> Option<(Point2D, f64)> {
    let [edge] = outline.half_edges.as_slice() else {
        return None;
    };
    let fragment = &fragments[edge.fragment];
    match fragment.curve {
        FragmentCurve::Arc { center, radius, .. } if fragment.of_circle => Some((center, radius)),
        _ => None,
    }
}

/// The smallest loop of `ccw` surrounding each loop of `cw`.
fn assign_holes(
    fragments: &[CurveFragment],
    ccw: &[&LoopData],
    cw: &[&LoopData],
) -> Vec<Option<usize>> {
    let boxes: Vec<_> = ccw
        .iter()
        .map(|outer| {
            let bounds = Bounds::of(&outer.polygon);
            (bounds, bounds.slack(), loop_circle(fragments, outer))
        })
        .collect();
    let mut hole_assignment: Vec<Option<usize>> = vec![None; cw.len()];
    for (hole_idx, hole) in cw.iter().enumerate() {
        let Some(sample) = sample_outside(fragments, hole) else {
            continue;
        };
        let at = Bounds::of(&[sample]);
        let circle = loop_circle(fragments, hole);
        let mut best: Option<(usize, f64)> = None;
        for (region_idx, (outer, &(bounds, slack, rim))) in ccw.iter().zip(&boxes).enumerate() {
            // The gap between two circles can be smaller than the chord error of either.
            let contains = match (rim, circle) {
                (Some((a, outer_radius)), Some((b, inner_radius))) => {
                    outer_radius > inner_radius && a.distance(b) < outer_radius - inner_radius
                }
                _ => !bounds.apart(&at, slack) && point_in_polygon(&outer.polygon, sample),
            };
            if contains && best.is_none_or(|(_, a)| outer.area < a) {
                best = Some((region_idx, outer.area));
            }
        }
        hole_assignment[hole_idx] = best.map(|(i, _)| i);
    }
    hole_assignment
}

/// Assembles loops via half-edge traversal, then groups them into regions. The flag is [`Profile::too_large`].
fn assemble_regions(
    sketch_id: Uuid,
    fragments: &[CurveFragment],
    known: &KnownProbes,
) -> (Vec<ProfileRegion>, bool) {
    let mut alive = prune_dangles(fragments, vec![true; fragments.len()]);
    // A fragment one loop runs along both ways only bridges two loops, like a ring cut once.
    let mut loops = loop {
        let loops = traverse_loops(fragments, &alive);
        let bridges: Vec<usize> = loops
            .iter()
            .flat_map(|l| {
                l.half_edges.iter().filter(|h| {
                    h.forward
                        && l.half_edges.contains(&HalfEdge {
                            fragment: h.fragment,
                            forward: false,
                        })
                })
            })
            .map(|h| h.fragment)
            .collect();
        if bridges.is_empty() {
            break loops;
        }
        for fragment in bridges {
            alive[fragment] = false;
        }
        alive = prune_dangles(fragments, alive);
    };
    let too_large = loops.iter().any(|l| !l.area.is_finite());
    loops.retain(|l| l.area.is_finite());

    let ccw: Vec<&LoopData> = loops.iter().filter(|l| l.area > AREA_EPS).collect();
    let cw: Vec<&LoopData> = loops.iter().filter(|l| l.area < -AREA_EPS).collect();

    let hole_assignment = assign_holes(fragments, &ccw, &cw);

    let mut regions: Vec<ProfileRegion> = Vec::new();
    for (region_idx, outer) in ccw.iter().enumerate() {
        let directed = |l: &LoopData| -> Vec<(CurveFragmentKey, bool)> {
            l.keys
                .iter()
                .zip(&l.half_edges)
                .map(|(key, h)| (*key, h.forward))
                .collect()
        };
        let outer_loop = ProfileLoop {
            fragments: directed(outer),
        };
        let hole_loops = || {
            let assigned = cw.iter().zip(&hole_assignment);
            assigned.filter_map(|(hole, of)| (*of == Some(region_idx)).then_some(*hole))
        };
        let holes: Vec<ProfileLoop> = hole_loops()
            .map(|hole| ProfileLoop {
                fragments: directed(hole),
            })
            .collect();

        let mut boundary: Vec<CurveFragmentKey> = outer
            .keys
            .iter()
            .copied()
            .chain(
                holes
                    .iter()
                    .flat_map(|h| h.fragments.iter().map(|(key, _)| *key)),
            )
            .collect();
        boundary.sort_unstable();
        boundary.dedup();

        let ordinal = regions
            .iter()
            .filter(|r: &&ProfileRegion| r.key.boundary == boundary)
            .count();
        let key = RegionKey {
            sketch: sketch_id,
            boundary,
            ordinal: u32::try_from(ordinal).expect("a sketch has fewer than u32::MAX regions"),
        };
        let search = || {
            let hole_polygons: Vec<_> = hole_loops().map(|hole| hole.polygon.clone()).collect();
            representative_point(&outer.polygon, &hole_polygons)
        };
        let known = known.of(&key, &outer_loop, &holes, fragments);
        let Some(probe) = known.or_else(search) else {
            continue;
        };
        regions.push(ProfileRegion {
            key,
            outer: outer_loop,
            holes,
            probe,
            text: None,
        });
    }
    regions.sort_by(|a, b| a.key.cmp(&b.key));
    (regions, too_large)
}

/// The probes of an earlier profile, for the regions whose loops run along the same curves to the bit.
#[derive(Default)]
struct KnownProbes<'a> {
    regions: &'a [ProfileRegion],
    curves: HashMap<CurveFragmentKey, Vec<u64>>,
}

impl<'a> KnownProbes<'a> {
    fn new(last: &'a Profile) -> Self {
        let curves: HashMap<_, _> = last
            .fragments
            .iter()
            .map(|f| (f.key, curve_bits(&f.curve)))
            .collect();
        // A key two curves share doesn't tell which one a region had.
        let unique = curves.len() == last.fragments.len();
        Self {
            regions: if unique { &last.regions } else { &[] },
            curves,
        }
    }

    /// The probe the region with `key` had, `None` unless it has the same loops of the same curves.
    fn of(
        &self,
        key: &RegionKey,
        outer: &ProfileLoop,
        holes: &[ProfileLoop],
        fragments: &[CurveFragment],
    ) -> Option<Point2D> {
        let index = self.regions.binary_search_by(|r| r.key.cmp(key)).ok()?;
        let region = &self.regions[index];
        let stays = |key: &CurveFragmentKey| {
            let now = fragments.binary_search_by(|f| f.key.cmp(key));
            now.is_ok_and(|i| self.curves.get(key) == Some(&curve_bits(&fragments[i].curve)))
        };
        let same = region.outer == *outer && region.holes == holes;
        (same && key.boundary.iter().all(stays)).then_some(region.probe)
    }
}

/// The numbers of a curve by their bits, a different count of them for each kind of curve.
fn curve_bits(curve: &FragmentCurve) -> Vec<u64> {
    let numbers = match *curve {
        FragmentCurve::Line { from, to } => vec![from.x, from.y, to.x, to.y],
        FragmentCurve::Arc {
            center,
            radius,
            start,
            end,
        } => vec![center.x, center.y, radius, start, end],
        FragmentCurve::Spline { ref pieces } => pieces
            .iter()
            .flat_map(|piece| {
                let [a, b, c, d] = piece.control;
                [a.x, a.y, b.x, b.y, c.x, c.y, d.x, d.y, piece.span]
            })
            .collect(),
        FragmentCurve::Ellipse(OvalPart { oval, start, sweep }) => {
            let [center, first, second] = [oval.center, oval.first, oval.second];
            vec![
                center.x, center.y, first.x, first.y, second.x, second.y, start, sweep,
            ]
        }
    };
    numbers.into_iter().map(f64::to_bits).collect()
}

/// A point just outside a clockwise loop's enclosed area, inside whatever
/// surrounds it.
fn sample_outside(fragments: &[CurveFragment], hole: &LoopData) -> Option<Point2D> {
    let h = *hole.half_edges.first()?;
    let fragment = &fragments[h.fragment];
    let (a, b) = match (&fragment.curve, h.forward) {
        (FragmentCurve::Line { from, to }, true) => (*from, *to),
        (FragmentCurve::Line { from, to }, false) => (*to, *from),
        (
            FragmentCurve::Arc { .. } | FragmentCurve::Spline { .. } | FragmentCurve::Ellipse(_),
            _,
        ) => {
            let polygon = polyline(fragment, h.forward);
            if polygon.len() < 2 {
                return None;
            }
            (polygon[0], polygon[1])
        }
    };
    let mid = Point2D::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y));
    let d = sub(b, a);
    let len = d.0.hypot(d.1).max(1e-12);
    // Left normal of the traversal direction points away from the enclosed
    // area of a clockwise loop.
    let eps = 1e-6 * (1.0 + len);
    Some(Point2D::new(
        (-d.1 / len).mul_add(eps, mid.x),
        (d.0 / len).mul_add(eps, mid.y),
    ))
}

/// Deterministic interior point of a region given its polygonized boundary,
/// the scanline midpoint farthest from the boundary, the first of equally far ones.
fn representative_point(outer: &[Point2D], holes: &[Vec<Point2D>]) -> Option<Point2D> {
    let polygons: Vec<(&[Point2D], Bounds)> = std::iter::once(outer)
        .chain(holes.iter().map(Vec::as_slice))
        .map(|polygon| (polygon, Bounds::of(polygon)))
        .collect();
    let slack = polygons.iter().map(|(_, b)| b.slack()).fold(0.0, f64::max);
    let Bounds { low, high } = polygons[0].1;
    // Its distance from the boundary, its row and place in it, and the point.
    let mut best: Option<(f64, (u32, usize), Point2D)> = None;
    let mut crossings: Vec<(f64, (Point2D, Point2D))> = Vec::new();
    // Rows far apart come first (32, 16, 48, 8, ...), so an early one lies far from the boundary and
    // rules most others out at their first edges.
    for row in (1..64u32).map(|i| i.reverse_bits() >> 26) {
        let y = (high.y - low.y).mul_add(f64::from(row) / 64.0, low.y);
        crossings.clear();
        for (polygon, bounds) in &polygons {
            if bounds.high.y <= y || bounds.low.y > y {
                continue;
            }
            for (a, b) in polygon_edges(polygon) {
                if (a.y > y) != (b.y > y) {
                    let x = (b.x - a.x) * (y - a.y) / (b.y - a.y) + a.x;
                    crossings.push((x, (a, b)));
                }
            }
        }
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (nth, [from, to]) in crossings.as_chunks::<2>().0.iter().enumerate() {
            if to.0 - from.0 <= 1e-9 {
                continue;
            }
            let p = Point2D::new(f64::midpoint(from.0, to.0), y);
            let place = (row, nth);
            // Whether `p` loses to the best point when it lies at most `room` from the boundary.
            let loses = |room: f64| {
                best.is_some_and(|(most, first, _)| room < most || (room <= most && place > first))
            };
            let distance = |(a, b): (Point2D, Point2D)| segment_distance(p, a, b);
            let mut room = f64::INFINITY.min(distance(from.1)).min(distance(to.1));
            for (polygon, bounds) in &polygons {
                if bounds.distance(p) > room + slack {
                    continue;
                }
                for edge in polygon_edges(polygon) {
                    if loses(room) {
                        break;
                    }
                    room = room.min(distance(edge));
                }
            }
            if !loses(room) {
                best = Some((room, place, p));
            }
        }
    }
    best.map(|(_, _, p)| p)
}

fn segment_distance(p: Point2D, a: Point2D, b: Point2D) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length_sq = dx.mul_add(dx, dy * dy);
    let t = if length_sq <= 0.0 {
        0.0
    } else {
        ((p.x - a.x).mul_add(dx, (p.y - a.y) * dy) / length_sq).clamp(0.0, 1.0)
    };
    p.distance(Point2D::new(dx.mul_add(t, a.x), dy.mul_add(t, a.y)))
}
