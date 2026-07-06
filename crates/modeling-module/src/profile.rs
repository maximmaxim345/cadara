//! Deterministic 2D profile graph of a sketch.
//!
//! Sketch curves are split at their intersections into curve fragments,
//! fragments assemble into loops, and loops define enclosed regions with
//! stable identity. This module owns sketch-region identity; `OpenCASCADE` is
//! only used downstream to realize one region's loops as a face.

use crate::operation::sketch::{Point2D, Sketch, SketchEntity};
use crate::topo::name::{CurveFragmentKey, RegionKey};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;
use uuid::Uuid;

/// Positions closer than this are the same profile vertex.
const POINT_TOLERANCE: f64 = 1e-7;

/// The complete 2D decomposition of one sketch.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub fragments: Vec<CurveFragment>,
    pub loops: Vec<ProfileLoop>,
    pub regions: Vec<ProfileRegion>,
}

/// One piece of a sketch entity between two intersections.
#[derive(Debug, Clone, PartialEq)]
pub struct CurveFragment {
    pub key: CurveFragmentKey,
    pub source_entity: Uuid,
    pub start: ProfileVertex,
    pub end: ProfileVertex,
    pub curve: FragmentCurve,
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
}

/// One closed chain of fragments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileLoop {
    pub fragments: Vec<CurveFragmentKey>,
    pub clockwise: bool,
}

/// One enclosed area of the sketch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileRegion {
    pub key: RegionKey,
    pub outer: ProfileLoop,
    pub holes: Vec<ProfileLoop>,
    /// A point strictly inside the region.
    pub probe: Point2D,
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
}

impl Eq for RegionRef {}

impl std::hash::Hash for RegionRef {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key.hash(state);
        self.probe.hash(state);
        self.boundary.hash(state);
    }
}

/// Error building a profile from a sketch.
#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum BuildProfileError {
    #[error("The sketch contains unsupported overlapping curve segments.")]
    UnsupportedOverlap,
}

/// Resolved geometry of one sketch entity, parametrized for splitting.
#[derive(Debug, Clone, Copy)]
enum EntityGeom {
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
}

fn sub(a: Point2D, b: Point2D) -> (f64, f64) {
    (a.x - b.x, a.y - b.y)
}

fn cross(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0.mul_add(b.1, -(a.1 * b.0))
}

fn dist(a: Point2D, b: Point2D) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

impl EntityGeom {
    fn point_at(&self, param: f64) -> Point2D {
        match *self {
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

    const fn param_end(&self) -> f64 {
        match *self {
            Self::Line { .. } => 1.0,
            Self::Arc { sweep, .. } => sweep,
        }
    }

    const fn is_full_circle(&self) -> bool {
        matches!(*self, Self::Arc { sweep, .. } if sweep >= TAU)
    }

    /// Parameter of a point known to lie on the curve, `None` when outside
    /// the parameter range (arcs) or off the segment (lines).
    fn param_of(&self, p: Point2D, tolerance: f64) -> Option<f64> {
        match *self {
            Self::Line { a, b } => {
                let len = dist(a, b);
                if len < POINT_TOLERANCE {
                    return None;
                }
                let t = (p.x - a.x).mul_add(b.x - a.x, (p.y - a.y) * (b.y - a.y)) / len.powi(2);
                (-tolerance..=1.0 + tolerance)
                    .contains(&t)
                    .then(|| t.clamp(0.0, 1.0))
            }
            Self::Arc {
                c, start, sweep, ..
            } => {
                let angle = (p.y - c.y).atan2(p.x - c.x);
                let mut offset = (angle - start).rem_euclid(TAU);
                // Map points at the seam of a full sweep onto both ends.
                if offset > sweep {
                    if (offset - TAU).abs() < tolerance {
                        offset = 0.0;
                    } else if (offset - sweep).abs() < tolerance {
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

/// Intersection points of two entity geometries.
fn intersections(a: &EntityGeom, b: &EntityGeom) -> Result<Vec<Point2D>, BuildProfileError> {
    match (a, b) {
        (EntityGeom::Line { a: a1, b: b1 }, EntityGeom::Line { a: a2, b: b2 }) => {
            line_line(*a1, *b1, *a2, *b2)
        }
        (EntityGeom::Line { a: la, b: lb }, EntityGeom::Arc { c, r, .. })
        | (EntityGeom::Arc { c, r, .. }, EntityGeom::Line { a: la, b: lb }) => {
            Ok(line_circle(*la, *lb, *c, *r))
        }
        (EntityGeom::Arc { c: c1, r: r1, .. }, EntityGeom::Arc { c: c2, r: r2, .. }) => {
            circle_circle(*c1, *r1, *c2, *r2)
        }
    }
}

fn line_line(
    a1: Point2D,
    b1: Point2D,
    a2: Point2D,
    b2: Point2D,
) -> Result<Vec<Point2D>, BuildProfileError> {
    let d1 = sub(b1, a1);
    let d2 = sub(b2, a2);
    let denom = cross(d1, d2);
    let offset = sub(a2, a1);
    if denom.abs() < 1e-12 {
        // Parallel. Collinear segments overlapping in more than a point are
        // unsupported.
        if cross(d1, offset).abs() > POINT_TOLERANCE {
            return Ok(vec![]);
        }
        let len1 = d1.0.hypot(d1.1);
        if len1 < POINT_TOLERANCE {
            return Ok(vec![]);
        }
        let t_of = |p: Point2D| (p.x - a1.x).mul_add(d1.0, (p.y - a1.y) * d1.1) / len1.powi(2);
        let (mut t2a, mut t2b) = (t_of(a2), t_of(b2));
        if t2a > t2b {
            std::mem::swap(&mut t2a, &mut t2b);
        }
        let lo = t2a.max(0.0);
        let hi = t2b.min(1.0);
        if hi - lo > POINT_TOLERANCE {
            return Err(BuildProfileError::UnsupportedOverlap);
        }
        if (hi - lo).abs() <= POINT_TOLERANCE && hi >= lo {
            let t = f64::midpoint(lo, hi);
            return Ok(vec![Point2D::new(
                d1.0.mul_add(t, a1.x),
                d1.1.mul_add(t, a1.y),
            )]);
        }
        return Ok(vec![]);
    }
    let t = cross(offset, d2) / denom;
    let u = cross(offset, d1) / denom;
    let tol = 1e-9;
    if (-tol..=1.0 + tol).contains(&t) && (-tol..=1.0 + tol).contains(&u) {
        Ok(vec![Point2D::new(
            d1.0.mul_add(t, a1.x),
            d1.1.mul_add(t, a1.y),
        )])
    } else {
        Ok(vec![])
    }
}

fn line_circle(line_a: Point2D, line_b: Point2D, center: Point2D, radius: f64) -> Vec<Point2D> {
    let dir = sub(line_b, line_a);
    let offset = sub(line_a, center);
    let qa = dir.0.mul_add(dir.0, dir.1 * dir.1);
    if qa < 1e-24 {
        return vec![];
    }
    let qb = 2.0 * dir.0.mul_add(offset.0, dir.1 * offset.1);
    let qc = radius.mul_add(-radius, offset.0.mul_add(offset.0, offset.1 * offset.1));
    let disc = qb.mul_add(qb, -4.0 * qa * qc);
    let tol = 1e-9;
    let mut out = Vec::new();
    if disc < -tol * qa {
        return out;
    }
    let ts = if disc.abs() <= tol * qa {
        vec![-qb / (2.0 * qa)]
    } else {
        let root = disc.sqrt();
        vec![(-qb - root) / (2.0 * qa), (-qb + root) / (2.0 * qa)]
    };
    for t in ts {
        if (-tol..=1.0 + tol).contains(&t) {
            out.push(Point2D::new(
                dir.0.mul_add(t, line_a.x),
                dir.1.mul_add(t, line_a.y),
            ));
        }
    }
    out
}

fn circle_circle(
    c1: Point2D,
    r1: f64,
    c2: Point2D,
    r2: f64,
) -> Result<Vec<Point2D>, BuildProfileError> {
    let d = dist(c1, c2);
    if d < POINT_TOLERANCE {
        if (r1 - r2).abs() < POINT_TOLERANCE {
            return Err(BuildProfileError::UnsupportedOverlap);
        }
        return Ok(vec![]);
    }
    let tol = 1e-9;
    if d > r1 + r2 + tol || d < (r1 - r2).abs() - tol {
        return Ok(vec![]);
    }
    // Distance from c1 to the chord line along the center axis.
    let along = (d.mul_add(d, r1.mul_add(r1, -(r2 * r2)))) / (2.0 * d);
    let h_sq = r1.mul_add(r1, -(along * along));
    let ux = (c2.x - c1.x) / d;
    let uy = (c2.y - c1.y) / d;
    let base = Point2D::new(ux.mul_add(along, c1.x), uy.mul_add(along, c1.y));
    if h_sq <= tol {
        return Ok(vec![base]);
    }
    let h = h_sq.sqrt();
    Ok(vec![
        Point2D::new((-uy).mul_add(h, base.x), ux.mul_add(h, base.y)),
        Point2D::new(uy.mul_add(h, base.x), (-ux).mul_add(h, base.y)),
    ])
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
                .all(|(_, sp)| dist(*p, *sp) >= POINT_TOLERANCE)
        });
        candidates.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        let mut virtual_positions: Vec<Point2D> = Vec::new();
        for p in candidates {
            if virtual_positions
                .iter()
                .all(|q| dist(p, *q) >= POINT_TOLERANCE)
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
            .find(|(_, sp)| dist(p, *sp) < POINT_TOLERANCE)
        {
            return ProfileVertex {
                point: Some(*id),
                ordinal: 0,
            };
        }
        let ordinal = self
            .virtual_positions
            .iter()
            .position(|q| dist(p, *q) < POINT_TOLERANCE)
            .unwrap_or(usize::MAX);
        ProfileVertex {
            point: None,
            ordinal: u32::try_from(ordinal).unwrap_or(u32::MAX),
        }
    }
}

/// Resolves an entity to parametric geometry, skipping dangling or degenerate ones.
fn entity_geom(sketch: &Sketch, entity: &SketchEntity) -> Option<EntityGeom> {
    let pos = |id: &Uuid| {
        sketch
            .points
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, p)| p.pos)
    };
    match entity {
        SketchEntity::Line { start, end } => {
            let (a, b) = (pos(start)?, pos(end)?);
            (dist(a, b) > POINT_TOLERANCE).then_some(EntityGeom::Line { a, b })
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
            let r = dist(c, s);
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
    }
}

/// Parameter intervals between consecutive split parameters. Full circles
/// wrap around, an unsplit circle is one full-sweep span.
fn parameter_spans(geom: &EntityGeom, unique: &[f64]) -> Vec<(f64, f64)> {
    if geom.is_full_circle() {
        match unique.len() {
            0 => vec![(0.0, TAU)],
            1 => vec![(unique[0], unique[0] + TAU)],
            _ => {
                let mut spans: Vec<(f64, f64)> = unique.windows(2).map(|w| (w[0], w[1])).collect();
                spans.push((unique[unique.len() - 1], unique[0] + TAU));
                spans
            }
        }
    } else {
        unique.windows(2).map(|w| (w[0], w[1])).collect()
    }
}

/// Builds deterministic curve fragments, loops, and regions from a sketch.
///
/// Open curves are allowed; they simply do not contribute to regions.
///
/// # Errors
/// Returns [`BuildProfileError::UnsupportedOverlap`] when curves overlap in
/// more than isolated points.
pub fn build_profile(sketch_id: Uuid, sketch: &Sketch) -> Result<Profile, BuildProfileError> {
    let geoms: Vec<(Uuid, EntityGeom)> = sketch
        .entities
        .iter()
        .filter_map(|(id, e)| entity_geom(sketch, e).map(|g| (*id, g)))
        .collect();

    // Split parameters per entity, seeded with the curve ends.
    let mut split_params: Vec<Vec<f64>> = geoms
        .iter()
        .map(|(_, g)| {
            if g.is_full_circle() {
                vec![]
            } else {
                vec![0.0, g.param_end()]
            }
        })
        .collect();
    let mut crossing_points: Vec<Point2D> = Vec::new();
    for i in 0..geoms.len() {
        for j in (i + 1)..geoms.len() {
            for p in intersections(&geoms[i].1, &geoms[j].1)? {
                let (Some(pi), Some(pj)) =
                    (geoms[i].1.param_of(p, 1e-7), geoms[j].1.param_of(p, 1e-7))
                else {
                    continue;
                };
                split_params[i].push(pi);
                split_params[j].push(pj);
                crossing_points.push(p);
            }
        }
    }
    // Endpoints shared between entities are vertices too; sketch points cover
    // them. Full-circle anchors need a virtual position.
    for (idx, (_, g)) in geoms.iter().enumerate() {
        if g.is_full_circle() && split_params[idx].is_empty() {
            crossing_points.push(g.point_at(0.0));
        }
    }
    let interner = VertexInterner::new(sketch, crossing_points);

    let mut fragments = Vec::new();
    for (idx, (entity_id, geom)) in geoms.iter().enumerate() {
        let params = &mut split_params[idx];
        params.sort_by(f64::total_cmp);
        // Deduplicate parameters mapping to the same position.
        let mut unique: Vec<f64> = Vec::new();
        for &p in params.iter() {
            if unique
                .iter()
                .all(|&q| dist(geom.point_at(p), geom.point_at(q)) >= POINT_TOLERANCE)
            {
                unique.push(p);
            }
        }
        let spans = parameter_spans(geom, &unique);
        for (fragment_index, (p0, p1)) in spans.iter().enumerate() {
            if p1 - p0 <= 1e-12 {
                continue;
            }
            let start_point = geom.point_at(*p0);
            let end_point = geom.point_at(p1.rem_euclid(if geom.is_full_circle() {
                TAU
            } else {
                f64::INFINITY
            }));
            let curve = match *geom {
                EntityGeom::Line { .. } => FragmentCurve::Line {
                    from: start_point,
                    to: end_point,
                },
                EntityGeom::Arc { c, r, start, .. } => FragmentCurve::Arc {
                    center: c,
                    radius: r,
                    start: start + p0,
                    end: start + p1,
                },
            };
            fragments.push(CurveFragment {
                key: CurveFragmentKey {
                    entity: *entity_id,
                    fragment: u32::try_from(fragment_index).unwrap_or(u32::MAX),
                },
                source_entity: *entity_id,
                start: interner.vertex(start_point),
                end: interner.vertex(end_point),
                curve,
            });
        }
    }
    fragments.sort_by_key(|f| f.key);

    // Loops and regions are assembled in the follow-up commit.
    let _ = sketch_id;
    Ok(Profile {
        fragments,
        loops: vec![],
        regions: vec![],
    })
}
