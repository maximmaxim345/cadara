//! Pure sketch-mode logic: tessellation, plane math, snapping, tools.

use modeling_module::operation::sketch::{Point2D, ResolvedFrame, Sketch, SketchEntity};
use std::f64::consts::TAU;
use uuid::Uuid;

/// Segments used to approximate a full circle in overlays.
const CIRCLE_SEGMENTS: f64 = 64.0;

/// Position of a sketch point, honoring preview overrides.
pub(crate) fn point_pos(
    sketch: &Sketch,
    id: Uuid,
    overrides: &[(Uuid, Point2D)],
) -> Option<Point2D> {
    if let Some((_, p)) = overrides.iter().find(|(i, _)| *i == id) {
        return Some(*p);
    }
    sketch.point_position(id)
}

/// Polyline for one entity, 2D sketch coordinates. Circles and arcs use 64
/// segments. `overrides` replace stored point positions and `radii` stored
/// circle radii (drag previews).
#[must_use]
pub fn tessellate_entity(
    sketch: &Sketch,
    id: Uuid,
    overrides: &[(Uuid, Point2D)],
    radii: &[(Uuid, f64)],
) -> Option<Vec<Point2D>> {
    let (_, entity) = sketch.entities.iter().find(|(i, _)| *i == id)?;
    let pos = |id: &Uuid| point_pos(sketch, *id, overrides);
    match entity {
        SketchEntity::Line { start, end } => Some(vec![pos(start)?, pos(end)?]),
        SketchEntity::Circle { center, radius } => {
            let c = pos(center)?;
            let radius = radii
                .iter()
                .find(|(i, _)| *i == id)
                .map_or(*radius, |(_, r)| *r);
            Some(arc_polyline(c, radius, 0.0, TAU))
        }
        SketchEntity::Arc { center, start, end } => {
            let (c, s, e) = (pos(center)?, pos(start)?, pos(end)?);
            let radius = (s.x - c.x).hypot(s.y - c.y);
            if radius <= 1e-12 {
                return None;
            }
            let start_angle = (s.y - c.y).atan2(s.x - c.x);
            let end_angle = (e.y - c.y).atan2(e.x - c.x);
            let sweep = (end_angle - start_angle).rem_euclid(TAU);
            Some(arc_polyline(c, radius, start_angle, sweep))
        }
        // Projected edges coincide with the model edges already drawn.
        SketchEntity::ProjectedEdge { .. } => None,
    }
}

fn arc_polyline(center: Point2D, radius: f64, start: f64, sweep: f64) -> Vec<Point2D> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let steps = ((sweep / TAU * CIRCLE_SEGMENTS).ceil() as usize).max(2);
    (0..=steps)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let angle = sweep.mul_add(i as f64 / steps as f64, start);
            Point2D::new(
                radius.mul_add(angle.cos(), center.x),
                radius.mul_add(angle.sin(), center.y),
            )
        })
        .collect()
}

use super::picking::Ray;

/// Point snap radius in logical pixels.
const POINT_SNAP_PX: f64 = 10.0;
/// Entity snap radius in logical pixels.
const ENTITY_SNAP_PX: f64 = 6.0;

/// Ray-plane intersection in sketch coordinates, `None` when parallel or
/// behind the ray origin. Inverse of the frame's `lift`.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn cursor_on_plane(ray: &Ray, frame: &ResolvedFrame) -> Option<Point2D> {
    let normal = glam::Vec3::new(
        frame.normal[0] as f32,
        frame.normal[1] as f32,
        frame.normal[2] as f32,
    );
    let origin = glam::Vec3::new(
        frame.origin[0] as f32,
        frame.origin[1] as f32,
        frame.origin[2] as f32,
    );
    let denom = normal.dot(ray.dir);
    if denom.abs() < 1e-9 {
        return None;
    }
    let t = normal.dot(origin - ray.origin) / denom;
    if t <= 0.0 {
        return None;
    }
    let p = ray.origin + ray.dir * t;
    Some(frame.project(nalgebra::Point3::new(
        f64::from(p.x),
        f64::from(p.y),
        f64::from(p.z),
    )))
}

/// Where a cursor position lands relative to existing sketch geometry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Snap {
    /// Snapped onto an existing point: auto-coincident on commit.
    Point(Uuid, Point2D),
    /// Snapped onto an entity curve: auto point-on-entity on commit.
    OnEntity(Uuid, Point2D),
    Free(Point2D),
}

impl Snap {
    /// The snapped 2D position.
    #[must_use]
    pub const fn pos(&self) -> Point2D {
        match self {
            Self::Point(_, p) | Self::OnEntity(_, p) | Self::Free(p) => *p,
        }
    }
}

fn dist2d(a: Point2D, b: Point2D) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// Closest point on an entity's curve, `None` for dangling entities.
fn closest_on_entity(sketch: &Sketch, entity: &SketchEntity, cursor: Point2D) -> Option<Point2D> {
    let pos = |id: &Uuid| point_pos(sketch, *id, &[]);
    match entity {
        SketchEntity::Line { start, end } => {
            let (a, b) = (pos(start)?, pos(end)?);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len_sq = dx.mul_add(dx, dy * dy);
            if len_sq < 1e-24 {
                return Some(a);
            }
            let t = ((cursor.x - a.x).mul_add(dx, (cursor.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
            Some(Point2D::new(dx.mul_add(t, a.x), dy.mul_add(t, a.y)))
        }
        SketchEntity::Circle { center, radius } => {
            let c = pos(center)?;
            let d = dist2d(cursor, c);
            if d < 1e-12 {
                return Some(Point2D::new(c.x + radius, c.y));
            }
            let scale = radius / d;
            Some(Point2D::new(
                (cursor.x - c.x).mul_add(scale, c.x),
                (cursor.y - c.y).mul_add(scale, c.y),
            ))
        }
        SketchEntity::Arc { center, start, end } => {
            let (c, s, e) = (pos(center)?, pos(start)?, pos(end)?);
            let radius = dist2d(s, c);
            if radius <= 1e-12 {
                return None;
            }
            let start_angle = (s.y - c.y).atan2(s.x - c.x);
            let end_angle = (e.y - c.y).atan2(e.x - c.x);
            let sweep = (end_angle - start_angle).rem_euclid(TAU);
            let cursor_angle = (cursor.y - c.y).atan2(cursor.x - c.x);
            let offset = (cursor_angle - start_angle).rem_euclid(TAU);
            if offset > sweep {
                return None;
            }
            Some(Point2D::new(
                radius.mul_add(cursor_angle.cos(), c.x),
                radius.mul_add(cursor_angle.sin(), c.y),
            ))
        }
        SketchEntity::ProjectedEdge { .. } => None,
    }
}

/// What a selecting or constraining click picks, else the origin or an axis under the cursor.
#[must_use]
pub fn pick_at(snap: &Snap, cursor: Point2D, px_per_world: f64) -> Option<SketchPick> {
    // Only picks reach the origin, entities can only reference stored points.
    let to_origin = dist2d(cursor, Point2D::default());
    let origin_wins = to_origin <= POINT_SNAP_PX / px_per_world.max(1e-9)
        && match snap {
            Snap::Point(_, pos) => to_origin < dist2d(cursor, *pos),
            Snap::OnEntity(..) | Snap::Free(_) => true,
        };
    if origin_wins {
        return Some(SketchPick::Point(ORIGIN));
    }
    let axis = if cursor.y.abs() <= cursor.x.abs() {
        (X_AXIS, cursor.y.abs())
    } else {
        (Y_AXIS, cursor.x.abs())
    };
    let axis = Some(axis)
        .filter(|(_, d)| *d <= ENTITY_SNAP_PX / px_per_world.max(1e-9))
        .filter(|(_, d)| match snap {
            Snap::Point(..) => false,
            Snap::OnEntity(_, pos) => *d < dist2d(cursor, *pos),
            Snap::Free(_) => true,
        });
    if let Some((id, _)) = axis {
        return Some(SketchPick::Entity(id));
    }
    match snap {
        Snap::Point(id, _) => Some(SketchPick::Point(*id)),
        Snap::OnEntity(id, _) => Some(SketchPick::Entity(*id)),
        Snap::Free(_) => None,
    }
}

/// Snaps a cursor position to nearby sketch geometry. Points win over
/// entities; the nearest candidate within its pixel radius wins.
#[must_use]
pub fn snap(sketch: &Sketch, cursor: Point2D, px_per_world: f64) -> Snap {
    let point_radius = POINT_SNAP_PX / px_per_world.max(1e-9);
    let best_point = sketch
        .points
        .iter()
        .map(|(id, p)| (*id, p.pos, dist2d(cursor, p.pos)))
        .filter(|(_, _, d)| *d <= point_radius)
        .min_by(|a, b| a.2.total_cmp(&b.2));
    if let Some((id, pos, _)) = best_point {
        return Snap::Point(id, pos);
    }

    let entity_radius = ENTITY_SNAP_PX / px_per_world.max(1e-9);
    let best_entity = sketch
        .entities
        .iter()
        .filter_map(|(id, e)| {
            let p = closest_on_entity(sketch, e, cursor)?;
            Some((*id, p, dist2d(cursor, p)))
        })
        .filter(|(_, _, d)| *d <= entity_radius)
        .min_by(|a, b| a.2.total_cmp(&b.2));
    if let Some((id, pos, _)) = best_entity {
        return Snap::OnEntity(id, pos);
    }
    Snap::Free(cursor)
}

use modeling_module::operation::sketch::{
    SketchChange, SketchConstraint, SketchPoint, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::session_data::SketchTool;

/// Tools whose shape can be dragged out in one press-move-release.
pub(super) const fn drag_draws(tool: SketchTool) -> bool {
    matches!(
        tool,
        SketchTool::Line | SketchTool::Rectangle | SketchTool::Circle | SketchTool::Arc
    )
}

/// Auto horizontal/vertical constraint threshold.
const AUTO_CONSTRAINT_DEGREES: f64 = 3.0;

/// Clicks accumulated toward the current shape plus preview geometry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolState {
    /// Clicks accumulated toward the current shape (sketch coords + snap info).
    pub pending: Vec<Snap>,
    /// Live preview geometry for the renderer (rubber band).
    pub preview: Vec<Point2D>,
    /// First point of the line chain being drawn.
    pub chain_start: Option<Uuid>,
}

fn is_fixed(sketch: &Sketch, point: Uuid) -> bool {
    sketch.points.iter().any(|(i, p)| *i == point && p.fixed)
}

/// Transactions produced by one tool interaction.
#[derive(Debug, Default)]
pub struct ToolOutput {
    pub changes: Vec<SketchChange>,
    /// True when the shape completed and pending was reset.
    pub committed: bool,
    /// True when the tool is done and hands back to selection.
    pub finished: bool,
}

/// Resolves a snap to a point id, emitting the changes that materialize it.
/// A snap to a fixed point gets a new point coincident with it, since fixed
/// points belong to projected geometry.
fn materialize(snap: &Snap, sketch: &Sketch, changes: &mut Vec<SketchChange>) -> Uuid {
    match snap {
        Snap::Point(id, p) if is_fixed(sketch, *id) => {
            let point = materialize(&Snap::Free(*p), sketch, changes);
            changes.push(SketchChange::AddConstraint {
                id: Uuid::new_v4(),
                constraint: SketchConstraint::Coincident { a: point, b: *id },
            });
            point
        }
        Snap::Point(id, _) => *id,
        Snap::OnEntity(entity, p) => {
            let id = Uuid::new_v4();
            changes.push(SketchChange::AddPoint {
                id,
                point: SketchPoint {
                    pos: *p,
                    fixed: false,
                },
            });
            changes.push(SketchChange::AddConstraint {
                id: Uuid::new_v4(),
                constraint: SketchConstraint::PointOnEntity {
                    point: id,
                    entity: *entity,
                },
            });
            id
        }
        Snap::Free(p) => {
            let id = Uuid::new_v4();
            changes.push(SketchChange::AddPoint {
                id,
                point: SketchPoint {
                    pos: *p,
                    fixed: false,
                },
            });
            id
        }
    }
}

/// Adds a `Horizontal`/`Vertical` constraint when the segment is within 3
/// degrees of one.
fn auto_axis_constraint(line: Uuid, from: Point2D, to: Point2D, changes: &mut Vec<SketchChange>) {
    let angle = (to.y - from.y).atan2(to.x - from.x).abs().to_degrees();
    let constraint =
        if !(AUTO_CONSTRAINT_DEGREES..=180.0 - AUTO_CONSTRAINT_DEGREES).contains(&angle) {
            Some(SketchConstraint::Horizontal { line })
        } else if (angle - 90.0).abs() < AUTO_CONSTRAINT_DEGREES {
            Some(SketchConstraint::Vertical { line })
        } else {
            None
        };
    if let Some(constraint) = constraint {
        changes.push(SketchChange::AddConstraint {
            id: Uuid::new_v4(),
            constraint,
        });
    }
}

/// Circumcenter of three points, `None` when collinear.
fn circumcenter(a: Point2D, b: Point2D, c: Point2D) -> Option<Point2D> {
    let d = 2.0
        * (a.x
            .mul_add(b.y - c.y, b.x.mul_add(c.y - a.y, c.x * (a.y - b.y))));
    if d.abs() < 1e-12 {
        return None;
    }
    let a_sq = a.x.mul_add(a.x, a.y * a.y);
    let b_sq = b.x.mul_add(b.x, b.y * b.y);
    let c_sq = c.x.mul_add(c.x, c.y * c.y);
    Some(Point2D::new(
        (a_sq.mul_add(b.y - c.y, b_sq.mul_add(c.y - a.y, c_sq * (a.y - b.y)))) / d,
        (a_sq.mul_add(c.x - b.x, b_sq.mul_add(a.x - c.x, c_sq * (b.x - a.x)))) / d,
    ))
}

/// Feed one primary click into the active tool.
#[must_use]
pub fn tool_click(
    tool: SketchTool,
    state: &mut ToolState,
    snap: Snap,
    sketch: &Sketch,
) -> ToolOutput {
    let mut out = ToolOutput::default();
    match tool {
        SketchTool::Select | SketchTool::Project | SketchTool::Constrain(_) => {}
        SketchTool::Line => line_click(state, snap, sketch, &mut out),
        SketchTool::Rectangle => rectangle_click(state, snap, sketch, &mut out),
        SketchTool::Circle => circle_click(state, snap, sketch, &mut out),
        SketchTool::Arc => arc_click(state, snap, sketch, &mut out),
        SketchTool::Trim => trim_click(&snap, sketch, &mut out),
        SketchTool::Extend => extend_click(&snap, sketch, &mut out),
    }
    if out.committed {
        state.preview.clear();
    }
    out.finished |= out.committed
        && matches!(
            tool,
            SketchTool::Rectangle | SketchTool::Circle | SketchTool::Arc
        );
    out
}

/// Trims the fragment of the nearest line under the click.
fn trim_click(snap: &Snap, sketch: &Sketch, out: &mut ToolOutput) {
    let at = snap.pos();
    let Some(entity) = nearest_line_entity(sketch, at) else {
        return;
    };
    if let Some(changes) =
        modeling_module::operation::sketch_edit::trim_changes(sketch, entity, at, Uuid::new_v4)
    {
        out.changes.extend(changes);
        out.committed = true;
    }
}

/// Extends the nearest line endpoint to the first line it would hit.
fn extend_click(snap: &Snap, sketch: &Sketch, out: &mut ToolOutput) {
    let at = snap.pos();
    let mut best: Option<(f64, Uuid, Uuid)> = None;
    for (id, entity) in &sketch.entities {
        let SketchEntity::Line { start, end } = entity else {
            continue;
        };
        if is_fixed(sketch, *start) {
            continue;
        }
        for endpoint in [start, end] {
            let Some(pos) = point_pos(sketch, *endpoint, &[]) else {
                continue;
            };
            let d = dist2d(pos, at);
            if best.is_none_or(|(b, _, _)| d < b) {
                best = Some((d, *id, *endpoint));
            }
        }
    }
    let Some((_, entity, endpoint)) = best else {
        return;
    };
    if let Some(changes) =
        modeling_module::operation::sketch_edit::extend_changes(sketch, entity, endpoint)
    {
        out.changes.extend(changes);
        out.committed = true;
    }
}

/// The editable line entity whose curve is nearest to the cursor.
fn nearest_line_entity(sketch: &Sketch, at: Point2D) -> Option<Uuid> {
    sketch
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, SketchEntity::Line { start, .. } if !is_fixed(sketch, *start)))
        .filter_map(|(id, e)| Some((*id, dist2d(closest_on_entity(sketch, e, at)?, at))))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

fn line_click(state: &mut ToolState, snap: Snap, sketch: &Sketch, out: &mut ToolOutput) {
    let Some(start_snap) = state.pending.first().cloned() else {
        state.pending.push(snap);
        return;
    };
    let start_pos = start_snap.pos();
    let end_pos = snap.pos();
    if dist2d(start_pos, end_pos) < 1e-12 {
        return;
    }
    let start = materialize(&start_snap, sketch, &mut out.changes);
    let end = materialize(&snap, sketch, &mut out.changes);
    let line = Uuid::new_v4();
    out.changes.push(SketchChange::AddEntity {
        id: line,
        entity: SketchEntity::Line { start, end },
    });
    auto_axis_constraint(line, start_pos, end_pos, &mut out.changes);
    out.committed = true;
    if end == *state.chain_start.get_or_insert(start) {
        out.finished = true;
        state.pending.clear();
        state.chain_start = None;
        return;
    }
    // Chain: the end becomes the next start, already materialized.
    state.pending = vec![Snap::Point(end, end_pos)];
}

fn rectangle_click(state: &mut ToolState, snap: Snap, sketch: &Sketch, out: &mut ToolOutput) {
    let Some(first) = state.pending.first().cloned() else {
        state.pending.push(snap);
        return;
    };
    let c0 = first.pos();
    let c2 = snap.pos();
    if (c0.x - c2.x).abs() < 1e-12 || (c0.y - c2.y).abs() < 1e-12 {
        state.pending.clear();
        return;
    }
    let p0 = materialize(&first, sketch, &mut out.changes);
    let p2 = materialize(&snap, sketch, &mut out.changes);
    let p1 = materialize(
        &Snap::Free(Point2D::new(c2.x, c0.y)),
        sketch,
        &mut out.changes,
    );
    let p3 = materialize(
        &Snap::Free(Point2D::new(c0.x, c2.y)),
        sketch,
        &mut out.changes,
    );
    let lines: Vec<Uuid> = (0..4).map(|_| Uuid::new_v4()).collect();
    for (line, (start, end)) in lines.iter().zip([(p0, p1), (p1, p2), (p2, p3), (p3, p0)]) {
        out.changes.push(SketchChange::AddEntity {
            id: *line,
            entity: SketchEntity::Line { start, end },
        });
    }
    for constraint in [
        SketchConstraint::Horizontal { line: lines[0] },
        SketchConstraint::Horizontal { line: lines[2] },
        SketchConstraint::Vertical { line: lines[1] },
        SketchConstraint::Vertical { line: lines[3] },
    ] {
        out.changes.push(SketchChange::AddConstraint {
            id: Uuid::new_v4(),
            constraint,
        });
    }
    out.committed = true;
    state.pending.clear();
}

fn circle_click(state: &mut ToolState, snap: Snap, sketch: &Sketch, out: &mut ToolOutput) {
    let Some(center_snap) = state.pending.first().cloned() else {
        state.pending.push(snap);
        return;
    };
    let radius = dist2d(center_snap.pos(), snap.pos());
    if radius < 1e-12 {
        state.pending.clear();
        return;
    }
    let center = materialize(&center_snap, sketch, &mut out.changes);
    out.changes.push(SketchChange::AddEntity {
        id: Uuid::new_v4(),
        entity: SketchEntity::Circle { center, radius },
    });
    out.committed = true;
    state.pending.clear();
}

fn arc_click(state: &mut ToolState, snap: Snap, sketch: &Sketch, out: &mut ToolOutput) {
    if state.pending.len() < 2 {
        state.pending.push(snap);
        return;
    }
    let (start_snap, end_snap) = (state.pending[0].clone(), state.pending[1].clone());
    let (s, e, m) = (start_snap.pos(), end_snap.pos(), snap.pos());
    let Some(center) = circumcenter(s, e, m) else {
        state.pending.clear();
        return;
    };
    let start_angle = (s.y - center.y).atan2(s.x - center.x);
    let end_angle = (e.y - center.y).atan2(e.x - center.x);
    let mid_angle = (m.y - center.y).atan2(m.x - center.x);
    let sweep = (end_angle - start_angle).rem_euclid(TAU);
    let mid_offset = (mid_angle - start_angle).rem_euclid(TAU);
    // Flip so the ccw sweep passes through the third click.
    let flipped = mid_offset > sweep;
    let center_id = materialize(&Snap::Free(center), sketch, &mut out.changes);
    let start_id = materialize(&start_snap, sketch, &mut out.changes);
    let end_id = materialize(&end_snap, sketch, &mut out.changes);
    let (start, end) = if flipped {
        (end_id, start_id)
    } else {
        (start_id, end_id)
    };
    out.changes.push(SketchChange::AddEntity {
        id: Uuid::new_v4(),
        entity: SketchEntity::Arc {
            center: center_id,
            start,
            end,
        },
    });
    out.committed = true;
    state.pending.clear();
}

/// Update the rubber-band preview for the current cursor position.
pub fn tool_hover(tool: SketchTool, state: &mut ToolState, snap: &Snap) {
    let cursor = snap.pos();
    state.preview = match (tool, state.pending.as_slice()) {
        (SketchTool::Line, [start, ..]) | (SketchTool::Arc, [start]) => {
            vec![start.pos(), cursor]
        }
        (SketchTool::Rectangle, [first, ..]) => {
            let c0 = first.pos();
            vec![
                c0,
                Point2D::new(cursor.x, c0.y),
                cursor,
                Point2D::new(c0.x, cursor.y),
                c0,
            ]
        }
        (SketchTool::Circle, [center, ..]) => {
            arc_polyline(center.pos(), dist2d(center.pos(), cursor), 0.0, TAU)
        }
        (SketchTool::Arc, [start, end, ..]) => circumcenter(start.pos(), end.pos(), cursor)
            .map_or_else(
                || vec![start.pos(), end.pos()],
                |center| {
                    let radius = dist2d(start.pos(), center);
                    let sa = (start.pos().y - center.y).atan2(start.pos().x - center.x);
                    let ea = (end.pos().y - center.y).atan2(end.pos().x - center.x);
                    let ma = (cursor.y - center.y).atan2(cursor.x - center.x);
                    let sweep = (ea - sa).rem_euclid(TAU);
                    if (ma - sa).rem_euclid(TAU) > sweep {
                        arc_polyline(center, radius, ea, TAU - sweep)
                    } else {
                        arc_polyline(center, radius, sa, sweep)
                    }
                },
            ),
        _ => Vec::new(),
    };
}

use modeling_module::operation::sketch_solve::solve_sketch;
use sketch_solver::SolveStatus;

/// One selected sketch element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SketchPick {
    Point(Uuid),
    Entity(Uuid),
}

/// Solved point positions plus circle radii from a live drag.
pub type DragPreview = (Vec<(Uuid, Point2D)>, Vec<(Uuid, f64)>);

/// Live-solves the sketch with `point` dragged to `target`.
///
/// Returns the solved positions and circle radii, or `None` when the
/// solver reports the constraints inconsistent (callers keep the last
/// converged preview).
#[must_use]
pub fn drag_solve(sketch: &Sketch, point: Uuid, target: Point2D) -> Option<DragPreview> {
    let solved = solve_sketch(sketch, Some((point, target)));
    (solved.status == SolveStatus::Converged).then_some((solved.positions, solved.radii))
}

/// `MovePoint` transactions for every previewed position that moved.
#[must_use]
pub fn drag_release_changes(sketch: &Sketch, preview: &[(Uuid, Point2D)]) -> Vec<SketchChange> {
    preview
        .iter()
        .filter(|(id, pos)| {
            sketch
                .points
                .iter()
                .find(|(i, _)| i == id)
                .is_some_and(|(_, p)| dist2d(p.pos, *pos) > 1e-12)
        })
        .map(|(id, pos)| SketchChange::MovePoint { id: *id, pos: *pos })
        .collect()
}

/// Changes deleting the picked elements plus the endpoints of deleted
/// entities that no remaining entity uses.
#[must_use]
pub fn delete_changes(sketch: &Sketch, picks: &[SketchPick]) -> Vec<SketchChange> {
    let mut points: Vec<Uuid> = picks
        .iter()
        .filter_map(|pick| match pick {
            SketchPick::Point(id) if *id != ORIGIN => Some(*id),
            SketchPick::Point(_) | SketchPick::Entity(_) => None,
        })
        .collect();
    // A deleted point takes the entities built on it along.
    let entities: Vec<Uuid> = sketch
        .entities
        .iter()
        .filter(|(id, entity)| {
            picks.contains(&SketchPick::Entity(*id))
                || entity.points().iter().any(|p| points.contains(p))
        })
        .map(|(id, _)| *id)
        .collect();
    let deleted_endpoints = sketch
        .entities
        .iter()
        .filter(|(id, _)| entities.contains(id))
        .flat_map(|(_, entity)| entity.points());
    for point in deleted_endpoints {
        let still_used = sketch
            .entities
            .iter()
            .any(|(id, entity)| !entities.contains(id) && entity.points().contains(&point));
        if !still_used && !points.contains(&point) {
            points.push(point);
        }
    }
    entities
        .into_iter()
        .map(|id| SketchChange::DeleteEntity { id })
        .chain(
            points
                .into_iter()
                .map(|id| SketchChange::DeletePoint { id }),
        )
        .collect()
}
