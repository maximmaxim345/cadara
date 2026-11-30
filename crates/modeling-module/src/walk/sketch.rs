use super::{SketchOutput, WalkState};
use crate::operation::datum::DatumPlane;
use crate::operation::sketch::{
    compute_regions, projected_point_ids, Point2D, ResolvedFrame, Sketch, SketchEntity, SketchPoint,
};
use crate::step_error::{ProjectionError, SketchError, StepWarning};
use crate::topo::name::SubshapeKind;
use nalgebra::{Point3, Vector3};
use occara::geom::Point;
use occara::shape::{Edge, Shape, Vertex};
use std::collections::HashSet;
use std::f64::consts::TAU;
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_datum(&mut self, step_id: Uuid, datum: &DatumPlane) {
        match self.resolve_sketch_plane(&datum.base) {
            Ok(frame) => {
                self.datum_frames
                    .insert(step_id, frame.offset(datum.offset));
            }
            Err(e) => self.fail(step_id, e),
        }
    }

    // Empty sketches still resolve their frame: the viewport needs it to
    // place the very first entity.
    pub(super) fn apply_sketch(&mut self, step_id: Uuid, sketch: &Sketch, solve: bool) {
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
        let regions = match compute_regions(step_id, sketch, &frame) {
            Ok(regions) => regions,
            Err(e) => {
                self.fail(step_id, SketchError::Regions(e));
                Vec::new()
            }
        };
        if crate::profile::chain_crosses_itself(sketch) {
            self.warnings.push(StepWarning {
                step: step_id,
                message: "The profile crosses itself, check its dimensions.".into(),
                accept: None,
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
            SketchOutput {
                frame,
                sketch: sketch.clone(),
                regions,
                lines,
                entity_edges,
            },
        );
    }

    /// Fixes projected edges and vertices at their projected positions, then re-solves the sketch when `solve`.
    /// An edge end on a point another projection put there takes that point, unless the sketch refers to its own.
    fn resolve_projected_edges(
        &mut self,
        step: Uuid,
        sketch: &Sketch,
        frame: &ResolvedFrame,
        solve: bool,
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
                let shape = self.names.resolve_single(reference);
                if let Some(vertex) = shape.and_then(Shape::as_vertex) {
                    let (pid, pos) = project_vertex(&vertex, frame, *id);
                    ends.push((pid, pos));
                    out.points.push((pid, SketchPoint { pos, fixed: true }));
                    continue;
                }
                let Some(edge) = shape.and_then(Shape::as_edge) else {
                    self.fail(step, SketchError::MissingProjection);
                    continue;
                };
                match project_edge(&edge, frame, *id) {
                    Ok(Some((points, mut projected))) => {
                        let center = projected_point_ids(*id)[2];
                        for (pid, pos) in points {
                            let is_end = pid != center;
                            let shared = ends
                                .iter()
                                .find(|(_, at)| at.distance(pos) <= SAME_POINT)
                                .filter(|_| is_end && !used.contains(&pid));
                            if let Some((shared, _)) = shared {
                                if let SketchEntity::Line { start, end }
                                | SketchEntity::Arc { start, end, .. } = &mut projected
                                {
                                    for point in [start, end] {
                                        if *point == pid {
                                            *point = *shared;
                                        }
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
        let patterns: Vec<Uuid> = out.patterns.iter().map(|(id, _)| *id).collect();
        out.place_copies(&patterns);
        if solve && !out.constraints.is_empty() {
            let solved = crate::operation::sketch_solve::solve_typed(&out);
            if solved.status == sketch_solver::SolveStatus::Converged {
                crate::operation::sketch_solve::apply_solution(&mut out, &solved);
            } else if sketch.has_projections() {
                self.fail(step, SketchError::ProjectionsUnsolved);
            } else {
                self.fail(step, SketchError::Unsolved);
            }
        }
        out
    }
}

/// Projected points closer than this are one, every projection of a model vertex lands on the same spot.
const SAME_POINT: f64 = 1e-9;

/// Fixed points and the entity a projected edge resolves to.
type Projection = (Vec<(Uuid, Point2D)>, SketchEntity);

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
    let (first, last) = edge.endpoints();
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
    let axis = edge.circle_axis().ok_or(ProjectionError::Unsupported)?;
    let (nx, ny, nz) = axis.direction().get_components();
    if Vector3::new(nx, ny, nz).dot(&frame.normal).abs() < 1.0 - 1e-9 {
        return Err(ProjectionError::Unsupported);
    }
    let center = frame.project(world(&axis.location()));
    if a.distance(b) < 1e-9 {
        return Ok(Some(circle(ids, center, a.distance(center))));
    }
    // An arc's centroid lies on the bisector of its sweep, so it tells the
    // counterclockwise order of the endpoints.
    let mid = frame.project(world(&edge.centroid().ok_or(ProjectionError::Unsupported)?));
    Ok(Some(arc(ids, center, a, b, mid)))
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
            (a.distance(b) > 1e-12).then(|| Edge::line(&frame.lift(a), &frame.lift(b)))
        }
        SketchEntity::Circle { center, radius } => {
            let c = pos(center)?;
            (*radius > 1e-12).then(|| Edge::circle(&frame.lift(c), &frame.normal_dir(), *radius))
        }
        SketchEntity::Projected { .. } => None,
        SketchEntity::Arc { start, end, .. } => {
            let (s, e) = (pos(start)?, pos(end)?);
            let arc = ArcSpan::of(entity, sketch)?;
            let m = arc.at(arc.sweep.mul_add(0.5, arc.start_angle));
            Some(Edge::arc_of_circle(
                &frame.lift(s),
                &frame.lift(m),
                &frame.lift(e),
            ))
        }
    }
}

/// An arc's circle and its counterclockwise span from the start point.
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
