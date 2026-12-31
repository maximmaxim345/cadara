//! Offsets of chains of sketch curves: the side each curve moves to, how the copies join and where they lie.

use super::sketch::{ById, Point2D, Sketch, SketchEntity};
use super::sketch_projection::ProjectedPoints;
use crate::moved_curve::MovedCurve;
use sketch_solver::transform::{corner, line_offset, meeting, radial_offset, Offset};
use sketch_solver::{beyond, end_of, math, PlacedCurve};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// Farthest apart two curve ends may lie and still join.
pub const JOIN_DISTANCE: f64 = 1e-6;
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
    /// The start of the spline, ellipse or projected curve `curve` moved `distance` to its left, or with `end` its end.
    Free {
        curve: Uuid,
        distance: f64,
        end: bool,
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
    /// The start of `curve` moved `distance` to its left, or with `end` its end.
    End {
        curve: Uuid,
        distance: f64,
        end: bool,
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
    /// How far each copied spline, ellipse and projected curve moves along its left normal, by source curve.
    pub free: Vec<(Uuid, f64)>,
}

/// One end of an open source curve.
#[derive(Debug, Clone, Copy)]
struct End {
    point: Uuid,
    /// The point the copy's id derives from.
    key: Uuid,
    at: Point2D,
    /// Unit direction pointing out of the curve.
    out: (f64, f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    Line,
    /// With its center.
    Arc(Uuid),
    /// A spline, a part of an ellipse or a projected curve of any shape.
    Free,
}

#[derive(Debug, Clone, Copy)]
struct Curve {
    id: Uuid,
    /// A projected line or curve whose direction the kernel chose, which a rebuild may turn around.
    turns_around: bool,
    shape: Shape,
    ends: [End; 2],
}

/// Where the curve of an entity that is no line, arc or circle ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FreeEnds {
    /// It runs back into itself.
    Closed,
    At([Uuid; 2]),
}

impl FreeEnds {
    pub(super) const fn points(self) -> Option<[Uuid; 2]> {
        match self {
            Self::Closed => None,
            Self::At(points) => Some(points),
        }
    }
}

/// The points at the ends of a spline, ellipse or projected curve, `None` for other entities.
pub(super) fn free_ends(entity: &SketchEntity) -> Option<FreeEnds> {
    Some(match entity {
        SketchEntity::Spline {
            through,
            closed: false,
        } => FreeEnds::At([through.first()?.point, through.last()?.point]),
        SketchEntity::Curve(curve) => curve.ends.map_or(FreeEnds::Closed, FreeEnds::At),
        SketchEntity::EllipticalArc { start, end, .. } => FreeEnds::At([*start, *end]),
        SketchEntity::Spline { closed: true, .. } | SketchEntity::Ellipse { .. } => {
            FreeEnds::Closed
        }
        SketchEntity::Line { .. }
        | SketchEntity::Circle { .. }
        | SketchEntity::Arc { .. }
        | SketchEntity::Text(_)
        | SketchEntity::Projected { .. } => return None,
    })
}

impl Curve {
    fn of(
        sketch: &Sketch,
        by_id: &ById<'_>,
        projected: &ProjectedPoints,
        id: Uuid,
    ) -> Option<Self> {
        let pos = |id: Uuid| by_id.point_position(id);
        let unit = |x: f64, y: f64| {
            let length = math::hypot(x, y);
            (length > 1e-12).then_some((x / length, y / length))
        };
        let entity = by_id.entity(id)?;
        let keys = match projected.copy_points(id, entity.clone()) {
            SketchEntity::Line { start, end } | SketchEntity::Arc { start, end, .. } => {
                [start, end]
            }
            other => free_ends(&other)?.points()?,
        };
        let projection = projected.resolves(id, &entity);
        match entity {
            SketchEntity::Line { start, end } => {
                let (a, b) = (pos(start)?, pos(end)?);
                let (dx, dy) = unit(b.x - a.x, b.y - a.y)?;
                Some(Self {
                    id,
                    turns_around: projection,
                    shape: Shape::Line,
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
                    turns_around: false,
                    shape: Shape::Arc(center),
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
            entity => {
                let points = free_ends(&entity)?.points()?;
                let own = MovedCurve::of(sketch, id, 0.0)?;
                let end = |last: bool| {
                    let [_, (x, y)] = beyond(&own, end_of(&own, last));
                    let (x, y) = unit(x, y)?;
                    let at = usize::from(last);
                    Some(End {
                        point: points[at],
                        key: keys[at],
                        at: pos(points[at])?,
                        out: if last { (x, y) } else { (-x, -y) },
                    })
                };
                Some(Self {
                    id,
                    // Every other kind runs the way its points say.
                    turns_around: projection && matches!(entity, SketchEntity::Curve(_)),
                    shape: Shape::Free,
                    ends: [end(false)?, end(true)?],
                })
            }
        }
    }

    /// The curve moved `distance` along its own left normal, through its end `end`.
    fn moved(&self, end: usize, distance: f64) -> OffsetCurve {
        match self.shape {
            Shape::Line => OffsetCurve::Line {
                a: self.ends[0].point,
                b: self.ends[1].point,
                distance,
            },
            // A counterclockwise arc has its center on its left.
            Shape::Arc(center) => OffsetCurve::Circle {
                center,
                through: self.ends[end].point,
                delta: -distance,
            },
            Shape::Free => OffsetCurve::Free {
                curve: self.id,
                distance,
                end: end == 1,
            },
        }
    }

    /// The copy of the point at end `end` alone, moved `distance` along the left normal.
    fn moved_end(&self, end: usize, distance: f64) -> OffsetPoint {
        let base = self.ends[end].point;
        match self.shape {
            Shape::Line => OffsetPoint::Line {
                base,
                line: (self.ends[0].point, self.ends[1].point),
                distance,
            },
            Shape::Arc(center) => OffsetPoint::Radial {
                base,
                center,
                delta: -distance,
            },
            Shape::Free => OffsetPoint::End {
                curve: self.id,
                distance,
                end: end == 1,
            },
        }
    }

    /// The one of two joined curves that says where the end of both copies lies has the higher rank, as a line follows any end and an arc one its radius changes to.
    const fn rank(&self) -> u8 {
        match self.shape {
            Shape::Line => 0,
            Shape::Arc(_) => 1,
            Shape::Free => 2,
        }
    }
}

/// The sources of an offset.
struct Sources {
    /// Those with two ends.
    open: Vec<Curve>,
    /// With whether each is a projected edge.
    circles: Vec<(Uuid, bool)>,
    /// The splines, ellipses and projected curves that run back into themselves, with the kernel choosing which way for `true`.
    loops: Vec<(Uuid, bool)>,
}

fn curves_of(sketch: &Sketch, sources: &[Uuid]) -> Sources {
    let mut curves = Vec::new();
    let mut circles = Vec::new();
    let mut loops = Vec::new();
    let projected = sketch.projected_points();
    let by_id = sketch.by_id();
    for id in sources {
        match by_id.entity(*id) {
            Some(circle @ SketchEntity::Circle { .. }) => {
                circles.push((*id, projected.resolves(*id, &circle)));
            }
            Some(entity) if free_ends(&entity) == Some(FreeEnds::Closed) => {
                let turns = matches!(entity, SketchEntity::Curve(_));
                loops.push((*id, turns && projected.resolves(*id, &entity)));
            }
            Some(_) => curves.extend(Curve::of(sketch, &by_id, &projected, *id)),
            None => {}
        }
    }
    Sources {
        open: curves,
        circles,
        loops,
    }
}

/// Whether the closed curve `id` runs counterclockwise.
fn loop_counterclockwise(sketch: &Sketch, id: Uuid) -> bool {
    MovedCurve::of(sketch, id, 0.0).is_some_and(|own| area_of(&places(&own)) > 0.0)
}

/// Places along `curve`, close enough together to tell which way it runs around.
fn places(curve: &MovedCurve) -> Vec<Point2D> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = curve.end() as u32 * 8;
    (0..count)
        .map(|i| curve.across(f64::from(i) / 8.0).0)
        .collect()
}

/// For both ends of each curve, the curve and its end that joins there.
type Joins = Vec<[Option<(usize, usize)>; 2]>;

/// The one curve end that each end of `curves` joins, `None` at a free end or a branch.
fn joins(curves: &[Curve]) -> Joins {
    /// Far wider than [`JOIN_DISTANCE`], so rounding never puts joined ends more than one cell apart.
    const CELL: f64 = 1e-3;
    #[expect(clippy::cast_possible_truncation)]
    let cell = |p: Point2D| ((p.x / CELL).floor() as i64, (p.y / CELL).floor() as i64);
    let mut ends: HashMap<(i64, i64), Vec<(usize, usize)>> = HashMap::new();
    for (at, curve) in curves.iter().enumerate() {
        for (end, e) in curve.ends.iter().enumerate() {
            ends.entry(cell(e.at)).or_default().push((at, end));
        }
    }
    let partner = |curve: usize, own_end: usize| {
        let at = curves[curve].ends[own_end].at;
        // A curve that bends freely may end where it starts.
        let itself = curves[curve].shape == Shape::Free;
        let (x, y) = cell(at);
        let around = |c: i64| c.saturating_sub(1)..=c.saturating_add(1);
        let mut found = around(x)
            .flat_map(|x| around(y).map(move |y| (x, y)))
            .filter_map(|cell| ends.get(&cell))
            .flatten()
            .filter(|(other, end)| {
                (*other != curve || (itself && *end != own_end))
                    && curves[*other].ends[*end].at.distance(at) <= JOIN_DISTANCE
            });
        let first = *found.next()?;
        found.next().is_none().then_some(first)
    };
    (0..curves.len())
        .map(|at| [0, 1].map(|end| partner(at, end)))
        .collect()
}

/// The plan of an offset of `sources` by `distance`, each to its left unless listed in `right`.
pub fn offset_plan(sketch: &Sketch, sources: &[Uuid], distance: f64, right: &[Uuid]) -> OffsetPlan {
    let Sources {
        open: curves,
        circles,
        loops,
    } = curves_of(sketch, sources);
    let joins = joins(&curves);
    // A projected circle may have been picked as an arc of it, and keeps the side that had.
    let inward = |id: Uuid, projected: bool| projected && !right.contains(&id);
    let mut plan = OffsetPlan {
        points: Vec::new(),
        radii: circles
            .into_iter()
            .map(|(id, projected)| {
                let inward = inward(id, projected);
                (id, if inward { -distance } else { distance })
            })
            .collect(),
        lines: Vec::new(),
        free: loops
            .into_iter()
            .map(|(id, turns)| {
                // One the kernel may turn around keeps its side by being outside or inside.
                let to_right = right.contains(&id) == (!turns || loop_counterclockwise(sketch, id));
                (id, if to_right { -distance } else { distance })
            })
            .collect(),
    };
    let moved: Vec<f64> = steady_sides(sketch, &curves, &joins, right)
        .into_iter()
        .map(|right| if right { -distance } else { distance })
        .collect();
    let mut placed = HashSet::new();
    for (at, curve) in curves.iter().enumerate() {
        match curve.shape {
            Shape::Line => plan.lines.push((curve.id, moved[at])),
            Shape::Arc(_) => plan.radii.push((curve.id, -moved[at])),
            Shape::Free => plan.free.push((curve.id, moved[at])),
        }
        sides_of(&mut plan, &mut placed, &curves, &joins, at, &moved);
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

fn chains(curves: &[Curve], joins: &Joins) -> Vec<Chain> {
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
            while let Some((next, entered)) = joins[at.0][at.1] {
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

/// Whether each curve moves to its own right: when `right` holds it, but a projected line or curve takes the
/// side its chain moves to, since a rebuild may turn its direction around.
fn steady_sides(sketch: &Sketch, curves: &[Curve], joins: &Joins, right: &[Uuid]) -> Vec<bool> {
    let mut sides: Vec<bool> = curves.iter().map(|c| right.contains(&c.id)).collect();
    if !curves.iter().any(|c| c.turns_around) {
        return sides;
    }
    for chain in chains(curves, joins) {
        let left_of_chain = |(at, forward): &(usize, bool)| *forward != sides[*at];
        let steady = chain
            .curves
            .iter()
            .filter(|(at, _)| !curves[*at].turns_around)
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
            if curves[at].turns_around {
                sides[at] = forward != left;
            }
        }
    }
    sides
}

/// The sources that move to their own right, so a positive distance puts the copies outside each
/// closed chain and to the left of the first curve of each open chain.
pub fn offset_sides(sketch: &Sketch, sources: &[Uuid]) -> Vec<Uuid> {
    let Sources {
        open: curves,
        circles,
        loops,
    } = curves_of(sketch, sources);
    let projected_circles = circles
        .into_iter()
        .filter_map(|(id, projected)| projected.then_some(id));
    let outward = loops
        .into_iter()
        .filter(|(id, turns)| *turns || loop_counterclockwise(sketch, *id))
        .map(|(id, _)| id);
    chains(&curves, &joins(&curves))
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
        .chain(outward)
        .collect()
}

/// Adds the copies of the end points of curve `at` that `placed` lacks, each curve moving `moved` along its own left normal.
fn sides_of(
    plan: &mut OffsetPlan,
    placed: &mut HashSet<Uuid>,
    curves: &[Curve],
    joins: &Joins,
    at: usize,
    moved: &[f64],
) {
    let curve = &curves[at];
    for end in 0..2 {
        let End { point, key, .. } = curve.ends[end];
        if !placed.insert(key) {
            continue;
        }
        let def = match joins[at][end] {
            None => curve.moved_end(end, moved[at]),
            Some((other, other_end)) => {
                let next = &curves[other];
                let (a, b) = (curve.ends[end].out, next.ends[other_end].out);
                if -math::mul_add(a.0, b.0, a.1 * b.1) >= TANGENT_COS {
                    if next.rank() > curve.rank() {
                        let mut def = next.moved_end(other_end, moved[other]);
                        if let OffsetPoint::Radial { base, .. } = &mut def {
                            *base = point;
                        }
                        def
                    } else {
                        curve.moved_end(end, moved[at])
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
        if let Some((other, other_end)) = joins[at][end] {
            let twin = curves[other].ends[other_end].key;
            if placed.insert(twin) {
                plan.points.push((twin, def));
            }
        }
    }
}

/// Twice the signed area a closed chain encloses, positive when it runs counterclockwise.
fn enclosed_area(sketch: &Sketch, curves: &[Curve], chain: &[(usize, bool)]) -> f64 {
    let mut outline: Vec<Point2D> = Vec::new();
    let mut segments = 0.0;
    for &(at, ahead) in chain {
        let curve = &curves[at];
        outline.push(curve.ends[usize::from(!ahead)].at);
        if curve.shape == Shape::Free {
            let own = MovedCurve::of(sketch, curve.id, 0.0);
            let mut between = own.map_or_else(Vec::new, |own| places(&own));
            if !ahead {
                between.reverse();
            }
            outline.extend(between);
        }
        let center = match curve.shape {
            Shape::Arc(center) => sketch.point_position(center),
            Shape::Line | Shape::Free => None,
        };
        if let Some(center) = center {
            let (s, e) = (curve.ends[0].at, curve.ends[1].at);
            let start = math::atan2(s.y - center.y, s.x - center.x);
            let sweep = (math::atan2(e.y - center.y, e.x - center.x) - start)
                .rem_euclid(std::f64::consts::TAU);
            let radius = s.distance(center);
            // The endpoint polygon counts the chord. Add twice the area between it and the arc.
            let segment = radius * radius * (sweep - math::sin(sweep));
            segments += if ahead { segment } else { -segment };
        }
    }
    area_of(&outline) + segments
}

/// Twice the signed area `outline` encloses, positive when it runs counterclockwise.
fn area_of(outline: &[Point2D]) -> f64 {
    outline
        .iter()
        .zip(outline.iter().cycle().skip(1))
        .map(|(a, b)| math::mul_add(a.x, b.y, -(b.x * a.y)))
        .sum()
}

impl OffsetPlan {
    /// Where each copied end point lies, from the source positions in `sketch`.
    pub fn positions(&self, sketch: &Sketch) -> HashMap<Uuid, Point2D> {
        let by_id = sketch.by_id();
        let pos = |id: Uuid| by_id.point_position(id).map(|p| (p.x, p.y));
        let moved = self.moved_curves(sketch);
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
                    } => corner(
                        pos(near)?,
                        side_of(&by_id, &moved, first)?,
                        side_of(&by_id, &moved, second)?,
                    ),
                    OffsetPoint::End { curve, end, .. } => {
                        let curve = moved.get(&curve)?;
                        beyond(curve, end_of(curve, end))[0]
                    }
                };
                Some((*id, Point2D::new(placed.0, placed.1)))
            })
            .collect()
    }

    /// The copied splines, ellipses and projected curves, all of them without the corners.
    fn moved_curves(&self, sketch: &Sketch) -> HashMap<Uuid, MovedCurve> {
        self.free
            .iter()
            .filter_map(|(id, distance)| Some((*id, MovedCurve::of(sketch, *id, *distance)?)))
            .collect()
    }

    /// The moved curve of source `id`, and the parameters where its copy starts and ends, `None` for one that is no spline, ellipse or projected curve.
    pub fn free_copy(&self, sketch: &Sketch, id: Uuid) -> Option<(MovedCurve, [f64; 2])> {
        self.free.iter().find(|(free, _)| *free == id)?;
        let moved = self.moved_curves(sketch);
        let by_id = sketch.by_id();
        let own = moved.get(&id)?;
        let at_end = |end: bool| -> Option<f64> {
            self.points.iter().find_map(|(_, def)| {
                let OffsetPoint::Corner {
                    near,
                    first,
                    second,
                } = *def
                else {
                    return None;
                };
                let here = |c: OffsetCurve| matches!(c, OffsetCurve::Free { curve, end: e, .. } if curve == id && e == end);
                let other = if here(first) {
                    second
                } else if here(second) {
                    first
                } else {
                    return None;
                };
                let near = by_id.point_position(near)?;
                meeting((near.x, near.y), own, end, side_of(&by_id, &moved, other)?)
            })
        };
        let ends = [false, true].map(|end| at_end(end).unwrap_or_else(|| end_of(own, end)));
        Some((own.clone(), ends))
    }
}

/// The moved curve `c` where its points lie in `sketch`, `moved` holding the free ones.
fn side_of<'a>(
    sketch: &ById<'_>,
    moved: &'a HashMap<Uuid, MovedCurve>,
    c: OffsetCurve,
) -> Option<Offset<'a>> {
    let pos = |id: Uuid| sketch.point_position(id).map(|p| (p.x, p.y));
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
        OffsetCurve::Free { curve, end, .. } => Offset::Free {
            curve: moved.get(&curve)?,
            end,
        },
    })
}

/// The first source curve whose copy at `copies` turns around, shrinks to nothing or ends off its own curve where two copies miss, `None` when the offset fits.
pub fn turned_source(
    sketch: &Sketch,
    plan: &OffsetPlan,
    copies: &HashMap<Uuid, Point2D>,
    sources: &[Uuid],
) -> Option<Uuid> {
    let by_id = sketch.by_id();
    let copy = |id: Uuid| copies.get(&id).copied();
    let pos = |id: Uuid| by_id.point_position(id);
    let first_of = |list: &[(Uuid, f64)]| {
        let mut by_source = HashMap::with_capacity(list.len());
        for (id, moved) in list {
            by_source.entry(*id).or_insert(*moved);
        }
        by_source
    };
    let [radii, lines, free] = [&plan.radii, &plan.lines, &plan.free].map(|list| first_of(list));
    let delta = |id: Uuid| radii.get(&id).copied().unwrap_or(0.0);
    let off_curve =
        |gap: f64, moved: f64| gap.abs() > math::mul_add(TANGENT_SLACK, moved.abs(), OFF_CURVE);
    let projected = sketch.projected_points();
    let copy_ends = |id: Uuid, entity: SketchEntity| match projected.copy_points(id, entity) {
        SketchEntity::Line { start, end } | SketchEntity::Arc { start, end, .. } => {
            Some((copy(start)?, copy(end)?))
        }
        entity => {
            let [start, end] = free_ends(&entity)?.points()?;
            Some((copy(start)?, copy(end)?))
        }
    };
    sources.iter().copied().find(|id| match by_id.entity(*id) {
        Some(line @ SketchEntity::Line { start, end }) => {
            let (Some(a), Some(b), Some((ca, cb))) = (pos(start), pos(end), copy_ends(*id, line))
            else {
                return false;
            };
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let length = math::hypot(dx, dy);
            let moved = lines.get(id).copied().unwrap_or(0.0);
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
        Some(entity) => plan
            .free_copy(sketch, *id)
            .is_some_and(|(moved, [from, to])| {
                let gap = |param: f64, p: Point2D| {
                    let [(x, y), _] = beyond(&moved, param);
                    p.distance(Point2D::new(x, y))
                };
                let off = |gap: f64| off_curve(gap, free.get(id).copied().unwrap_or(0.0));
                moved.folds(from, to)
                    || copy_ends(*id, entity)
                        .is_some_and(|(a, b)| off(gap(from, a)) || off(gap(to, b)))
            }),
        None => false,
    })
}
