use super::projected_curve::fixed_curve;
use super::{SketchOutput, WalkState};
use crate::free_curve::Chain;
use crate::operation::sketch::{
    compute_regions, oval_edge, oval_start_id, projected_axis_id, projected_point_ids, spline_edge,
    Point2D, ResolvedFrame, Sketch, SketchEntity, SketchPoint,
};
use crate::operation::sketch_pattern::{OFFSET_TOO_LARGE, TOO_MANY_COPIES};
use crate::operation::sketch_solve::{apply_solution_from, sketch_definition, solve_typed};
use crate::oval::{squeezed, OvalPart};
use crate::persistent_data::Step;
use crate::step_error::{ProjectionError, SketchError, StepWarning};
use crate::topo::name::SubshapeKind;
use nalgebra::{Point3, Vector3};
use occara::geom::Point;
use occara::shape::{Edge, Shape, Vertex};
use sketch_solver::SolveStatus;
use std::collections::HashSet;
use std::f64::consts::TAU;
use std::sync::Arc;
use uuid::Uuid;

/// What the walk solves a sketch again for.
#[derive(Debug, Clone, Copy)]
pub(super) enum Solve {
    /// The model or the parameters it follows.
    Follows,
    /// Edits made apart.
    Merged,
}

impl Solve {
    /// What the walk solves the sketch `step` again for, `None` when it builds as stored.
    pub(super) fn of(step: &Step) -> Option<Self> {
        let solve = if step.merged {
            Self::Merged
        } else {
            Self::Follows
        };
        step.solves_in_walk().then_some(solve)
    }
}

impl WalkState<'_> {
    // Empty sketches still resolve their frame: the viewport needs it to
    // place the very first entity.
    pub(super) fn apply_sketch(&mut self, step_id: Uuid, sketch: &Sketch, solve: Option<Solve>) {
        let frame = match self.resolve_sketch_plane(&sketch.plane) {
            Ok(frame) => frame,
            Err(e) => {
                self.fail(step_id, SketchError::Plane(e));
                return;
            }
        };
        let sketch = &self.resolve_projected_edges(step_id, sketch, &frame, solve);
        // A failed region build still outputs the sketch, so the drawn
        // curves stay visible while the user repairs them.
        let regions = match compute_regions(step_id, sketch, &frame, self.sources) {
            Ok(regions) => regions,
            Err(e) => {
                self.fail(step_id, SketchError::Regions(e));
                Vec::new()
            }
        };
        for error in sketch.font_errors(self.sources) {
            self.fail(step_id, error);
        }
        if crate::profile::chain_crosses_itself(sketch) {
            self.warnings.push(StepWarning {
                step: step_id,
                message: "The profile crosses itself, check its dimensions.".into(),
                accept: vec![],
                pick_again: None,
            });
        }
        if sketch
            .patterns
            .iter()
            .any(|(id, _)| sketch.offset_too_large(*id).is_some())
        {
            self.warnings.push(StepWarning {
                step: step_id,
                message: OFFSET_TOO_LARGE.into(),
                accept: vec![],
                pick_again: None,
            });
        }
        if sketch.too_many_copies() {
            self.warnings.push(StepWarning {
                step: step_id,
                message: TOO_MANY_COPIES.into(),
                accept: vec![],
                pick_again: None,
            });
        }
        let lines = sketch
            .entities
            .iter()
            .filter_map(|(id, entity)| {
                let SketchEntity::Line { start, end } = entity else {
                    return None;
                };
                let a = sketch.point_position(*start)?;
                let b = sketch.point_position(*end)?;
                Some((*id, (a, b)))
            })
            .collect();
        let entity_edges = sketch
            .entities
            .iter()
            .filter_map(|(id, entity)| Some((*id, entity_edge(entity, sketch, &frame)?)))
            .collect();
        self.sketch_outputs.insert(
            step_id,
            Arc::new(SketchOutput {
                frame,
                sketch: sketch.clone(),
                regions,
                lines,
                entity_edges,
            }),
        );
    }

    /// Fixes projected edges and vertices at their projected positions, then solves the sketch again for `solve`.
    /// An edge end on a point another projection put there takes that point, unless the sketch refers to its own.
    fn resolve_projected_edges(
        &mut self,
        step: Uuid,
        sketch: &Sketch,
        frame: &ResolvedFrame,
        solve: Option<Solve>,
    ) -> Sketch {
        let mut out = sketch.clone();
        let used: HashSet<Uuid> = sketch
            .constraints
            .iter()
            .flat_map(|(_, c)| c.refs())
            .chain(
                sketch
                    .patterns
                    .iter()
                    .flat_map(|(_, p)| p.kind.references()),
            )
            .chain(sketch.polygons.iter().map(|(_, p)| p.center))
            .collect();
        let mut ends: Vec<(Uuid, Point2D)> = Vec::new();
        // Vertices first, so an edge ending at a projected vertex takes its point.
        for vertices in [true, false] {
            for (id, entity) in &mut out.entities {
                let SketchEntity::Projected { reference } = entity else {
                    continue;
                };
                if (reference.name.kind == SubshapeKind::Vertex) != vertices {
                    continue;
                }
                let shape = self.names.resolve_nearest(reference);
                if let Some(vertex) = shape.and_then(Shape::as_vertex) {
                    let (pid, pos) = project_vertex(&vertex, frame, *id);
                    ends.push((pid, pos));
                    out.points.push((pid, SketchPoint { pos, fixed: true }));
                    continue;
                }
                let Some(edge) = shape.and_then(Shape::as_edge) else {
                    self.fail(step, SketchError::MissingProjection { entity: *id });
                    continue;
                };
                match project_edge(&edge, frame, *id) {
                    Ok(Some((points, mut projected))) => {
                        let [first, last, _] = projected_point_ids(*id);
                        for (pid, pos) in points {
                            let is_end = pid == first || pid == last;
                            let shared = ends
                                .iter()
                                .find(|(_, at)| at.distance(pos) <= SAME_POINT)
                                .filter(|_| is_end && !used.contains(&pid));
                            if let Some((shared, _)) = shared {
                                let ends = match &mut projected {
                                    SketchEntity::Line { start, end }
                                    | SketchEntity::Arc { start, end, .. }
                                    | SketchEntity::EllipticalArc { start, end, .. } => {
                                        vec![start, end]
                                    }
                                    SketchEntity::Curve(curve) => {
                                        curve.ends.iter_mut().flatten().collect()
                                    }
                                    _ => vec![],
                                };
                                for point in ends {
                                    if *point == pid {
                                        *point = *shared;
                                    }
                                }
                                continue;
                            }
                            if is_end {
                                ends.push((pid, pos));
                            }
                            out.points.push((pid, SketchPoint { pos, fixed: true }));
                        }
                        *entity = projected;
                    }
                    // An edge seen end-on projects to a single point and draws nothing.
                    Ok(None) => {}
                    Err(e) => self.fail(step, SketchError::Projection(e)),
                }
            }
        }
        // Copies of projected geometry get their positions once the projections resolve.
        out.place_derived(sketch);
        if let Some(solve) = solve.filter(|_| !out.constraints.is_empty()) {
            let error = match (solve_moved(&mut out, sketch), solve) {
                (SolveStatus::Converged, _) => return out,
                (SolveStatus::TooLarge, _) => SketchError::TooLarge,
                (_, Solve::Merged) if sketch_definition(&out).conflicts.is_empty() => {
                    SketchError::MergeUnsolved
                }
                (_, Solve::Merged) => SketchError::MergeContradicts,
                (_, Solve::Follows) if sketch.has_projections() => SketchError::ProjectionsUnsolved,
                (_, Solve::Follows) => SketchError::Unsolved,
            };
            self.fail(step, error);
        }
        out
    }
}

/// Solves `sketch` after its projections or values moved, leaving it in place on failure.
/// `stored` is the sketch as saved.
fn solve_moved(sketch: &mut Sketch, stored: &Sketch) -> SolveStatus {
    let joins = sketch.projected_offset_plans();
    let solve = |sketch: &mut Sketch| {
        let solved = solve_typed(sketch);
        if solved.status == SolveStatus::Converged {
            // External tangency can satisfy the equations with a negative radius.
            // Offset copies have their own collapse warning when placed from the source.
            if solved.radii.iter().any(|(id, radius)| {
                *radius < 0.0
                    && matches!(stored.entity(*id), Some(SketchEntity::Circle { .. }))
                    && stored.pattern_copy(*id).is_none()
            }) {
                return SolveStatus::Inconsistent;
            }
            apply_solution_from(sketch, &solved, stored);
        }
        solved.status
    };
    // A drawn curve that followed a moved projection joins it in an offset only once solved.
    let status = solve(sketch);
    if status == SolveStatus::Converged && sketch.projected_offset_plans() != joins {
        return solve(sketch);
    }
    status
}

/// Projected points closer than this are one, every projection of a model vertex lands on the same spot.
const SAME_POINT: f64 = 1e-9;

/// Fixed points and the entity a projected edge resolves to.
pub(super) type Projection = (Vec<(Uuid, Point2D)>, SketchEntity);

/// The fixed point a model vertex projects to as the projection `id`.
#[must_use]
pub fn project_vertex(vertex: &Vertex, frame: &ResolvedFrame, id: Uuid) -> (Uuid, Point2D) {
    let p = vertex.point();
    (
        crate::operation::sketch::projected_point_ids(id)[0],
        frame.project(Point3::new(p.x(), p.y(), p.z())),
    )
}

/// What a model edge projects to, `None` when it degenerates to a point.
pub fn project_edge(
    edge: &Edge,
    frame: &ResolvedFrame,
    id: Uuid,
) -> Result<Option<Projection>, ProjectionError> {
    let ids = projected_point_ids(id);
    let [start_id, end_id, _] = ids;
    let world = |p: &Point| Point3::new(p.x(), p.y(), p.z());
    let (first, last) = edge.endpoints().ok_or(ProjectionError::Unsupported)?;
    let (first, last) = (first.point(), last.point());
    let (a, b) = (frame.project(world(&first)), frame.project(world(&last)));
    if edge.is_line() {
        if a.distance(b) < 1e-9 {
            return Ok(None);
        }
        return Ok(Some((
            vec![(start_id, a), (end_id, b)],
            SketchEntity::Line {
                start: start_id,
                end: end_id,
            },
        )));
    }
    if let Some(axis) = edge.circle_axis().filter(|axis| {
        let (nx, ny, nz) = axis.direction().get_components();
        Vector3::new(nx, ny, nz).dot(&frame.normal).abs() >= 1.0 - 1e-9
    }) {
        let center = frame.project(world(&axis.location()));
        if a.distance(b) < 1e-9 {
            return Ok(Some(circle(ids, center, a.distance(center))));
        }
        // An arc's centroid lies on the bisector of its sweep, so it tells the
        // counterclockwise order of the endpoints.
        let mid = frame.project(world(&edge.centroid().ok_or(ProjectionError::Unsupported)?));
        return Ok(Some(arc(ids, center, a, b, mid)));
    }
    let Some(samples) = edge.sample(SAMPLES) else {
        return Ok(None);
    };
    let samples: Vec<Point2D> = samples.iter().map(|p| frame.project(world(p))).collect();
    recognize(&samples, a, b, ids).or_else(|_| {
        squeezed_edge(edge, frame, &samples, [a, b], id).map_or_else(
            || fixed_curve(edge, frame, [a, b], id),
            |projection| Ok(Some(projection)),
        )
    })
}

/// The ellipse a circle or ellipse from `a` to `b` projects to, `None` for another curve.
fn squeezed_edge(
    edge: &Edge,
    frame: &ResolvedFrame,
    samples: &[Point2D],
    [a, b]: [Point2D; 2],
    id: Uuid,
) -> Option<Projection> {
    let [center, x, y] = edge
        .ellipse_axes()?
        .map(|p| frame.project(Point3::new(p.x(), p.y(), p.z())));
    let from_center = |p: Point2D| Point2D::new(p.x - center.x, p.y - center.y);
    let oval = squeezed(center, from_center(x), from_center(y))?;
    let [start_id, end_id, center_id] = projected_point_ids(id);
    let major = projected_axis_id(id);
    let at = oval.at(0.0);
    let [_, minor] = oval.radii();
    let mut points = vec![(center_id, center), (major, at)];
    if a.distance(b) < 1e-9 {
        // The long axis runs round as the model turns, while the start stays on the same place of the edge.
        points.push((oval_start_id(major), a));
        let entity = SketchEntity::Ellipse {
            center: center_id,
            major,
            minor,
        };
        return Some((points, entity));
    }
    // The middle sample lies between the ends on the way the edge takes.
    let turn = |p: Point2D| (oval.toward(p) - oval.toward(a)).rem_euclid(TAU);
    let (start, end) = if turn(samples[samples.len() / 2]) < turn(b) {
        (a, b)
    } else {
        (b, a)
    };
    points.extend([(start_id, start), (end_id, end)]);
    let entity = SketchEntity::EllipticalArc {
        center: center_id,
        major,
        minor,
        start: start_id,
        end: end_id,
    };
    Some((points, entity))
}

/// Points taken along an edge that is neither a line nor a circle facing the sketch plane.
const SAMPLES: usize = 129;

/// How far, in model units, a sampled point may lie off the line it is recognized as.
const LINE_TOLERANCE: f64 = 1e-6;

/// How far a sampled point may lie off the circle it is recognized as, as a fraction of how far
/// the curve bows away from a line.
const CIRCLE_TOLERANCE: f64 = 1e-5;

/// How far, in model units, a sampled point may always lie off the circle it is recognized as,
/// well above the kernel's spline approximation of a true arc.
const CIRCLE_NOISE: f64 = 1e-6;

/// The line, circle or arc through the projected `samples` of an edge from `a` to `b`.
fn recognize(
    samples: &[Point2D],
    a: Point2D,
    b: Point2D,
    ids: [Uuid; 3],
) -> Result<Option<Projection>, ProjectionError> {
    let origin = samples[0];
    let far = samples
        .iter()
        .copied()
        .max_by(|p, q| origin.distance(*p).total_cmp(&origin.distance(*q)))
        .expect("an edge has samples");
    let reach = origin.distance(far);
    if reach < LINE_TOLERANCE {
        return Ok(None);
    }
    let direction = ((far.x - origin.x) / reach, (far.y - origin.y) / reach);
    let bulge = samples
        .iter()
        .map(|p| {
            (p.x - origin.x)
                .mul_add(-direction.1, (p.y - origin.y) * direction.0)
                .abs()
        })
        .fold(0.0, f64::max);
    if bulge <= LINE_TOLERANCE {
        return Ok(line(samples, a, b, origin, direction, ids));
    }
    let (center, radius) = fit_circle(samples);
    if samples
        .iter()
        .any(|p| (p.distance(center) - radius).abs() > CIRCLE_NOISE.max(CIRCLE_TOLERANCE * bulge))
    {
        return Err(ProjectionError::Unsupported);
    }
    let sweep = turn(samples, center).ok_or(ProjectionError::Unsupported)?;
    if a.distance(b) < 1e-9 {
        return if (sweep.abs() - TAU).abs() < 1e-6 {
            Ok(Some(circle(ids, center, a.distance(center))))
        } else {
            Err(ProjectionError::Unsupported)
        };
    }
    if sweep.abs() >= TAU {
        return Err(ProjectionError::Unsupported);
    }
    // Keep the center equally far from both ends, as an arc entity measures its radius at either.
    let (mx, my) = (a.x.midpoint(b.x), a.y.midpoint(b.y));
    let chord = a.distance(b);
    let normal = ((a.y - b.y) / chord, (b.x - a.x) / chord);
    let offset = (center.x - mx).mul_add(normal.0, (center.y - my) * normal.1);
    let center = Point2D::new(offset.mul_add(normal.0, mx), offset.mul_add(normal.1, my));
    let middle = sweep.mul_add(0.5, (a.y - center.y).atan2(a.x - center.x));
    let radius = a.distance(center);
    let mid = Point2D::new(
        radius.mul_add(middle.cos(), center.x),
        radius.mul_add(middle.sin(), center.y),
    );
    Ok(Some(arc(ids, center, a, b, mid)))
}

/// The signed angle `samples` turn about `center`, `None` unless they turn one way only.
fn turn(samples: &[Point2D], center: Point2D) -> Option<f64> {
    let angle = |p: &Point2D| (p.y - center.y).atan2(p.x - center.x);
    let steps: Vec<f64> = samples
        .windows(2)
        .map(|w| {
            let step = (angle(&w[1]) - angle(&w[0])).rem_euclid(TAU);
            if step > std::f64::consts::PI {
                step - TAU
            } else {
                step
            }
        })
        .collect();
    (steps.iter().all(|s| *s > 0.0) || steps.iter().all(|s| *s < 0.0)).then(|| steps.iter().sum())
}

/// The segment covered by `samples` lying along `direction` through `origin`, kept running from
/// `a` to `b` unless the edge turns back beyond them.
fn line(
    samples: &[Point2D],
    a: Point2D,
    b: Point2D,
    origin: Point2D,
    direction: (f64, f64),
    ids: [Uuid; 3],
) -> Option<Projection> {
    let [start_id, end_id, _] = ids;
    let along = |p: Point2D| (p.x - origin.x).mul_add(direction.0, (p.y - origin.y) * direction.1);
    let at = |t: f64| {
        Point2D::new(
            t.mul_add(direction.0, origin.x),
            t.mul_add(direction.1, origin.y),
        )
    };
    let (lowest, highest) = extremes(&samples.iter().map(|p| along(*p)).collect::<Vec<_>>());
    let (ta, tb) = (along(a), along(b));
    let (low, high) = if ta <= tb { (a, b) } else { (b, a) };
    let low = if lowest < ta.min(tb) - LINE_TOLERANCE {
        at(lowest)
    } else {
        low
    };
    let high = if highest > ta.max(tb) + LINE_TOLERANCE {
        at(highest)
    } else {
        high
    };
    if low.distance(high) < LINE_TOLERANCE {
        return None;
    }
    let (start, end) = if ta <= tb { (low, high) } else { (high, low) };
    Some((
        vec![(start_id, start), (end_id, end)],
        SketchEntity::Line {
            start: start_id,
            end: end_id,
        },
    ))
}

/// The lowest and highest of `values` sampled evenly along a smooth curve, an extreme between
/// samples taken from the parabola through its three nearest.
fn extremes(values: &[f64]) -> (f64, f64) {
    let refine = |i: usize| {
        if i == 0 || i + 1 == values.len() {
            return values[i];
        }
        let (y0, y1, y2) = (values[i - 1], values[i], values[i + 1]);
        let curvature = 2.0f64.mul_add(-y1, y0 + y2);
        if curvature.abs() < 1e-15 {
            return y1;
        }
        y1 - (y0 - y2).powi(2) / (8.0 * curvature)
    };
    let index = |better: fn(f64, f64) -> bool| {
        (0..values.len())
            .reduce(|best, i| {
                if better(values[i], values[best]) {
                    i
                } else {
                    best
                }
            })
            .expect("an edge has samples")
    };
    (
        refine(index(|v, best| v < best)),
        refine(index(|v, best| v > best)),
    )
}

/// The least squares circle through `points`, as its center and radius.
fn fit_circle(points: &[Point2D]) -> (Point2D, f64) {
    #[allow(clippy::cast_precision_loss)]
    let n = points.len() as f64;
    let mx = points.iter().map(|p| p.x).sum::<f64>() / n;
    let my = points.iter().map(|p| p.y).sum::<f64>() / n;
    let (mut suu, mut svv, mut suv, mut ru, mut rv) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for p in points {
        let (u, v) = (p.x - mx, p.y - my);
        let r = u.mul_add(u, v * v);
        suu = u.mul_add(u, suu);
        svv = v.mul_add(v, svv);
        suv = u.mul_add(v, suv);
        ru = u.mul_add(r, ru);
        rv = v.mul_add(r, rv);
    }
    let det = suu.mul_add(svv, -suv * suv);
    let uc = 0.5 * ru.mul_add(svv, -rv * suv) / det;
    let vc = 0.5 * suu.mul_add(rv, -suv * ru) / det;
    let radius = (suu + svv).mul_add(1.0 / n, uc.mul_add(uc, vc * vc)).sqrt();
    (Point2D::new(uc + mx, vc + my), radius)
}

fn circle(ids: [Uuid; 3], center: Point2D, radius: f64) -> Projection {
    let [_, _, center_id] = ids;
    (
        vec![(center_id, center)],
        SketchEntity::Circle {
            center: center_id,
            radius,
        },
    )
}

/// The arc about `center` between `a` and `b` that passes `mid`.
fn arc(ids: [Uuid; 3], center: Point2D, a: Point2D, b: Point2D, mid: Point2D) -> Projection {
    let [start_id, end_id, center_id] = ids;
    let a0 = (a.y - center.y).atan2(a.x - center.x);
    let a1 = (b.y - center.y).atan2(b.x - center.x);
    let bisector = (a1 - a0).rem_euclid(std::f64::consts::TAU).mul_add(0.5, a0);
    let ccw = bisector
        .cos()
        .mul_add(mid.x - center.x, bisector.sin() * (mid.y - center.y))
        > 0.0;
    let (s, e) = if ccw { (a, b) } else { (b, a) };
    (
        vec![(center_id, center), (start_id, s), (end_id, e)],
        SketchEntity::Arc {
            center: center_id,
            start: start_id,
            end: end_id,
        },
    )
}

/// World-space B-Rep edge of one raw sketch entity, `None` when degenerate.
fn entity_edge(entity: &SketchEntity, sketch: &Sketch, frame: &ResolvedFrame) -> Option<Edge> {
    let pos = |id: &Uuid| sketch.point_position(*id);
    match entity {
        SketchEntity::Line { start, end } => {
            let (a, b) = (pos(start)?, pos(end)?);
            if a.distance(b) <= 1e-12 {
                return None;
            }
            Edge::line(&frame.lift(a), &frame.lift(b)).ok()
        }
        SketchEntity::Circle { center, radius } => {
            let c = pos(center)?;
            if *radius <= 1e-12 {
                return None;
            }
            Edge::circle(&frame.lift(c), &frame.normal_dir(), *radius).ok()
        }
        SketchEntity::Spline { .. } | SketchEntity::Curve(_) => {
            spline_edge(Chain::of(sketch, entity)?.pieces(), frame).ok()
        }
        SketchEntity::Ellipse { .. } | SketchEntity::EllipticalArc { .. } => {
            oval_edge(&OvalPart::of(sketch, entity)?, frame).ok()
        }
        // A text is many edges and no path or guide.
        SketchEntity::Projected { .. } | SketchEntity::Text(_) => None,
        SketchEntity::Arc { start, end, .. } => {
            let (s, e) = (pos(start)?, pos(end)?);
            let arc = ArcSpan::of(entity, sketch)?;
            let m = arc.at(arc.sweep.mul_add(0.5, arc.start_angle));
            Edge::arc_of_circle(&frame.lift(s), &frame.lift(m), &frame.lift(e)).ok()
        }
    }
}

/// An arc's circle and its counterclockwise span from the start point.
#[derive(Clone)]
pub(super) struct ArcSpan {
    pub center: Point2D,
    pub radius: f64,
    pub start_angle: f64,
    pub sweep: f64,
}

impl ArcSpan {
    /// The span of an arc entity, `None` for other entities and degenerate arcs.
    pub(super) fn of(entity: &SketchEntity, sketch: &Sketch) -> Option<Self> {
        let SketchEntity::Arc { center, start, end } = entity else {
            return None;
        };
        let pos = |id: &Uuid| sketch.point_position(*id);
        let (center, start, end) = (pos(center)?, pos(start)?, pos(end)?);
        let radius = start.distance(center);
        let start_angle = (start.y - center.y).atan2(start.x - center.x);
        let end_angle = (end.y - center.y).atan2(end.x - center.x);
        let sweep = (end_angle - start_angle).rem_euclid(TAU);
        (radius > 1e-12 && sweep > 1e-9 && sweep < TAU - 1e-9).then_some(Self {
            center,
            radius,
            start_angle,
            sweep,
        })
    }

    pub(super) fn at(&self, angle: f64) -> Point2D {
        Point2D::new(
            self.radius.mul_add(angle.cos(), self.center.x),
            self.radius.mul_add(angle.sin(), self.center.y),
        )
    }
}
