//! Pure sketch-mode logic: tessellation, plane math, snapping, tools.

use modeling_module::operation::sketch::{Plane, Point2D, Sketch, SketchEntity};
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

use super::picking::Ray;

/// Point snap radius in logical pixels.
const POINT_SNAP_PX: f64 = 10.0;
/// Entity snap radius in logical pixels.
const ENTITY_SNAP_PX: f64 = 6.0;

/// Ray-plane intersection in sketch coordinates, `None` when parallel or
/// behind the ray origin. Inverse of `lift`'s coordinate placement.
#[must_use]
pub fn cursor_on_plane(ray: &Ray, plane: Plane) -> Option<Point2D> {
    let normal = match plane {
        Plane::XY => glam::Vec3::Z,
        Plane::YZ => glam::Vec3::X,
        Plane::XZ => glam::Vec3::Y,
    };
    let denom = normal.dot(ray.dir);
    if denom.abs() < 1e-9 {
        return None;
    }
    let t = -normal.dot(ray.origin) / denom;
    if t <= 0.0 {
        return None;
    }
    let p = ray.origin + ray.dir * t;
    Some(match plane {
        Plane::XY => Point2D::new(f64::from(p.x), f64::from(p.y)),
        Plane::YZ => Point2D::new(f64::from(p.y), f64::from(p.z)),
        Plane::XZ => Point2D::new(f64::from(p.x), f64::from(p.z)),
    })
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
