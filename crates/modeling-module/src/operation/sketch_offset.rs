//! Offsets of chains of sketch curves: the side each curve moves to, how the copies join and where they lie.

use super::sketch::{Point2D, Sketch, SketchEntity};
use super::sketch_projection::ProjectedPoints;
use sketch_solver::math;
use sketch_solver::transform::{corner, line_offset, radial_offset, Offset};
use std::cmp::Ordering;
use std::collections::HashMap;
use uuid::Uuid;

/// Farthest apart two curve ends may lie and still join.
const JOIN_DISTANCE: f64 = 1e-6;
/// Least cosine between two curve directions that join without a corner.
const TANGENT_COS: f64 = 1.0 - 1e-6;
/// A copy radius at or below this has shrunk to nothing, well above what solving leaves.
const SHORTEST_RADIUS: f64 = 1e-6;
/// How far a copied end may lie off its own copied curve, plus [`TANGENT_SLACK`] of the distance.
const OFF_CURVE: f64 = 1e-6;
/// How far off its line a tangent join may put a copied end, per unit of distance, from [`TANGENT_COS`].
const TANGENT_SLACK: f64 = 1.5e-3;

/// A source curve moved to its side, by the ids of its points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OffsetCurve {
    /// The line from `a` to `b` moved `distance` to its left.
    Line { a: Uuid, b: Uuid, distance: f64 },
    /// The circle about `center` through `through`, its radius changed by `delta`.
    Circle {
        center: Uuid,
        through: Uuid,
        delta: f64,
    },
}

/// How the copy of a source end point is computed from the source.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OffsetPoint {
    /// `base` moved `distance` along the left normal of the line `line`.
    Line {
        base: Uuid,
        line: (Uuid, Uuid),
        distance: f64,
    },
    /// `base` moved `delta` away from `center`.
    Radial {
        base: Uuid,
        center: Uuid,
        delta: f64,
    },
    /// Where two offset curves meet nearest the places `near` moves to on them.
    Corner {
        near: Uuid,
        first: OffsetCurve,
        second: OffsetCurve,
    },
}

/// How every copy of an offset is computed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OffsetPlan {
    /// The copy of each source end point, by the point its id derives from (`ProjectedPoints::copy_points`).
    pub points: Vec<(Uuid, OffsetPoint)>,
    /// The radius change of each copied arc and circle, by source curve.
    pub radii: Vec<(Uuid, f64)>,
    /// How far each copied line moves along its left normal, by source line.
    pub lines: Vec<(Uuid, f64)>,
}

/// One end of a source line or arc.
#[derive(Debug, Clone, Copy)]
struct End {
    point: Uuid,
    /// The point the copy's id derives from.
    key: Uuid,
    at: Point2D,
    /// Unit direction pointing out of the curve.
    out: (f64, f64),
}

#[derive(Debug, Clone, Copy)]
struct Curve {
    id: Uuid,
    /// A line whose direction the kernel chose, which a rebuild may turn around.
    projected_line: bool,
    /// The center of an arc, `None` for a line.
    center: Option<Uuid>,
    ends: [End; 2],
}

impl Curve {
    fn of(sketch: &Sketch, projected: &ProjectedPoints, id: Uuid) -> Option<Self> {
        let pos = |id: Uuid| sketch.point_position(id);
        let unit = |x: f64, y: f64| {
            let length = math::hypot(x, y);
            (length > 1e-12).then(|| (x / length, y / length))
        };
        let entity = sketch.entity(id)?;
        let keys = match projected.copy_points(id, entity.clone()) {
            SketchEntity::Line { start, end } | SketchEntity::Arc { start, end, .. } => {
                [start, end]
            }
            SketchEntity::Circle { .. }
            | SketchEntity::Spline { .. }
            | SketchEntity::Curve(_)
            | SketchEntity::Text(_)
            | SketchEntity::Ellipse { .. }
            | SketchEntity::EllipticalArc { .. }
            | SketchEntity::Projected { .. } => return None,
        };
        let projection = projected.resolves(id, &entity);
        match entity {
            SketchEntity::Line { start, end } => {
                let (a, b) = (pos(start)?, pos(end)?);
                let (dx, dy) = unit(b.x - a.x, b.y - a.y)?;
                Some(Self {
                    id,
                    projected_line: projection,
                    center: None,
                    ends: [
                        End {
                            point: start,
                            key: keys[0],
                            at: a,
                            out: (-dx, -dy),
                        },
                        End {
                            point: end,
                            key: keys[1],
                            at: b,
                            out: (dx, dy),
                        },
                    ],
                })
            }
            SketchEntity::Arc { center, start, end } => {
                let (c, s, e) = (pos(center)?, pos(start)?, pos(end)?);
                let (sx, sy) = unit(s.x - c.x, s.y - c.y)?;
                let (ex, ey) = unit(e.x - c.x, e.y - c.y)?;
                Some(Self {
                    id,
                    projected_line: false,
                    center: Some(center),
                    ends: [
                        End {
                            point: start,
                            key: keys[0],
                            at: s,
                            out: (sy, -sx),
                        },
                        End {
                            point: end,
                            key: keys[1],
                            at: e,
                            out: (-ey, ex),
                        },
                    ],
                })
            }
            SketchEntity::Circle { .. }
            | SketchEntity::Spline { .. }
            | SketchEntity::Curve(_)
            | SketchEntity::Text(_)
            | SketchEntity::Ellipse { .. }
            | SketchEntity::EllipticalArc { .. }
            | SketchEntity::Projected { .. } => None,
        }
    }

    /// The curve moved `distance` along its own left normal, through its end `end`.
    fn moved(&self, end: usize, distance: f64) -> OffsetCurve {
        // A counterclockwise arc has its center on its left.
        self.center.map_or(
            OffsetCurve::Line {
                a: self.ends[0].point,
                b: self.ends[1].point,
                distance,
            },
            |center| OffsetCurve::Circle {
                center,
                through: self.ends[end].point,
                delta: -distance,
            },
        )
    }

    /// The copy of the point at end `end` alone, moved `distance` along the left normal.
    fn moved_end(&self, end: usize, distance: f64) -> OffsetPoint {
        let base = self.ends[end].point;
        self.center.map_or(
            OffsetPoint::Line {
                base,
                line: (self.ends[0].point, self.ends[1].point),
                distance,
            },
            |center| OffsetPoint::Radial {
                base,
                center,
                delta: -distance,
            },
        )
    }
}

/// The source lines and arcs of an offset, and the circles among them.
fn curves_of(sketch: &Sketch, sources: &[Uuid]) -> (Vec<Curve>, Vec<Uuid>) {
    let mut curves = Vec::new();
    let mut circles = Vec::new();
    let projected = sketch.projected_points();
    for id in sources {
        match sketch.entity(*id) {
            Some(SketchEntity::Circle { .. }) => circles.push(*id),
            Some(_) => curves.extend(Curve::of(sketch, &projected, *id)),
            None => {}
        }
    }
    (curves, circles)
}

/// The one other curve end that end `end` of curve `curve` joins, `None` at a free end or a branch.
fn partner(curves: &[Curve], curve: usize, end: usize) -> Option<(usize, usize)> {
    let at = curves[curve].ends[end].at;
    let mut found = curves.iter().enumerate().flat_map(|(other, c)| {
        (0..2)
            .filter(move |e| other != curve && c.ends[*e].at.distance(at) <= JOIN_DISTANCE)
            .map(move |e| (other, e))
    });
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// The plan of an offset of `sources` by `distance`, each to its left unless listed in `right`.
pub fn offset_plan(sketch: &Sketch, sources: &[Uuid], distance: f64, right: &[Uuid]) -> OffsetPlan {
    let (curves, circles) = curves_of(sketch, sources);
    // A projected circle may have been picked as an arc of it, and keeps the side that had.
    let inward = |id: Uuid| !right.contains(&id) && sketch.is_projection(id);
    let mut plan = OffsetPlan {
        points: Vec::new(),
        radii: circles
            .into_iter()
            .map(|id| (id, if inward(id) { -distance } else { distance }))
            .collect(),
        lines: Vec::new(),
    };
    let moved: Vec<f64> = steady_sides(sketch, &curves, right)
        .into_iter()
        .map(|right| if right { -distance } else { distance })
        .collect();
    for (at, curve) in curves.iter().enumerate() {
        if curve.center.is_some() {
            plan.radii.push((curve.id, -moved[at]));
        } else {
            plan.lines.push((curve.id, moved[at]));
        }
        sides_of(&mut plan, &curves, at, &moved);
    }
    plan
}

/// Source curves joined end to end.
struct Chain {
    /// Each curve in order along the chain, with whether it runs along it.
    curves: Vec<(usize, bool)>,
    closed: bool,
}

impl Chain {
    /// Whether the chain is closed and runs counterclockwise, with what it encloses on its left.
    fn runs_counterclockwise(&self, sketch: &Sketch, curves: &[Curve]) -> bool {
        self.closed && enclosed_area(sketch, curves, &self.curves) > 0.0
    }
}

fn chains(curves: &[Curve]) -> Vec<Chain> {
    let mut seen = vec![false; curves.len()];
    let mut chains = Vec::new();
    for start in 0..curves.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut chain = vec![(start, true)];
        let mut closed = false;
        for ahead in [true, false] {
            let mut at = (start, usize::from(ahead));
            while let Some((next, entered)) = partner(curves, at.0, at.1) {
                if next == start {
                    closed = true;
                    break;
                }
                if seen[next] {
                    break;
                }
                seen[next] = true;
                // Walking ahead enters a curve running along at its start, walking back at its end.
                let forward = (entered == 0) == ahead;
                if ahead {
                    chain.push((next, forward));
                } else {
                    chain.insert(0, (next, forward));
                }
                at = (next, 1 - entered);
            }
            if closed {
                break;
            }
        }
        chains.push(Chain {
            curves: chain,
            closed,
        });
    }
    chains
}

/// Whether each curve moves to its own right: when `right` holds it, but a projected line takes the
/// side its chain moves to, since a rebuild may turn its direction around.
fn steady_sides(sketch: &Sketch, curves: &[Curve], right: &[Uuid]) -> Vec<bool> {
    let mut sides: Vec<bool> = curves.iter().map(|c| right.contains(&c.id)).collect();
    if !curves.iter().any(|c| c.projected_line) {
        return sides;
    }
    for chain in chains(curves) {
        let left_of_chain = |(at, forward): &(usize, bool)| *forward != sides[*at];
        let steady = chain
            .curves
            .iter()
            .filter(|(at, _)| !curves[*at].projected_line)
            .min_by_key(|(at, _)| *at);
        let left = if let Some(steady) = steady {
            left_of_chain(steady)
        } else if chain.closed {
            !chain.runs_counterclockwise(sketch, curves)
        } else {
            let left = chain.curves.iter().filter(|c| left_of_chain(c)).count();
            match (2 * left).cmp(&chain.curves.len()) {
                Ordering::Less => false,
                Ordering::Equal => chain
                    .curves
                    .iter()
                    .min_by_key(|(at, _)| *at)
                    .is_some_and(left_of_chain),
                Ordering::Greater => true,
            }
        };
        for (at, forward) in chain.curves {
            if curves[at].projected_line {
                sides[at] = forward != left;
            }
        }
    }
    sides
}

/// The sources that move to their own right, so a positive distance puts the copies outside each
/// closed chain and to the left of the first curve of each open chain.
pub fn offset_sides(sketch: &Sketch, sources: &[Uuid]) -> Vec<Uuid> {
    let (curves, circles) = curves_of(sketch, sources);
    let projected_circles = circles.into_iter().filter(|id| sketch.is_projection(*id));
    chains(&curves)
        .into_iter()
        .flat_map(|chain| {
            let counterclockwise = chain.runs_counterclockwise(sketch, &curves);
            chain
                .curves
                .into_iter()
                .filter(move |(_, forward)| *forward == counterclockwise)
        })
        .map(|(at, _)| curves[at].id)
        .chain(projected_circles)
        .collect()
}

/// Adds the copies of the end points of curve `at`, each curve moving `moved` along its own left normal.
fn sides_of(plan: &mut OffsetPlan, curves: &[Curve], at: usize, moved: &[f64]) {
    let curve = &curves[at];
    for end in 0..2 {
        let End { point, key, .. } = curve.ends[end];
        if plan.points.iter().any(|(p, _)| *p == key) {
            continue;
        }
        let def = match partner(curves, at, end) {
            None => curve.moved_end(end, moved[at]),
            Some((other, other_end)) => {
                let next = &curves[other];
                let (a, b) = (curve.ends[end].out, next.ends[other_end].out);
                if -math::mul_add(a.0, b.0, a.1 * b.1) >= TANGENT_COS {
                    match (curve.center, next.center) {
                        (None, Some(_)) => {
                            let mut def = next.moved_end(other_end, moved[other]);
                            if let OffsetPoint::Radial { base, .. } = &mut def {
                                *base = point;
                            }
                            def
                        }
                        _ => curve.moved_end(end, moved[at]),
                    }
                } else {
                    OffsetPoint::Corner {
                        near: point,
                        first: curve.moved(end, moved[at]),
                        second: next.moved(other_end, moved[other]),
                    }
                }
            }
        };
        plan.points.push((key, def));
        if let Some((other, other_end)) = partner(curves, at, end) {
            let twin = curves[other].ends[other_end].key;
            if !plan.points.iter().any(|(p, _)| *p == twin) {
                plan.points.push((twin, def));
            }
        }
    }
}

/// Twice the signed area a closed chain encloses, positive when it runs counterclockwise.
fn enclosed_area(sketch: &Sketch, curves: &[Curve], chain: &[(usize, bool)]) -> f64 {
    let mut outline: Vec<Point2D> = Vec::new();
    for &(at, ahead) in chain {
        let curve = &curves[at];
        outline.push(curve.ends[usize::from(!ahead)].at);
        if let Some(center) = curve.center.and_then(|c| sketch.point_position(c)) {
            let (s, e) = (curve.ends[0].at, curve.ends[1].at);
            let start = math::atan2(s.y - center.y, s.x - center.x);
            let sweep = (math::atan2(e.y - center.y, e.x - center.x) - start)
                .rem_euclid(std::f64::consts::TAU);
            let radius = s.distance(center);
            let mid = math::mul_add(sweep, 0.5, start);
            outline.push(Point2D::new(
                math::mul_add(radius, math::cos(mid), center.x),
                math::mul_add(radius, math::sin(mid), center.y),
            ));
        }
    }
    outline
        .iter()
        .zip(outline.iter().cycle().skip(1))
        .map(|(a, b)| math::mul_add(a.x, b.y, -(b.x * a.y)))
        .sum()
}

impl OffsetPlan {
    /// Where each copied end point lies, from the source positions in `sketch`.
    pub fn positions(&self, sketch: &Sketch) -> HashMap<Uuid, Point2D> {
        let pos = |id: Uuid| sketch.point_position(id).map(|p| (p.x, p.y));
        let curve = |c: OffsetCurve| -> Option<Offset> {
            Some(match c {
                OffsetCurve::Line { a, b, distance } => Offset::Line {
                    from: pos(a)?,
                    to: pos(b)?,
                    distance,
                },
                OffsetCurve::Circle {
                    center,
                    through,
                    delta,
                } => Offset::Circle {
                    center: pos(center)?,
                    through: pos(through)?,
                    delta,
                },
            })
        };
        self.points
            .iter()
            .filter_map(|(id, def)| {
                let placed = match *def {
                    OffsetPoint::Line {
                        base,
                        line,
                        distance,
                    } => line_offset(pos(base)?, (pos(line.0)?, pos(line.1)?), distance),
                    OffsetPoint::Radial {
                        base,
                        center,
                        delta,
                    } => radial_offset(pos(base)?, pos(center)?, delta),
                    OffsetPoint::Corner {
                        near,
                        first,
                        second,
                    } => corner(pos(near)?, curve(first)?, curve(second)?),
                };
                Some((*id, Point2D::new(placed.0, placed.1)))
            })
            .collect()
    }
}

/// The first source curve whose copy at `copies` turns around, shrinks to nothing or ends off its own curve where two copies miss, `None` when the offset fits.
pub fn turned_source(
    sketch: &Sketch,
    plan: &OffsetPlan,
    copies: &HashMap<Uuid, Point2D>,
    sources: &[Uuid],
) -> Option<Uuid> {
    let copy = |id: Uuid| copies.get(&id).copied();
    let pos = |id: Uuid| sketch.point_position(id);
    let find = |list: &[(Uuid, f64)], id: Uuid| {
        list.iter().find(|(i, _)| *i == id).map_or(0.0, |(_, d)| *d)
    };
    let delta = |id: Uuid| find(&plan.radii, id);
    let off_curve =
        |gap: f64, moved: f64| gap.abs() > math::mul_add(TANGENT_SLACK, moved.abs(), OFF_CURVE);
    let projected = sketch.projected_points();
    let copy_ends = |id: Uuid, entity: SketchEntity| match projected.copy_points(id, entity) {
        SketchEntity::Line { start, end } | SketchEntity::Arc { start, end, .. } => {
            Some((copy(start)?, copy(end)?))
        }
        SketchEntity::Circle { .. }
        | SketchEntity::Spline { .. }
        | SketchEntity::Curve(_)
        | SketchEntity::Text(_)
        | SketchEntity::Ellipse { .. }
        | SketchEntity::EllipticalArc { .. }
        | SketchEntity::Projected { .. } => None,
    };
    sources.iter().copied().find(|id| match sketch.entity(*id) {
        Some(line @ SketchEntity::Line { start, end }) => {
            let (Some(a), Some(b), Some((ca, cb))) = (pos(start), pos(end), copy_ends(*id, line))
            else {
                return false;
            };
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let length = math::hypot(dx, dy);
            let moved = find(&plan.lines, *id);
            let left = |p: Point2D| math::mul_add(p.y - a.y, dx, -(p.x - a.x) * dy) / length;
            math::mul_add(dx, cb.x - ca.x, dy * (cb.y - ca.y)) <= 0.0
                || length <= SHORTEST_RADIUS
                || [ca, cb]
                    .into_iter()
                    .any(|p| off_curve(left(p) - moved, moved))
        }
        Some(arc @ SketchEntity::Arc { center, start, end }) => {
            let (Some(c), Some(s), Some(e), Some((cs, ce))) =
                (pos(center), pos(start), pos(end), copy_ends(*id, arc))
            else {
                return false;
            };
            let sweep = |s: Point2D, e: Point2D| {
                (math::atan2(e.y - c.y, e.x - c.x) - math::atan2(s.y - c.y, s.x - c.x))
                    .rem_euclid(std::f64::consts::TAU)
            };
            let (source_sweep, copy_sweep) = (sweep(s, e), sweep(cs, ce));
            let change = (copy_sweep - source_sweep + std::f64::consts::PI)
                .rem_euclid(std::f64::consts::TAU)
                - std::f64::consts::PI;
            let radius = s.distance(c) + delta(*id);
            radius <= SHORTEST_RADIUS
                || source_sweep + change <= 1e-9
                || [cs, ce]
                    .into_iter()
                    .any(|p| off_curve(p.distance(c) - radius, delta(*id)))
        }
        Some(SketchEntity::Circle { radius, .. }) => radius + delta(*id) <= SHORTEST_RADIUS,
        _ => false,
    })
}
