use super::{SketchOutput, WalkState, REF_TOLERANCE};
use crate::built_model::RepairTransactionHint;
use crate::operation::datum::DatumPlane;
use crate::operation::sketch::{
    compute_regions, Point2D, ResolvedFrame, Sketch, SketchChange, SketchEntity, SketchPlane,
    SketchPoint,
};
use crate::operation::Operation;
use occara::geom::Point;
use occara::shape::Edge;
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_datum(&mut self, step_id: Uuid, datum: &DatumPlane) {
        match self.resolve_sketch_plane(&datum.base) {
            Ok(frame) => {
                self.datum_frames
                    .insert(step_id, frame.offset(datum.offset));
            }
            Err(message) => self.fail(step_id, &message),
        }
    }

    // Empty sketches still resolve their frame: the viewport needs it to
    // place the very first entity.
    pub(super) fn apply_sketch(&mut self, step_id: Uuid, sketch: &Sketch, solve: bool) {
        let frame = match self.resolve_sketch_plane(&sketch.plane) {
            Ok(frame) => frame,
            Err(message) => {
                if matches!(sketch.plane, SketchPlane::Face { .. }) {
                    self.fail_repairable(step_id, &message, RepairTransactionHint::SketchPlaneFace);
                } else {
                    self.fail(step_id, &message);
                }
                return;
            }
        };
        let sketch = &self.resolve_projected_edges(step_id, sketch, &frame, solve);
        // A failed region build still outputs the sketch, so the drawn
        // curves stay visible while the user repairs them.
        let regions = match compute_regions(step_id, sketch, &frame) {
            Ok(regions) => regions,
            Err(e) => {
                self.fail(step_id, &e.to_string());
                Vec::new()
            }
        };
        let lines = sketch
            .entities
            .iter()
            .filter_map(|(id, entity)| {
                let SketchEntity::Line { start, end } = entity else {
                    return None;
                };
                let a = sketch.points.iter().find(|(pid, _)| pid == start)?.1.pos;
                let b = sketch.points.iter().find(|(pid, _)| pid == end)?.1.pos;
                Some((*id, (a, b)))
            })
            .collect();
        let entity_edges = sketch
            .entities
            .iter()
            .filter_map(|(id, entity)| Some((*id, entity_edge(entity, &sketch.points, &frame)?)))
            .collect();
        // A sketch without enclosed areas (open curves) is normal.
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

    /// Fixes projected edges at their projected positions, then re-solves the sketch when `solve`.
    fn resolve_projected_edges(
        &mut self,
        step: Uuid,
        sketch: &Sketch,
        frame: &ResolvedFrame,
        solve: bool,
    ) -> Sketch {
        let mut out = sketch.clone();
        for i in 0..out.entities.len() {
            let (id, SketchEntity::ProjectedEdge { reference }) = &out.entities[i] else {
                continue;
            };
            let id = *id;
            let resolved = self.names.resolve_ref(reference, REF_TOLERANCE);
            let edge = match resolved.as_slice() {
                [single] => single.as_edge(),
                _ => None,
            };
            let Some(edge) = edge else {
                self.fail_repairable(
                    step,
                    "A projected edge reference could not be resolved after rebuilding.",
                    RepairTransactionHint::ProjectedEdge,
                );
                continue;
            };
            match project_edge(&edge, frame, id) {
                Ok(Some((points, entity))) => {
                    out.points.extend(
                        points
                            .into_iter()
                            .map(|(pid, pos)| (pid, SketchPoint { pos, fixed: true })),
                    );
                    out.entities[i].1 = entity;
                }
                // An edge seen end-on projects to a single point and draws nothing.
                Ok(None) => {}
                Err(message) => self.fail(step, message),
            }
        }
        if solve && !out.constraints.is_empty() {
            let solved = crate::operation::sketch_solve::solve_sketch(&out, None);
            if solved.status == sketch_solver::SolveStatus::Converged {
                for (id, pos) in solved.positions {
                    out.apply_change(SketchChange::MovePoint { id, pos });
                }
                for (id, radius) in solved.radii {
                    out.apply_change(SketchChange::SetCircleRadius { id, radius });
                }
            } else if sketch.has_projections() {
                self.fail(
                    step,
                    "The sketch constraints no longer solve with its projected geometry.",
                );
            } else {
                self.fail(
                    step,
                    "The sketch constraints do not solve with these dimension values.",
                );
            }
        }
        out
    }
}

/// Fixed points and the entity a projected edge resolves to.
type Projection = (Vec<(Uuid, Point2D)>, SketchEntity);

/// What a model edge projects to, `None` when it degenerates to a point.
pub fn project_edge(
    edge: &Edge,
    frame: &ResolvedFrame,
    id: Uuid,
) -> Result<Option<Projection>, &'static str> {
    use crate::operation::sketch::projected_point_ids;
    let [start_id, end_id, center_id] = projected_point_ids(id);
    let world = |p: &Point| [p.x(), p.y(), p.z()];
    let (first, last) = edge.endpoints();
    let (first, last) = (first.point(), last.point());
    let (a, b) = (frame.project(world(&first)), frame.project(world(&last)));
    if edge.is_line() {
        if (a.x - b.x).hypot(a.y - b.y) < 1e-9 {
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
    let unsupported =
        "Only straight edges and circles parallel to the sketch plane can be projected.";
    let axis = edge.circle_axis().ok_or(unsupported)?;
    let (nx, ny, nz) = axis.direction().get_components();
    let [fx, fy, fz] = frame.normal;
    if nx.mul_add(fx, ny.mul_add(fy, nz * fz)).abs() < 1.0 - 1e-9 {
        return Err(unsupported);
    }
    let center = frame.project(world(&axis.location()));
    let radius = (a.x - center.x).hypot(a.y - center.y);
    if (a.x - b.x).hypot(a.y - b.y) < 1e-9 {
        return Ok(Some((
            vec![(center_id, center)],
            SketchEntity::Circle {
                center: center_id,
                radius,
            },
        )));
    }
    // An arc's centroid lies on the bisector of its sweep, so it tells the
    // counterclockwise order of the endpoints.
    let mid = frame.project(world(&edge.centroid()));
    let a0 = (a.y - center.y).atan2(a.x - center.x);
    let a1 = (b.y - center.y).atan2(b.x - center.x);
    let bisector = (a1 - a0).rem_euclid(std::f64::consts::TAU).mul_add(0.5, a0);
    let ccw = bisector
        .cos()
        .mul_add(mid.x - center.x, bisector.sin() * (mid.y - center.y))
        > 0.0;
    let (s, e) = if ccw { (a, b) } else { (b, a) };
    Ok(Some((
        vec![(center_id, center), (start_id, s), (end_id, e)],
        SketchEntity::Arc {
            center: center_id,
            start: start_id,
            end: end_id,
        },
    )))
}

/// World-space B-Rep edge of one raw sketch entity, `None` when degenerate.
fn entity_edge(
    entity: &SketchEntity,
    points: &[(Uuid, crate::operation::sketch::SketchPoint)],
    frame: &ResolvedFrame,
) -> Option<Edge> {
    use std::f64::consts::TAU;
    let pos = |id: &Uuid| points.iter().find(|(pid, _)| pid == id).map(|(_, p)| p.pos);
    match entity {
        SketchEntity::Line { start, end } => {
            let (a, b) = (pos(start)?, pos(end)?);
            ((a.x - b.x).hypot(a.y - b.y) > 1e-12)
                .then(|| Edge::line(&frame.lift(a), &frame.lift(b)))
        }
        SketchEntity::Circle { center, radius } => {
            let c = pos(center)?;
            (*radius > 1e-12).then(|| Edge::circle(&frame.lift(c), &frame.normal_dir(), *radius))
        }
        SketchEntity::ProjectedEdge { .. } => None,
        SketchEntity::Arc { center, start, end } => {
            let (c, s, e) = (pos(center)?, pos(start)?, pos(end)?);
            let radius = (s.x - c.x).hypot(s.y - c.y);
            if radius <= 1e-12 {
                return None;
            }
            let a0 = (s.y - c.y).atan2(s.x - c.x);
            let a1 = (e.y - c.y).atan2(e.x - c.x);
            let sweep = (a1 - a0).rem_euclid(TAU);
            if sweep <= 1e-9 || sweep >= TAU - 1e-9 {
                return None;
            }
            let mid_angle = sweep.mul_add(0.5, a0);
            let m = Point2D::new(
                radius.mul_add(mid_angle.cos(), c.x),
                radius.mul_add(mid_angle.sin(), c.y),
            );
            Some(Edge::arc_of_circle(
                &frame.lift(s),
                &frame.lift(m),
                &frame.lift(e),
            ))
        }
    }
}
