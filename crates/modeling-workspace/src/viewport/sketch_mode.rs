//! Pure sketch-mode logic: tessellation, plane math, snapping, tools.

use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity};
use std::f64::consts::TAU;
use uuid::Uuid;

/// Segments used to approximate a full circle in overlays.
const CIRCLE_SEGMENTS: f64 = 64.0;

/// Position of a sketch point, honoring preview overrides.
fn point_pos(sketch: &Sketch, id: Uuid, overrides: &[(Uuid, Point2D)]) -> Option<Point2D> {
    if let Some((_, p)) = overrides.iter().find(|(i, _)| *i == id) {
        return Some(*p);
    }
    sketch
        .points
        .iter()
        .find(|(i, _)| *i == id)
        .map(|(_, p)| p.pos)
}

/// Polyline for one entity, 2D sketch coordinates. Circles and arcs use 64
/// segments. `overrides` replace stored point positions (drag previews).
#[must_use]
pub fn tessellate_entity(
    sketch: &Sketch,
    id: Uuid,
    overrides: &[(Uuid, Point2D)],
) -> Option<Vec<Point2D>> {
    let (_, entity) = sketch.entities.iter().find(|(i, _)| *i == id)?;
    let pos = |id: &Uuid| point_pos(sketch, *id, overrides);
    match entity {
        SketchEntity::Line { start, end } => Some(vec![pos(start)?, pos(end)?]),
        SketchEntity::Circle { center, radius } => {
            let c = pos(center)?;
            Some(arc_polyline(c, *radius, 0.0, TAU))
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
