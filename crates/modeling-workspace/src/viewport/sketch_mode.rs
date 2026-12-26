//! Pure sketch-mode logic: tessellation, plane math, snapping, tools.

use modeling_module::free_curve::{sampled, Chain};
use modeling_module::inputs::{NoProject, ProjectInputs};
use modeling_module::operation::sketch::{Point2D, ResolvedFrame, Sketch, SketchEntity};
use modeling_module::operation::sketch_solve::move_to;
use modeling_module::operation::sketch_text::SketchText;
use modeling_module::operation::text_path::TextPath;
use modeling_module::operation::JOIN_DISTANCE;
use modeling_module::oval::OvalPart;
use std::f64::consts::TAU;
use uuid::Uuid;

/// Segments used to approximate a full circle in overlays.
const CIRCLE_SEGMENTS: f64 = 64.0;
/// The same for the curves of letters, which are small and many.
const LETTER_SEGMENTS: usize = 24;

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

/// The curve of a spline or fixed curve with the points of a spline at `overrides`, `None` for other entities.
pub(crate) fn spline_chain(
    sketch: &Sketch,
    entity: &SketchEntity,
    overrides: &[(Uuid, Point2D)],
) -> Option<Chain> {
    let SketchEntity::Spline { through, closed } = entity else {
        return Chain::of(sketch, entity);
    };
    Chain::placed(through, *closed, |id| point_pos(sketch, id, overrides))
}

/// The curve of an ellipse or elliptical arc with its points at `overrides` and its second radius from `radii`, `None` for other entities.
fn oval_part(
    sketch: &Sketch,
    id: Uuid,
    entity: &SketchEntity,
    overrides: &[(Uuid, Point2D)],
    radii: &[(Uuid, f64)],
) -> Option<OvalPart> {
    let mut oval = entity.oval()?;
    if let Some((_, radius)) = radii.iter().find(|(i, _)| *i == id) {
        oval.minor = *radius;
    }
    OvalPart::placed(&oval, |id| point_pos(sketch, id, overrides))
}

/// Polyline for one entity, 2D sketch coordinates. Circles, arcs and ellipses use 64
/// segments. `overrides` replace stored point positions and `radii` stored
/// radii (drag previews).
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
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
        SketchEntity::Ellipse { .. } | SketchEntity::EllipticalArc { .. } => {
            let part = oval_part(sketch, id, entity, overrides, radii)?;
            Some(part.points(CIRCLE_SEGMENTS as usize))
        }
        SketchEntity::Spline { .. } | SketchEntity::Curve(_) => {
            let chain = spline_chain(sketch, entity, overrides)?;
            Some(sampled(chain.pieces(), CIRCLE_SEGMENTS as usize))
        }
        // Projected edges coincide with the model edges already drawn, a text is many curves.
        SketchEntity::Projected { .. } | SketchEntity::Text(_) => None,
    }
}

/// The polylines one entity is drawn with, several for a text, like [`tessellate_entity`].
#[must_use]
pub fn entity_strokes(
    sketch: &Sketch,
    id: Uuid,
    overrides: &[(Uuid, Point2D)],
    radii: &[(Uuid, f64)],
    inputs: &dyn ProjectInputs,
) -> Vec<Vec<Point2D>> {
    sketch.text(id).map_or_else(
        || {
            tessellate_entity(sketch, id, overrides, radii)
                .into_iter()
                .collect()
        },
        |text| text_outlines(sketch, id, text, overrides, inputs).unwrap_or_default(),
    )
}

/// `sketch` as a drag moves it when it holds a copy made of cubic pieces, which has no points of its own to follow. `None` when nothing is dragged.
#[must_use]
pub fn moved_copies(
    sketch: &Sketch,
    positions: &[(Uuid, Point2D)],
    radii: &[(Uuid, f64)],
) -> Option<Sketch> {
    let still = positions.is_empty() && radii.is_empty();
    let copied = |(_, entity): &(_, SketchEntity)| matches!(entity, SketchEntity::Curve(curve) if !curve.projected);
    if still || !sketch.entities.iter().any(copied) {
        return None;
    }
    let mut moved = sketch.clone();
    move_to(&mut moved, positions, radii);
    Some(moved)
}

/// The outlines of the letters of `text`, `None` without a curve to stand on or its font.
fn text_outlines(
    sketch: &Sketch,
    id: Uuid,
    text: &SketchText,
    overrides: &[(Uuid, Point2D)],
    inputs: &dyn ProjectInputs,
) -> Option<Vec<Vec<Point2D>>> {
    let on = sketch.entity(text.on)?;
    let path = TextPath::of(&on, |point| point_pos(sketch, point, overrides))?;
    let placed = text.placed(id, &path, inputs)?;
    Some(placed.outlines(LETTER_SEGMENTS))
}

/// The cursor itself inside a letter, else the closest point of the letters' outlines.
fn closest_on_letters(outlines: &[Vec<Point2D>], cursor: Point2D) -> Option<Point2D> {
    let sides = || {
        outlines
            .iter()
            .flat_map(|outline| outline.windows(2).map(|side| (side[0], side[1])))
    };
    let crossed = sides()
        .filter(|(a, b)| (a.y > cursor.y) != (b.y > cursor.y))
        .filter(|(a, b)| {
            let along = (cursor.y - a.y) / (b.y - a.y);
            cursor.x < (b.x - a.x).mul_add(along, a.x)
        })
        .count();
    if crossed % 2 == 1 {
        return Some(cursor);
    }
    sides()
        .map(|(a, b)| closest_on_segment(a, b, cursor))
        .min_by(|p, q| dist2d(*p, cursor).total_cmp(&dist2d(*q, cursor)))
}

fn closest_on_segment(a: Point2D, b: Point2D, cursor: Point2D) -> Point2D {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len_sq = dx.mul_add(dx, dy * dy);
    if len_sq < 1e-24 {
        return a;
    }
    let t = ((cursor.x - a.x).mul_add(dx, (cursor.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
    Point2D::new(dx.mul_add(t, a.x), dy.mul_add(t, a.y))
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
    /// Snapped onto the middle of a line: auto midpoint on commit.
    Midpoint(Uuid, Point2D),
    Free(Point2D),
}

impl Snap {
    /// The snapped 2D position.
    #[must_use]
    pub const fn pos(&self) -> Point2D {
        match self {
            Self::Point(_, p) | Self::OnEntity(_, p) | Self::Midpoint(_, p) | Self::Free(p) => *p,
        }
    }
}

pub(super) fn dist2d(a: Point2D, b: Point2D) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// Closest point on an entity's curve, `None` for dangling entities and texts.
pub(super) fn closest_on_entity(
    sketch: &Sketch,
    entity: &SketchEntity,
    cursor: Point2D,
) -> Option<Point2D> {
    let pos = |id: &Uuid| point_pos(sketch, *id, &[]);
    match entity {
        SketchEntity::Line { start, end } => {
            Some(closest_on_segment(pos(start)?, pos(end)?, cursor))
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
        SketchEntity::Ellipse { .. } | SketchEntity::EllipticalArc { .. } => {
            let part = OvalPart::of(sketch, entity)?;
            Some(part.at(part.nearest(cursor).0))
        }
        SketchEntity::Spline { .. } | SketchEntity::Curve(_) => {
            let chain = spline_chain(sketch, entity, &[])?;
            Some(chain.at(chain.nearest(cursor).0))
        }
        SketchEntity::Text(_) | SketchEntity::Projected { .. } => None,
    }
}

/// What a selecting or constraining click picks: the origin or the snapped geometry, else an axis under the cursor.
#[must_use]
pub fn pick_at(
    sketch: &Sketch,
    snap: &Snap,
    cursor: Point2D,
    px_per_world: f64,
) -> Option<SketchPick> {
    // Only picks reach the origin, entities can only reference stored points.
    let to_origin = dist2d(cursor, Point2D::default());
    let origin_wins = to_origin <= POINT_SNAP_PX / px_per_world.max(1e-9)
        && match snap {
            Snap::Point(_, pos) => to_origin < dist2d(cursor, *pos),
            // A rim around the origin already won over its center there in `snap`.
            Snap::OnEntity(id, _) => !sketch.entity(*id).is_some_and(|e| {
                centered_at(
                    sketch,
                    &e,
                    Point2D::default(),
                    SAME_CURVE_PX / px_per_world.max(1e-9),
                )
            }),
            Snap::Midpoint(..) | Snap::Free(_) => true,
        };
    if origin_wins {
        return Some(SketchPick::Point(ORIGIN));
    }
    let axis = if cursor.y.abs() <= cursor.x.abs() {
        (X_AXIS, cursor.y.abs())
    } else {
        (Y_AXIS, cursor.x.abs())
    };
    let axis = Some(axis).filter(|(_, d)| {
        matches!(snap, Snap::Free(_)) && *d <= ENTITY_SNAP_PX / px_per_world.max(1e-9)
    });
    if let Some((id, _)) = axis {
        return Some(SketchPick::Entity(id));
    }
    match snap {
        Snap::Point(id, _) => Some(SketchPick::Point(*id)),
        Snap::OnEntity(id, _) | Snap::Midpoint(id, _) => Some(SketchPick::Entity(*id)),
        Snap::Free(_) => None,
    }
}

/// Whether `entity` is a circle, arc or ellipse whose center lies within `tolerance` of `at`.
fn centered_at(sketch: &Sketch, entity: &SketchEntity, at: Point2D, tolerance: f64) -> bool {
    entity
        .center()
        .and_then(|center| sketch.point_position(center))
        .is_some_and(|c| dist2d(c, at) <= tolerance)
}

/// Snaps a cursor position to the nearest sketch point, else curve, within their pixel radii.
///
/// A rim nearer than its center wins over it outside the center's dot zone, wider for a `touch`, a drawn curve over a projected one as near, and a polygon's side near the cursor over its circle.
#[must_use]
pub fn snap(
    sketch: &Sketch,
    cursor: Point2D,
    px_per_world: f64,
    touch: bool,
    inputs: &dyn ProjectInputs,
) -> Snap {
    let px_per_world = px_per_world.max(1e-9);
    let point_radius = POINT_SNAP_PX / px_per_world;
    let best_point = sketch
        .drawn_points()
        .map(|(id, p)| (*id, p.pos, dist2d(cursor, p.pos)))
        .filter(|(_, _, d)| *d <= point_radius)
        .min_by(|a, b| a.2.total_cmp(&b.2));
    if let Some((id, pos, to_point)) = best_point {
        let dot = if touch { TOUCH_CENTER_PX } else { CENTER_PX } / px_per_world;
        let rim = sketch
            .entities
            .iter()
            .filter(|_| to_point > dot)
            .filter(|(_, e)| centered_at(sketch, e, pos, SAME_CURVE_PX / px_per_world))
            .filter_map(|(rim, e)| {
                let p = closest_on_entity(sketch, e, cursor)?;
                Some((*rim, p, dist2d(cursor, p)))
            })
            .filter(|(_, _, d)| *d < to_point)
            .min_by(|a, b| a.2.total_cmp(&b.2));
        return match rim {
            Some((rim, p, _)) => Snap::OnEntity(rim, p),
            None => Snap::Point(id, pos),
        };
    }
    curve_snap(sketch, cursor, px_per_world, inputs)
}

/// Snaps a cursor position to the nearest curve within its pixel radius, passing over points.
///
/// A drawn curve wins over a projected one as near, a polygon's side near the cursor over its circle, and every curve over the letters of a text.
#[must_use]
pub fn curve_snap(
    sketch: &Sketch,
    cursor: Point2D,
    px_per_world: f64,
    inputs: &dyn ProjectInputs,
) -> Snap {
    let px_per_world = px_per_world.max(1e-9);
    let entity_radius = ENTITY_SNAP_PX / px_per_world;
    let mut near: Vec<(Uuid, Point2D, f64)> = sketch
        .entities
        .iter()
        .filter_map(|(id, e)| {
            let p = match e {
                SketchEntity::Text(text) => {
                    closest_on_letters(&text_outlines(sketch, *id, text, &[], inputs)?, cursor)
                }
                _ => closest_on_entity(sketch, e, cursor),
            }?;
            Some((*id, p, dist2d(cursor, p)))
        })
        .filter(|(_, _, d)| *d <= entity_radius)
        .collect();
    if near.iter().any(|(id, _, _)| sketch.text(*id).is_none()) {
        near.retain(|(id, _, _)| sketch.text(*id).is_none());
    }
    let side_radius = SIDE_OVER_CIRCLE_PX / px_per_world;
    let sides_near: Vec<Uuid> = near
        .iter()
        .filter(|(_, _, d)| *d <= side_radius)
        .filter_map(|(id, _, _)| match sketch.polygon_of(*id)? {
            (polygon, PolygonPart::Side(_)) => Some(polygon),
            _ => None,
        })
        .collect();
    near.retain(|(id, _, _)| {
        !matches!(sketch.polygon_of(*id), Some((polygon, PolygonPart::Circle)) if sides_near.contains(&polygon))
    });
    let nearest = near
        .iter()
        .map(|(_, _, d)| *d)
        .fold(f64::INFINITY, f64::min);
    let as_near = nearest + SAME_CURVE_PX / px_per_world;
    let best_entity = near
        .into_iter()
        .filter(|(_, _, d)| *d <= as_near)
        .min_by(|a, b| {
            sketch
                .is_projected(a.0)
                .cmp(&sketch.is_projected(b.0))
                .then(a.2.total_cmp(&b.2))
        });
    if let Some((id, pos, _)) = best_entity {
        return Snap::OnEntity(id, pos);
    }
    Snap::Free(cursor)
}

/// Curves nearer to the cursor than each other by less than this count as one under it.
const SAME_CURVE_PX: f64 = 0.5;
/// How near a polygon's side takes a click over the circle of its polygon.
const SIDE_OVER_CIRCLE_PX: f64 = 2.0;
/// How far from a center its rim never takes a click, the drawn dot's radius plus 2 px.
const CENTER_PX: f64 = 5.0;
/// How far from a center its rim never takes a finger, as far as a tap lands off the dot aimed at.
const TOUCH_CENTER_PX: f64 = 8.0;

/// Snaps onto the nearest editable line, arc or circle within the entity
/// snap radius, the only targets Trim and Extend act on.
#[must_use]
pub fn edit_snap(sketch: &Sketch, cursor: Point2D, px_per_world: f64) -> Snap {
    let entity_radius = ENTITY_SNAP_PX / px_per_world.max(1e-9);
    sketch
        .entities
        .iter()
        .filter(|(_, e)| match e {
            SketchEntity::Line { start: anchor, .. }
            | SketchEntity::Arc { center: anchor, .. }
            | SketchEntity::Circle { center: anchor, .. }
            | SketchEntity::Ellipse { center: anchor, .. }
            | SketchEntity::EllipticalArc { center: anchor, .. } => !is_fixed(sketch, *anchor),
            SketchEntity::Spline { through, .. } => {
                through.iter().any(|p| !is_fixed(sketch, p.point))
            }
            SketchEntity::Curve(_) | SketchEntity::Text(_) | SketchEntity::Projected { .. } => {
                false
            }
        })
        .filter_map(|(id, e)| {
            let p = closest_on_entity(sketch, e, cursor)?;
            Some((*id, p, dist2d(cursor, p)))
        })
        .filter(|(_, _, d)| *d <= entity_radius)
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map_or(Snap::Free(cursor), |(id, pos, _)| Snap::OnEntity(id, pos))
}

/// Why no tool changes a letter by itself.
pub(super) const LETTERS_MOVE: &str =
    "The letters of a text move with the line below them. Work on that line instead.";

/// Why Trim and Extend change no copy and no projected curve.
const FOLLOWERS_STAY: &str =
    "Copies and projected curves stay as they are. Trim or extend the curves that meet them instead.";

/// Why Trim and Extend leave the text, copy or projected curve under `cursor` alone, `None` where they take a curve.
#[must_use]
pub fn edit_refusal(
    tool: SketchTool,
    sketch: &Sketch,
    cursor: Cursor,
    inputs: &dyn ProjectInputs,
) -> Option<&'static str> {
    if !matches!(tool, SketchTool::Trim | SketchTool::Extend) {
        return None;
    }
    let under = |snap: Snap| match snap {
        Snap::OnEntity(id, _) => Some(id),
        _ => None,
    };
    let id = under(edit_snap(sketch, cursor.pos, cursor.px_per_world))
        .or_else(|| under(curve_snap(sketch, cursor.pos, cursor.px_per_world, inputs)))?;
    if sketch.text(id).is_some() {
        return Some(LETTERS_MOVE);
    }
    (sketch.pattern_copy(id).is_some() || sketch.is_projected(id)).then_some(FOLLOWERS_STAY)
}

/// Changes adding a point to spline `id` at `at`, else in the middle of its longest piece. `None` for other curves and copies.
///
/// A place the curve no longer runs through, or where it has a point already, doesn't count.
#[must_use]
pub fn spline_point_changes(
    sketch: &Sketch,
    id: Uuid,
    at: Option<Point2D>,
) -> Option<Vec<SketchChange>> {
    let chain = Chain::of_spline(sketch, id)?;
    if sketch.pattern_copy(id).is_some() {
        return None;
    }
    let there = at
        .map(|at| chain.nearest(at))
        .filter(|(_, distance)| *distance < 1e-6)
        .and_then(|(param, _)| add_point_changes(sketch, id, param, Uuid::new_v4));
    there.or_else(|| {
        let length = |i: usize| {
            let [a, .., b] = chain.pieces()[i].control;
            dist2d(a, b)
        };
        let longest = (0..chain.pieces().len())
            .max_by(|a, b| length(*a).total_cmp(&length(*b)))
            .unwrap_or(0);
        #[allow(clippy::cast_precision_loss)]
        let middle = longest as f64 + 0.5;
        add_point_changes(sketch, id, middle, Uuid::new_v4)
    })
}

use modeling_module::expression::Expression;
use modeling_module::operation::sketch::{
    projection_points, SketchChange, SketchConstraint, SketchPoint, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_polygon::{PolygonPart, DEFAULT_SIDES};
use modeling_module::operation::sketch_spline::add_point_changes;
use modeling_module::operation::Operation;

use super::inference::{
    end_tangent, holds_point, infer, infer_direction, is_fixed, mark_automatic, rim_tangent,
    AxisReach, Classified, Inference, ModelSnaps, Rules, ENTITY_SNAP_PX, POINT_SNAP_PX,
};
use modeling_module::session_data::{ConstraintKind, SketchTool};

mod ellipse;
mod sizes;
mod spline;
mod text;
mod variants;

pub(super) use sizes::hold_side_up;
pub use sizes::{size_names, LiveSize};

/// The drawing tools, whose shape can be dragged out in one press-move-release.
#[must_use]
pub const fn drag_draws(tool: SketchTool) -> bool {
    matches!(
        tool,
        SketchTool::Line
            | SketchTool::Rectangle
            | SketchTool::CenterRectangle
            | SketchTool::ThreePointRectangle
            | SketchTool::Circle
            | SketchTool::TwoPointCircle
            | SketchTool::ThreePointCircle
            | SketchTool::Ellipse
            | SketchTool::EllipticalArc
            | SketchTool::Arc
            | SketchTool::CenterArc
            | SketchTool::TangentArc
            | SketchTool::Slot
            | SketchTool::Polygon
            | SketchTool::CircumscribedPolygon
            | SketchTool::Spline
            | SketchTool::Text
            | SketchTool::Point
    )
}

/// What the next click of a drawing, Trim, Extend or Project tool gives once `clicks` points of its shape are placed.
#[must_use]
pub const fn next_click(tool: SketchTool, clicks: usize) -> Option<&'static str> {
    Some(match (tool, clicks) {
        (SketchTool::Line, 0) => "Click the line's start",
        (
            SketchTool::CenterRectangle
            | SketchTool::Circle
            | SketchTool::Ellipse
            | SketchTool::EllipticalArc
            | SketchTool::Polygon
            | SketchTool::CircumscribedPolygon,
            0,
        ) => "Click the center",
        (SketchTool::Ellipse | SketchTool::EllipticalArc, 1) => "Click the end of an axis",
        (SketchTool::Ellipse | SketchTool::EllipticalArc, 2) => "Click how wide it is",
        (SketchTool::ThreePointRectangle, 0) => "Click the side's start",
        (SketchTool::TwoPointCircle, 0) => "Click the diameter's start",
        (SketchTool::ThreePointCircle | SketchTool::Spline, 0) => "Click a first point",
        (SketchTool::Spline, _) => "Click the next point",
        (SketchTool::CenterArc, 0) => "Click the arc's center",
        (SketchTool::TangentArc, 0) => "Click the end of a line or arc",
        (SketchTool::Slot, 0) => "Click the first center",
        (SketchTool::Text, _) => "Click its start, or a curve to follow",
        (SketchTool::Point, _) => "Click to place a point",
        (SketchTool::Trim, _) => "Click the piece to trim",
        (SketchTool::Extend, _) => "Click near the end to extend",
        (SketchTool::Project, _) => "Click model edges or faces",
        (SketchTool::Line, 1) => "Click the line's end",
        (SketchTool::Rectangle, 1) => "Click the other corner",
        (SketchTool::Rectangle, 0) | (SketchTool::CenterRectangle | SketchTool::Polygon, 1) => {
            "Click a corner"
        }
        (SketchTool::ThreePointRectangle, 1) => "Click the side's end",
        (SketchTool::ThreePointRectangle, 2) => "Click the depth",
        (SketchTool::Circle, 1) => "Click the rim",
        (SketchTool::TwoPointCircle, 1) => "Click the diameter's end",
        (SketchTool::ThreePointCircle, 1) => "Click a second point",
        (SketchTool::ThreePointCircle, 2) => "Click a third point",
        (SketchTool::Arc | SketchTool::TangentArc, 1)
        | (SketchTool::CenterArc, 2)
        | (SketchTool::EllipticalArc, 4) => "Click the arc's end",
        (SketchTool::Arc, 2) => "Click a point on the arc",
        (SketchTool::Arc, 0) | (SketchTool::CenterArc, 1) | (SketchTool::EllipticalArc, 3) => {
            "Click the arc's start"
        }
        (SketchTool::Slot, 1) => "Click the second center",
        (SketchTool::Slot, 2) => "Click the slot's width",
        (SketchTool::CircumscribedPolygon, 1) => "Click the middle of a side",
        _ => return None,
    })
}

/// A point placed toward the current shape, with the changes that add it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub point: Uuid,
    pub pos: Point2D,
    /// Adds the point and the constraint inference gave it, empty for a stored point.
    pub changes: Vec<SketchChange>,
    /// Constraints of `changes` that inference added, with what snapped.
    pub inferred: Vec<(Uuid, Uuid)>,
}

impl Placed {
    /// The stored point the click landed on: the fixed point a new point is held coincident with, else `point`.
    fn landed_on(&self) -> Uuid {
        self.changes
            .iter()
            .find_map(|change| match change {
                SketchChange::AddConstraint {
                    constraint: SketchConstraint::Coincident { a, b },
                    ..
                } if *a == self.point => Some(*b),
                _ => None,
            })
            .unwrap_or(self.point)
    }
}

/// How a polyline of what the next click adds draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewLine {
    Curve,
    Construction,
    /// What a Trim click removes.
    Removed,
    /// A guide toward a shape the next click doesn't complete.
    Guide,
    /// Dots where the next click adds lone points.
    Point,
}

/// Screen radius of the check dot that ends a line chain.
pub const CHECK_DOT_RADIUS: f32 = 11.0;

/// How far the pointer moves on screen from its last click before it points anywhere, like a drag's start.
const REST_PX: f64 = 4.0;

/// Screen radius around a point that closes a chain in which nothing takes the pointer from it, a
/// little more than the radius a click snaps to it from.
pub const CLOSING_REACH: f32 = 14.0;

/// What places a shape.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Placing {
    #[default]
    Click,
    /// Enter, which keeps a typed length wherever the pointer lies.
    Enter,
}

/// Clicks accumulated toward the current shape plus what the next click adds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolState {
    /// Points placed toward the current shape.
    pub pending: Vec<Placed>,
    /// The points of `pending` the sketch holds, as opposed to those the shape brings and mere places.
    stored: Vec<Uuid>,
    /// Polylines of what the next click adds, for the renderer.
    pub preview: Vec<(PreviewLine, Vec<Point2D>)>,
    /// First point of the line chain being drawn.
    pub chain_start: Option<Uuid>,
    /// The spline the clicks so far drew, which the next one extends.
    pub drawing: Option<Uuid>,
    /// Points the line chain passed before its pending end, oldest first.
    chain: Vec<Uuid>,
    /// The points a click closes the running chain on, as of the last click.
    closers: Vec<Uuid>,
    /// Where they lie, which the chain's values and signs keep clear of.
    pub closing: Vec<Point2D>,
    /// What places the shape right now.
    placing: Placing,
    /// The side of the line being drawn its length shows on, 1 or -1 across its ruler.
    pub line_side: Option<f64>,
    /// Constraints the next click adds, for the glyphs beside the cursor.
    pub hints: Vec<SketchConstraint>,
    /// Places points at the cursor, inferring nothing.
    pub free: bool,
    /// A finger draws, so a line snaps level or upright from farther off.
    pub touch: bool,
    /// The model geometry near the cursor the next click can snap onto.
    pub model: ModelSnaps,
    /// The model geometry the pending points snapped onto.
    carried: ModelSnaps,
    /// Ids of the next click's changes, the same on every hover until a click takes them.
    ids: Vec<Uuid>,
    classified: Classified,
    /// Radians the cursor turned around a center arc's center since its start click, counterclockwise positive.
    sweep: f64,
    /// Sizes typed for the shape the next click completes, in the order of [`size_names`].
    pub typed: [Option<f64>; 2],
    /// The formulas typed for those sizes, kept until the shape is placed.
    pub formulas: [Option<Expression>; 2],
    /// The typed sizes of an ellipse whose arc still takes clicks.
    settled: [Option<f64>; 2],
    /// The sizes of the shape the next click completes, for their value pills.
    pub sizes: Vec<LiveSize>,
    /// Where the last hover or click found the cursor.
    pub cursor: Option<Cursor>,
    /// Where the pointer was at the last click, which gives the next line no direction yet.
    clicked: Option<Point2D>,
    /// Radians from a drawn circle's center toward its value, away from where the cursor started.
    pub size_side: Option<f64>,
    side_held: bool,
    /// The first point of a shape the last click placed with typed sizes, which the view holds still while it follows the shape.
    pub typed_placed: Option<Point2D>,
    /// The side count of the next polygon unless one is typed, set by the workspace before every gesture.
    pub polygon_sides: u32,
}

impl ToolState {
    /// The side count of the next polygon: the typed one, else the workspace's, else the default.
    #[must_use]
    pub fn sides(&self) -> u32 {
        // Typed side counts are whole numbers from 3 to 100, or 0 for text that gives none.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        self.typed[1].map_or(
            if self.polygon_sides == 0 {
                DEFAULT_SIDES
            } else {
                self.polygon_sides
            },
            |typed| typed as u32,
        )
    }

    /// Keeps the typed sizes for the clicks after those that show them.
    fn settle_sizes(&mut self) {
        for (settled, typed) in self.settled.iter_mut().zip(self.typed) {
            *settled = typed.or(*settled);
        }
    }

    /// Whether a typed size holds where the next click lands, which a typed count never does.
    fn holds_size(&self) -> bool {
        self.typed.iter().enumerate().any(|(i, typed)| {
            typed.is_some() && self.sizes.get(i).is_none_or(|size| size.measure.is_some())
        })
    }

    /// Whether the pointer rests where it placed the last point, so a line from there has no direction yet.
    #[must_use]
    pub fn undirected(&self, cursor: Cursor) -> bool {
        self.clicked
            .is_some_and(|at| dist2d(at, cursor.pos) * cursor.px_per_world < REST_PX)
    }

    /// Takes a click at `cursor`. A typed length ends a line away from the pointer, so where it still rests points somewhere once that is off the line's start.
    fn aim_click(&mut self, tool: SketchTool, cursor: Cursor) {
        self.cursor = Some(cursor);
        let beside = |last: &Placed| {
            dist2d(cursor.pos, last.pos) * cursor.px_per_world > f64::from(CHECK_DOT_RADIUS)
        };
        if tool == SketchTool::Line && self.pending.first().is_some_and(beside) {
            self.clicked = None;
        }
    }

    /// The last point of a line chain that drew a line, where its check dot draws.
    #[must_use]
    pub fn chain_end(&self) -> Option<Point2D> {
        self.chain_start
            .and_then(|_| self.pending.first().map(|p| p.pos))
    }

    /// Finds the points that close the chain once a click made `changes` to `sketch`.
    fn find_closers(&mut self, sketch: &Sketch, changes: &[SketchChange]) {
        let mut drawn = sketch.clone();
        for change in changes {
            drawn.apply_change(change.clone());
        }
        self.closers = self.pending.first().map_or_else(Vec::new, |end| {
            loop_ends(&drawn, end.point, self.chain_start.unwrap_or(end.point))
        });
        self.find_closing(&drawn);
    }

    /// Finds where the points that close the chain lie in `sketch` now.
    fn find_closing(&mut self, sketch: &Sketch) {
        // Up to its second line a chain only runs back over itself on its first point.
        let first = self
            .chain_start
            .or_else(|| self.pending.first().map(|p| p.point))
            .filter(|_| self.chain.len() < 2)
            .and_then(|id| sketch.point_position(id));
        self.closing = (self.closers.iter())
            .filter(|_| !self.pending.is_empty())
            .filter_map(|id| sketch.point_position(*id))
            .filter(|at| first.is_none_or(|first| dist2d(first, *at) > JOIN_DISTANCE))
            .collect();
    }

    /// Drops the points placed toward the shape, `false` when there were none.
    pub fn end_chain(&mut self) -> bool {
        if self.pending.is_empty() && self.chain_start.is_none() {
            return false;
        }
        *self = Self::default();
        true
    }

    /// Moves a line chain's pending end back to the last of its points `sketch`
    /// still has, as after an undo, and drops the shape when none is left.
    pub fn forget_missing(&mut self, sketch: &Sketch) {
        self.move_back(sketch);
        self.find_closing(sketch);
    }

    fn move_back(&mut self, sketch: &Sketch) {
        self.drawing = self
            .drawing
            .filter(|id| sketch.spline_points(*id).is_some());
        let position = |id: Uuid| {
            sketch
                .points
                .iter()
                .find(|(p, _)| *p == id)
                .map(|(_, p)| p.pos)
        };
        let shown = self.carried.onto(sketch);
        // The line a slot or a rectangle's side runs along is not in the sketch until the last click.
        let placed = |id: Uuid| {
            self.pending.iter().any(|p| {
                p.point == id
                    || p.changes.iter().any(
                        |c| matches!(c, SketchChange::AddEntity { id: added, .. } if *added == id),
                    )
            })
        };
        let holds = |id: Uuid| {
            shown.point_position(id).is_some() || shown.entity(id).is_some() || placed(id)
        };
        let lost = self.stored.iter().any(|id| position(*id).is_none())
            || self.pending.iter().flat_map(|p| &p.changes).any(|c| {
                matches!(c, SketchChange::AddConstraint { constraint, .. }
                    if !constraint.refs().iter().all(|id| holds(*id)))
            })
            || self.chain_start.is_some_and(|id| position(id).is_none());
        if !lost {
            return;
        }
        self.preview.clear();
        self.hints.clear();
        if self.chain_start.and_then(position).is_some() {
            while let Some(point) = self.chain.pop() {
                if let Some(pos) = position(point) {
                    self.stored = vec![point];
                    self.pending = vec![Placed {
                        point,
                        pos,
                        changes: vec![],
                        inferred: vec![],
                    }];
                    // A finger moves on to no place that would measure them anew.
                    for size in &mut self.sizes {
                        (size.value, size.ruler, size.origin) = (0.0, None, pos);
                    }
                    return;
                }
            }
        }
        self.pending.clear();
        self.stored.clear();
        self.chain.clear();
        self.chain_start = None;
        self.carried = ModelSnaps::default();
        self.typed = [None; 2];
        self.formulas = [None, None];
        self.settled = [None; 2];
        self.sizes.clear();
        self.size_side = None;
        self.side_held = false;
    }
}

/// Transactions produced by one tool interaction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolOutput {
    pub changes: Vec<SketchChange>,
    /// The formulas typed for the dimensions among `changes`, by their ids.
    pub formulas: Vec<(Uuid, Expression)>,
    /// Constraints of `changes` that inference added, as opposed to the shape's own, and what snapped.
    pub inferred: Vec<(Uuid, Uuid)>,
    /// True when the shape completed and pending was reset.
    pub committed: bool,
    /// True when the tool is done and hands back to selection.
    pub finished: bool,
}

/// Hands out the ids of one click's changes in order, the same ones on every call.
struct Ids<'a> {
    pool: &'a mut Vec<Uuid>,
    next: usize,
}

impl Ids<'_> {
    fn take(&mut self) -> Uuid {
        if self.next == self.pool.len() {
            self.pool.push(Uuid::new_v4());
        }
        self.next += 1;
        self.pool[self.next - 1]
    }
}

/// Infers where `subject` lands with `shape` drawn on `sketch`, never on what `shape` adds, at the cursor when the tool is free.
fn infer_drawn(
    sketch: &Sketch,
    shape: &[SketchChange],
    subject: Uuid,
    cursor: Cursor,
    classified: &mut Classified,
    state: &ToolState,
    center: Option<Point2D>,
) -> Inference {
    if state.free {
        return Inference {
            pos: cursor.pos,
            constraints: vec![],
        };
    }
    let mut trial = sketch.clone();
    let mut excluded = Vec::new();
    for change in shape {
        if let SketchChange::AddPoint { id, .. } | SketchChange::AddEntity { id, .. } = change {
            excluded.push(*id);
        }
        trial.apply_change(change.clone());
    }
    let reach = AxisReach::drawn(state.touch, cursor.px_per_world);
    // A held size fixes how far the point lies, so only a line's direction still snaps.
    if state.holds_size() {
        return infer_direction(&trial, subject, cursor, reach, classified);
    }
    // A rim never lands on its own center.
    if let Some(center) = center {
        excluded.extend(
            trial
                .points
                .iter()
                .map(|(id, p)| (*id, p.pos))
                .chain([(ORIGIN, Point2D::default())])
                .filter(|(_, pos)| dist2d(*pos, center) < 1e-9)
                .map(|(id, _)| id),
        );
    }
    infer(
        &trial,
        subject,
        cursor,
        Rules {
            excluded: &excluded,
            refused: &[],
            reach: Some(reach),
        },
        &state.model,
        classified,
    )
}

/// A free point at `pos`.
const fn add_point(id: Uuid, pos: Point2D) -> SketchChange {
    SketchChange::AddPoint {
        id,
        point: SketchPoint { pos, fixed: false },
    }
}

/// Places `subject` where `inference` puts it. Entities only reference
/// stored points they can move, so landing on a fixed point or the origin
/// adds a new point coincident with it, landing on another point reuses it.
fn materialize(sketch: &Sketch, subject: Uuid, inference: &Inference, ids: &mut Ids) -> Placed {
    let held = inference
        .constraints
        .first()
        .filter(|c| holds_point(c, subject));
    match held {
        Some(SketchConstraint::Coincident { b, .. }) if *b != ORIGIN && !is_fixed(sketch, *b) => {
            Placed {
                point: *b,
                pos: inference.pos,
                changes: vec![],
                inferred: vec![],
            }
        }
        _ => {
            let mut changes = vec![add_point(subject, inference.pos)];
            let mut inferred = vec![];
            if let Some(constraint) = held {
                let id = ids.take();
                changes.push(SketchChange::AddConstraint {
                    id,
                    constraint: constraint.clone(),
                });
                inferred.push((id, subject));
            }
            Placed {
                point: subject,
                pos: inference.pos,
                changes,
                inferred,
            }
        }
    }
}

/// Whether a line from `start` to the stored point `end` closes a loop: `end` is the chain's
/// first point or the free end of the curves joined to `start`, through shared points or Coincident.
pub(super) fn closes_loop(sketch: &Sketch, start: Uuid, end: Uuid, chain_start: Uuid) -> bool {
    let ends: Vec<[Uuid; 2]> = sketch
        .entities
        .iter()
        .filter_map(|(_, entity)| match entity {
            SketchEntity::Line { start, end }
            | SketchEntity::Arc { start, end, .. }
            | SketchEntity::EllipticalArc { start, end, .. } => Some([*start, *end]),
            SketchEntity::Spline {
                through,
                closed: false,
            } => Some([through.first()?.point, through.last()?.point]),
            _ => None,
        })
        .collect();
    let coincident: Vec<[Uuid; 2]> = sketch
        .constraints
        .iter()
        .filter_map(|(_, c)| match c {
            SketchConstraint::Coincident { a, b } => Some([*a, *b]),
            _ => None,
        })
        .collect();
    let corner = joined(end, &coincident);
    if corner.contains(&chain_start) {
        return true;
    }
    if ends.iter().flatten().filter(|p| corner.contains(p)).count() != 1 {
        return false;
    }
    let joins: Vec<[Uuid; 2]> = coincident.into_iter().chain(ends).collect();
    joined(start, &joins).contains(&end)
}

/// The points a line from `start` closes a loop on, those [`closes_loop`] takes.
fn loop_ends(sketch: &Sketch, start: Uuid, chain_start: Uuid) -> Vec<Uuid> {
    let mut ends: Vec<Uuid> = (sketch.entities.iter())
        .flat_map(|(_, entity)| match entity {
            SketchEntity::Line { start, end }
            | SketchEntity::Arc { start, end, .. }
            | SketchEntity::EllipticalArc { start, end, .. } => vec![*start, *end],
            SketchEntity::Spline { through, .. } => (through.first().into_iter())
                .chain(through.last())
                .map(|p| p.point)
                .collect(),
            _ => vec![],
        })
        .collect();
    ends.sort_unstable();
    // Curves meet in a point two of them share, which is no free end.
    let mut free: Vec<Uuid> = (ends.chunk_by(|a, b| a == b))
        .filter(|same| same.len() == 1 && same[0] != start && same[0] != chain_start)
        .map(|same| same[0])
        .filter(|end| closes_loop(sketch, start, *end, chain_start))
        .collect();
    free.push(chain_start);
    free
}

/// `point` and the points `joins` link it to, directly or through others, never through the origin.
fn joined(point: Uuid, joins: &[[Uuid; 2]]) -> Vec<Uuid> {
    let mut reached = vec![point];
    let mut next = 0;
    while let Some(&point) = reached.get(next) {
        next += 1;
        for &[a, b] in joins {
            let other = if a == point {
                b
            } else if b == point {
                a
            } else {
                continue;
            };
            if other != ORIGIN && !reached.contains(&other) {
                reached.push(other);
            }
        }
    }
    reached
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

/// What a click at the cursor would do.
struct Proposal {
    output: ToolOutput,
    /// Points placed toward the shape after the click.
    pending: Vec<Placed>,
    chain_start: Option<Uuid>,
    /// The spline the next click extends.
    drawing: Option<Uuid>,
    /// Constraints the click adds.
    hints: Vec<SketchConstraint>,
    /// Where the click lands.
    pos: Point2D,
    /// What to draw when the click completes no shape, else the pending points.
    guide: Vec<Point2D>,
    /// Dimensions measuring the completed shape's sizes, in the order of [`size_names`].
    sizes: Vec<SketchConstraint>,
    /// What `sizes` measure on while the click completes no shape.
    trial: Vec<SketchChange>,
    /// How a line with a typed length closes the chain, `None` while it does not.
    close: Option<Close>,
}

/// How a line with a typed length closes its chain.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Close {
    /// The pointer lies on a point that closes it, which goes before the length.
    AtPointer,
    /// The length ends on such a point.
    AtLength,
}

/// Where a cursor lands on the sketch plane, in sketch units, with the screen pixels per unit there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cursor {
    pub pos: Point2D,
    pub px_per_world: f64,
}

fn propose(
    tool: SketchTool,
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
) -> Proposal {
    let proposal = propose_sized(tool, state, ids, classified, cursor, sketch);
    if tool != SketchTool::Line || state.free || !state.holds_size() {
        return proposal;
    }
    // A typed length would stop short of the point that closes the chain, which wins over it, and
    // one that ends right on the point would not join it.
    let aimed = state.placing == Placing::Click
        && (state.closing.iter())
            .any(|at| dist2d(*at, cursor.pos) * cursor.px_per_world <= POINT_SNAP_PX);
    let landed = state.pending.first().and_then(|start| {
        let length = dist2d(start.pos, proposal.pos);
        // The pointer only points the way roughly, so the length decides.
        (state.closing.iter().copied()).find(|at| {
            (dist2d(start.pos, *at) - length).abs() <= JOIN_DISTANCE
                && dist2d(*at, proposal.pos) * cursor.px_per_world <= POINT_SNAP_PX
        })
    });
    let (pos, close) = match landed {
        _ if aimed => (cursor.pos, Close::AtPointer),
        Some(at) => (at, Close::AtLength),
        None => return proposal,
    };
    let untyped = ToolState {
        typed: [None; 2],
        ..state.clone()
    };
    ids.next = 0;
    let cursor = Cursor { pos, ..cursor };
    let closing = propose_sized(tool, &untyped, ids, classified, cursor, sketch);
    if closing.output.finished {
        Proposal {
            close: Some(close),
            ..closing
        }
    } else {
        proposal
    }
}

/// What a click at the cursor does with the typed sizes held.
fn propose_sized(
    tool: SketchTool,
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
) -> Proposal {
    let cursor = sizes::sized(tool, state, cursor);
    let mut proposal = Proposal {
        output: ToolOutput::default(),
        pending: state.pending.clone(),
        chain_start: state.chain_start,
        drawing: state.drawing,
        hints: vec![],
        pos: cursor.pos,
        guide: vec![],
        sizes: vec![],
        trial: vec![],
        close: None,
    };
    match tool {
        SketchTool::Select | SketchTool::Project | SketchTool::Constrain(_) => {}
        SketchTool::Trim => {
            trim_click(
                &edit_snap(sketch, cursor.pos, cursor.px_per_world),
                sketch,
                &mut proposal.output,
            );
        }
        SketchTool::Extend => {
            extend_click(
                &edit_snap(sketch, cursor.pos, cursor.px_per_world),
                sketch,
                &mut proposal.output,
            );
        }
        SketchTool::Point => point(state, ids, classified, cursor, sketch, &mut proposal),
        SketchTool::Line | SketchTool::Rectangle | SketchTool::Circle | SketchTool::Arc => {
            draw(tool, state, ids, classified, cursor, sketch, &mut proposal);
        }
        SketchTool::Ellipse | SketchTool::EllipticalArc => {
            ellipse::draw(tool, state, ids, classified, cursor, sketch, &mut proposal);
        }
        SketchTool::Spline => {
            spline::draw(state, ids, classified, cursor, sketch, &mut proposal);
        }
        SketchTool::Text => {
            text::draw(state, ids, classified, cursor, sketch, &mut proposal);
        }
        SketchTool::CenterRectangle
        | SketchTool::ThreePointRectangle
        | SketchTool::TwoPointCircle
        | SketchTool::ThreePointCircle
        | SketchTool::CenterArc
        | SketchTool::TangentArc
        | SketchTool::Slot
        | SketchTool::Polygon
        | SketchTool::CircumscribedPolygon => {
            variants::draw(tool, state, ids, classified, cursor, sketch, &mut proposal);
        }
    }
    proposal
}

/// The changes of the placed points, in order.
fn placed_changes<'a>(
    placed: impl IntoIterator<Item = &'a Placed>,
) -> (Vec<SketchChange>, Vec<(Uuid, Uuid)>) {
    let mut changes = vec![];
    let mut inferred = vec![];
    for p in placed {
        changes.extend(p.changes.iter().cloned());
        inferred.extend(&p.inferred);
    }
    (changes, inferred)
}

/// The proposal of a drawing tool's click.
fn draw(
    tool: SketchTool,
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let subject = ids.take();
    let new_point = add_point(subject, cursor.pos);
    // A circle's rim click and an arc's third click only give a position.
    let position_only = matches!(
        (tool, state.pending.len()),
        (SketchTool::Circle, 1) | (SketchTool::Arc, 2)
    );
    let line = (tool == SketchTool::Line).then(|| ids.take());
    let mut shape = placed_changes(&state.pending).0;
    shape.push(new_point);
    if let (Some(line), Some(start)) = (line, state.pending.first()) {
        shape.push(SketchChange::AddEntity {
            id: line,
            entity: SketchEntity::Line {
                start: start.point,
                end: subject,
            },
        });
    }
    let center = state
        .pending
        .first()
        .filter(|_| position_only && tool == SketchTool::Circle)
        .map(|center| center.pos);
    let inference = infer_drawn(sketch, &shape, subject, cursor, classified, state, center);
    proposal.pos = inference.pos;
    if position_only {
        complete_position_only(
            tool,
            state,
            ids,
            classified,
            (&inference, subject, cursor.px_per_world),
            sketch,
            proposal,
        );
        return;
    }
    let placed = materialize(sketch, subject, &inference, ids);
    let Some(first) = state.pending.first() else {
        proposal.hints = inference.constraints;
        proposal.pending = vec![placed];
        return;
    };
    match tool {
        SketchTool::Line => {
            let Some(line) = line else { return };
            if dist2d(first.pos, placed.pos) < 1e-12 {
                return;
            }
            let on_line = inference
                .constraints
                .iter()
                .filter(|c| !holds_point(c, subject));
            let (changes, inferred) = line_changes(first, &placed, line, on_line, ids);
            let chain_start = state.chain_start.unwrap_or(first.point);
            let closes = closes_loop(sketch, first.point, placed.landed_on(), chain_start);
            proposal.pending = if closes {
                vec![]
            } else {
                vec![Placed {
                    point: placed.point,
                    pos: placed.pos,
                    changes: vec![],
                    inferred: vec![],
                }]
            };
            proposal.chain_start = (!closes).then_some(chain_start);
            proposal.hints = inference.constraints;
            proposal.sizes = sizes::line_sizes((first.point, placed.point), first.pos, placed.pos);
            proposal.output = ToolOutput {
                changes,
                inferred,
                committed: true,
                finished: closes,
                formulas: Vec::new(),
            };
        }
        SketchTool::Rectangle => {
            proposal.hints = inference.constraints;
            if let Some((output, [p0, p1, _, p3])) = rectangle(first, &placed, ids) {
                proposal.pending = vec![];
                proposal.output = output;
                // The sides through the first corner hold the sizes, so their values stay reachable.
                proposal.sizes = sizes::rectangle_sizes((p0, p1), (p3, p0), first.pos, placed.pos);
            } else {
                let (c0, c2) = (first.pos, placed.pos);
                proposal.guide = vec![
                    c0,
                    Point2D::new(c2.x, c0.y),
                    c2,
                    Point2D::new(c0.x, c2.y),
                    c0,
                ];
            }
        }
        _ => {
            proposal.hints = inference.constraints;
            proposal.pending = state.pending.iter().cloned().chain([placed]).collect();
        }
    }
}

/// The proposal of a Point click, which adds nothing on a point the sketch can move already.
fn point(
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let subject = ids.take();
    let shape = [add_point(subject, cursor.pos)];
    let inference = infer_drawn(sketch, &shape, subject, cursor, classified, state, None);
    proposal.pos = inference.pos;
    let placed = materialize(sketch, subject, &inference, ids);
    proposal.hints = placed
        .changes
        .iter()
        .filter_map(|change| match change {
            SketchChange::AddConstraint { constraint, .. } => Some(constraint.clone()),
            _ => None,
        })
        .collect();
    proposal.output = ToolOutput {
        committed: !placed.changes.is_empty(),
        changes: placed.changes,
        inferred: placed.inferred,
        finished: false,
        formulas: Vec::new(),
    };
}

/// The line `line` from `start` to `end` with the constraints inference gave it.
fn line_changes<'a>(
    start: &Placed,
    end: &Placed,
    line: Uuid,
    on_line: impl Iterator<Item = &'a SketchConstraint>,
    ids: &mut Ids,
) -> (Vec<SketchChange>, Vec<(Uuid, Uuid)>) {
    let (mut changes, mut inferred) = placed_changes([start, end]);
    changes.push(SketchChange::AddEntity {
        id: line,
        entity: SketchEntity::Line {
            start: start.point,
            end: end.point,
        },
    });
    for constraint in on_line {
        let id = ids.take();
        changes.push(SketchChange::AddConstraint {
            id,
            constraint: constraint.clone(),
        });
        inferred.push((id, line));
    }
    (changes, inferred)
}

/// The rectangle with opposite corners `first` and `corner` and its corners in order, `None` when it has no area.
fn rectangle(first: &Placed, corner: &Placed, ids: &mut Ids) -> Option<(ToolOutput, [Uuid; 4])> {
    let (c0, c2) = (first.pos, corner.pos);
    if (c0.x - c2.x).abs() < 1e-12 || (c0.y - c2.y).abs() < 1e-12 {
        return None;
    }
    let (mut changes, inferred) = placed_changes([first, corner]);
    let (p0, p2) = (first.point, corner.point);
    let (p1, p3) = (ids.take(), ids.take());
    changes.push(add_point(p1, Point2D::new(c2.x, c0.y)));
    changes.push(add_point(p3, Point2D::new(c0.x, c2.y)));
    let lines: Vec<Uuid> = (0..4).map(|_| ids.take()).collect();
    for (line, (start, end)) in lines.iter().zip([(p0, p1), (p1, p2), (p2, p3), (p3, p0)]) {
        changes.push(SketchChange::AddEntity {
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
        changes.push(SketchChange::AddConstraint {
            id: ids.take(),
            constraint,
        });
    }
    Some((
        ToolOutput {
            changes,
            inferred,
            committed: true,
            finished: false,
            formulas: Vec::new(),
        },
        [p0, p1, p2, p3],
    ))
}

/// Completes a circle at its rim click or an arc at its third click `subject`, through or tangent to where `inference` put it.
fn complete_position_only(
    tool: SketchTool,
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    (inference, subject, px_per_world): (&Inference, Uuid, f64),
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let at = inference.pos;
    let landing = inference.constraints.first();
    let on = match landing {
        Some(SketchConstraint::Coincident { a, b }) if *a == subject => Some(*b),
        _ => None,
    };
    let (mut changes, mut inferred, round, center) = match (tool, state.pending.as_slice()) {
        (SketchTool::Circle, [center]) => {
            let radius = dist2d(center.pos, at);
            if radius < 1e-12 {
                return;
            }
            let (mut changes, inferred) = placed_changes([center]);
            let circle = ids.take();
            changes.push(SketchChange::AddEntity {
                id: circle,
                entity: SketchEntity::Circle {
                    center: center.point,
                    radius,
                },
            });
            proposal.sizes = vec![SketchConstraint::Radius {
                entity: circle,
                value: radius,
            }];
            (changes, inferred, circle, center.pos)
        }
        (SketchTool::Arc, [start, end]) => {
            let (s, e) = (start.pos, end.pos);
            let Some(center) = circumcenter(s, e, at) else {
                proposal.guide = vec![s, e];
                return;
            };
            let start_angle = (s.y - center.y).atan2(s.x - center.x);
            let end_angle = (e.y - center.y).atan2(e.x - center.x);
            let mid_angle = (at.y - center.y).atan2(at.x - center.x);
            let sweep = (end_angle - start_angle).rem_euclid(TAU);
            let mid_offset = (mid_angle - start_angle).rem_euclid(TAU);
            // Flip so the ccw sweep passes through the third click.
            let (from, to) = if mid_offset > sweep {
                (end.point, start.point)
            } else {
                (start.point, end.point)
            };
            let center_id = ids.take();
            let arc = ids.take();
            let mut changes = vec![add_point(center_id, center)];
            let (placed, inferred) = placed_changes([start, end]);
            changes.extend(placed);
            changes.push(SketchChange::AddEntity {
                id: arc,
                entity: SketchEntity::Arc {
                    center: center_id,
                    start: from,
                    end: to,
                },
            });
            for placed in [start, end].into_iter().filter(|_| !state.free) {
                proposal
                    .hints
                    .extend(end_tangent(sketch, placed.point, placed.pos, center, arc));
            }
            (changes, inferred, arc, center)
        }
        _ => return,
    };
    proposal.pending = vec![];
    proposal
        .hints
        .extend(on.map(|point| SketchConstraint::PointOnEntity {
            point,
            entity: round,
        }));
    proposal.hints.extend(rim_tangent(
        sketch,
        landing,
        round,
        center,
        at,
        px_per_world,
    ));
    proposal.hints = add_inferred(
        sketch,
        std::mem::take(&mut proposal.hints),
        round,
        (&mut changes, &mut inferred),
        ids,
        classified,
    );
    proposal.output = ToolOutput {
        changes,
        inferred,
        committed: true,
        finished: false,
        formulas: Vec::new(),
    };
}

/// Adds the `hints` that take freedom from `sketch` with `changes` drawn, inferred for `subject`, returning them.
fn add_inferred(
    sketch: &Sketch,
    hints: Vec<SketchConstraint>,
    subject: Uuid,
    (changes, inferred): (&mut Vec<SketchChange>, &mut Vec<(Uuid, Uuid)>),
    ids: &mut Ids,
    classified: &mut Classified,
) -> Vec<SketchConstraint> {
    let mut drawn = sketch.clone();
    for change in changes.iter() {
        drawn.apply_change(change.clone());
    }
    let mut kept: Vec<SketchConstraint> = vec![];
    for constraint in hints {
        if classified.takes_freedom(&drawn, &kept, &constraint) {
            kept.push(constraint);
        }
    }
    for constraint in &kept {
        let id = ids.take();
        changes.push(SketchChange::AddConstraint {
            id,
            constraint: constraint.clone(),
        });
        inferred.push((id, subject));
    }
    kept
}

/// Whether each click of `tool` goes on from the last one until a click on its check dot.
#[must_use]
pub const fn draws_chain(tool: SketchTool) -> bool {
    matches!(tool, SketchTool::Line | SketchTool::Spline)
}

/// Whether a line click lands on the chain end's check dot: it snaps onto the end, or lies
/// within the dot while nothing snaps, so a nearer point or a closing click draws instead.
fn on_check_dot(state: &ToolState, proposal: &Proposal, px_per_world: f64) -> bool {
    state.chain_end().is_some_and(|end| {
        let px = dist2d(proposal.pos, end) * px_per_world;
        if state.free {
            px <= f64::from(CHECK_DOT_RADIUS)
        } else {
            px < 1e-6 && !proposal.output.committed
        }
    })
}

/// The points of `pending` that `sketch` holds or `changes` add.
fn stored_points(pending: &[Placed], sketch: &Sketch, changes: &[SketchChange]) -> Vec<Uuid> {
    let added = |point: Uuid| {
        changes
            .iter()
            .any(|change| matches!(change, SketchChange::AddPoint { id, .. } if *id == point))
    };
    pending
        .iter()
        .filter(|p| p.changes.is_empty())
        .map(|p| p.point)
        .filter(|point| sketch.points.iter().any(|(id, _)| id == point) || added(*point))
        .collect()
}

/// The points placed toward a shape and what their constraints refer to.
fn pending_refs(pending: &[Placed]) -> Vec<Uuid> {
    pending
        .iter()
        .flat_map(|p| {
            p.changes
                .iter()
                .flat_map(|change| match change {
                    SketchChange::AddConstraint { constraint, .. } => constraint.refs(),
                    _ => vec![],
                })
                .chain([p.point])
        })
        .collect()
}

/// Feed one primary click at `cursor` into the active tool.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn tool_click(
    tool: SketchTool,
    state: &mut ToolState,
    cursor: Cursor,
    sketch: &Sketch,
) -> ToolOutput {
    if matches!(tool, SketchTool::CenterArc | SketchTool::EllipticalArc) {
        variants::track_sweep(state, cursor.pos);
    }
    state.aim_click(tool, cursor);
    if !drag_draws(tool) {
        state.preview.clear();
    }
    // Trim and Extend act on the sketch's own curves only.
    state.model = if drag_draws(tool) {
        state.model.with(&state.carried)
    } else {
        ModelSnaps::default()
    };
    let held = sketch;
    let sketch = &state.model.onto(sketch);
    let mut pool = std::mem::take(&mut state.ids);
    let mut classified = std::mem::take(&mut state.classified);
    let proposal = propose(
        tool,
        state,
        &mut Ids {
            pool: &mut pool,
            next: 0,
        },
        &mut classified,
        cursor,
        sketch,
    );
    state.classified = classified;
    // A held size of 0 lands on the dot from anywhere, so only a click on the dot itself counts.
    let aimed = !state.holds_size()
        || state.chain_end().is_some_and(|end| {
            dist2d(cursor.pos, end) * cursor.px_per_world <= f64::from(CHECK_DOT_RADIUS)
        });
    if draws_chain(tool) && aimed && on_check_dot(state, &proposal, cursor.px_per_world) {
        state.end_chain();
        return ToolOutput {
            finished: true,
            ..ToolOutput::default()
        };
    }
    if state.holds_size()
        && !proposal.output.committed
        && proposal.pending.len() == state.pending.len()
    {
        // A held size keeps the points until the shape has an area.
        state.ids = pool;
        return ToolOutput::default();
    }
    if proposal.output.committed && state.holds_size() {
        state.typed_placed = state.pending.first().map(|p| p.pos);
    }
    match (proposal.chain_start, state.pending.first()) {
        (None, _) => state.chain.clear(),
        (Some(_), Some(previous)) if proposal.output.committed => {
            state.chain.push(previous.point);
        }
        _ => {}
    }
    state.pending = proposal.pending;
    state.chain_start = proposal.chain_start;
    state.drawing = proposal.drawing;
    if !matches!(state.pending.len(), 2 | 4) {
        state.sweep = 0.0;
    }
    state.carried = state.model.used_by(&pending_refs(&state.pending));
    let mut out = proposal.output;
    state.stored = stored_points(&state.pending, held, &out.changes);
    out.changes = state.model.stored_in(out.changes);
    out.changes.extend(mark_automatic(&out.inferred));
    if draws_chain(tool) {
        state.find_closers(held, &out.changes);
    }
    if out.committed {
        let formulas = std::mem::take(&mut state.formulas);
        let typed = match proposal.close {
            None => sizes::typed_dimensions(tool, state, &proposal.sizes),
            Some(Close::AtPointer) => vec![],
            Some(Close::AtLength) => {
                let typed = sizes::typed_dimensions(tool, state, &proposal.sizes);
                sizes::taking_freedom(held, &out.changes, typed)
            }
        };
        for (index, id, change) in typed {
            out.changes.push(change);
            out.formulas
                .extend(formulas[index].clone().map(|f| (id, f)));
        }
        state.preview.clear();
        state.settled = [None; 2];
    }
    if out.committed || !sizes::shown(tool, state.pending.len()) {
        if !out.committed {
            state.settle_sizes();
        }
        state.typed = [None; 2];
    }
    state.clicked = Some(cursor.pos);
    state.size_side = None;
    state.side_held = false;
    state.line_side = None;
    let at = state.pending.first().map_or(cursor.pos, |p| p.pos);
    state.sizes = sizes::live(tool, state, at, &[], None);
    out.finished |=
        out.committed && drag_draws(tool) && !draws_chain(tool) && tool != SketchTool::Point;
    out
}

/// What a Trim or Extend click at `snap` removes or adds, for the renderer.
#[must_use]
pub fn edit_preview(
    tool: SketchTool,
    snap: &Snap,
    sketch: &Sketch,
) -> Vec<(PreviewLine, Vec<Point2D>)> {
    let Snap::OnEntity(entity, at) = *snap else {
        return vec![];
    };
    match tool {
        SketchTool::Trim => {
            modeling_module::operation::sketch_edit::trimmed_piece(sketch, entity, at)
                .map_or_else(Vec::new, |piece| {
                    vec![(PreviewLine::Removed, piece.points(128))]
                })
        }
        SketchTool::Extend => extension(snap, sketch)
            .and_then(|(endpoint, changes)| {
                let to = match changes.first()? {
                    SketchChange::MovePoint { pos, .. } => pos,
                    SketchChange::AddPoint { point, .. } => &point.pos,
                    _ => return None,
                };
                let from = point_pos(sketch, endpoint, &[])?;
                let added = match sketch.entity(entity)? {
                    arc @ SketchEntity::EllipticalArc { end, .. } => {
                        let oval = OvalPart::of(sketch, &arc)?.oval;
                        let (start, stop) = if end == endpoint {
                            (oval.toward(from), oval.toward(*to))
                        } else {
                            (oval.toward(*to), oval.toward(from))
                        };
                        let sweep = (stop - start).rem_euclid(TAU);
                        OvalPart { oval, start, sweep }.points(128)
                    }
                    SketchEntity::Arc { center, end, .. } => {
                        let c = point_pos(sketch, center, &[])?;
                        let angle = |p: Point2D| (p.y - c.y).atan2(p.x - c.x);
                        let (start, stop) = if end == endpoint {
                            (angle(from), angle(*to))
                        } else {
                            (angle(*to), angle(from))
                        };
                        modeling_module::profile::FragmentCurve::Arc {
                            center: c,
                            radius: dist2d(c, from),
                            start,
                            end: start + (stop - start).rem_euclid(TAU),
                        }
                        .points(128)
                    }
                    _ => vec![from, *to],
                };
                Some(vec![(PreviewLine::Curve, added)])
            })
            .unwrap_or_default(),
        _ => vec![],
    }
}

/// Trims the fragment of the curve under the click.
fn trim_click(snap: &Snap, sketch: &Sketch, out: &mut ToolOutput) {
    let Snap::OnEntity(entity, at) = *snap else {
        return;
    };
    if let Some(changes) =
        modeling_module::operation::sketch_edit::trim_changes(sketch, entity, at, Uuid::new_v4)
    {
        out.changes.extend(changes);
        out.committed = true;
    }
}

/// Extends the end of the curve under the click nearest to it, up to the first curve it would hit.
fn extend_click(snap: &Snap, sketch: &Sketch, out: &mut ToolOutput) {
    if let Some((_, changes)) = extension(snap, sketch) {
        out.changes.extend(changes);
        out.committed = true;
    }
}

/// The end of the curve at `snap` an Extend click takes further, and the changes doing so.
fn extension(snap: &Snap, sketch: &Sketch) -> Option<(Uuid, Vec<SketchChange>)> {
    let Snap::OnEntity(entity, at) = *snap else {
        return None;
    };
    let endpoint = sketch
        .end_points(entity)?
        .into_iter()
        .filter_map(|p| Some((p, dist2d(point_pos(sketch, p, &[])?, at))))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(p, _)| p)?;
    let changes = modeling_module::operation::sketch_edit::extend_changes(
        sketch,
        entity,
        endpoint,
        Uuid::new_v4,
    )?;
    Some((endpoint, changes))
}

/// The glyph kind of an inferred constraint.
#[must_use]
pub const fn hint(constraint: &SketchConstraint) -> Option<ConstraintKind> {
    Some(match constraint {
        SketchConstraint::Coincident { .. } | SketchConstraint::PointOnEntity { .. } => {
            ConstraintKind::Coincident
        }
        SketchConstraint::Midpoint { .. } => ConstraintKind::Midpoint,
        SketchConstraint::Horizontal { .. } | SketchConstraint::HorizontalPoints { .. } => {
            ConstraintKind::Horizontal
        }
        SketchConstraint::Vertical { .. } | SketchConstraint::VerticalPoints { .. } => {
            ConstraintKind::Vertical
        }
        SketchConstraint::Parallel { .. } => ConstraintKind::Parallel,
        SketchConstraint::Perpendicular { .. } => ConstraintKind::Perpendicular,
        SketchConstraint::Tangent { .. } => ConstraintKind::Tangent,
        SketchConstraint::Symmetric { .. } => ConstraintKind::Symmetric,
        _ => return None,
    })
}

/// How the preview draws the new shape `id` of `drawn`.
fn new_strokes(drawn: &Sketch, id: Uuid) -> Vec<(PreviewLine, Vec<Point2D>)> {
    // A text says nothing yet, so what it will stand on shows.
    let id = drawn.text(id).map_or(id, |text| text.on);
    let line = if drawn.construction.contains(&id) {
        PreviewLine::Construction
    } else {
        PreviewLine::Curve
    };
    // No shape a tool draws holds letters.
    entity_strokes(drawn, id, &[], &[], &NoProject)
        .into_iter()
        .map(|stroke| (line, stroke))
        .collect()
}

/// Shows what a drawing tool's click at `cursor` adds and returns where it would land.
pub fn tool_hover(
    tool: SketchTool,
    state: &mut ToolState,
    cursor: Cursor,
    sketch: &Sketch,
) -> Point2D {
    follow(tool, state, cursor, sketch, false)
}

/// [`tool_hover`], which keeps the sizes on a chain's check dot while one of them is `typing`.
fn follow(
    tool: SketchTool,
    state: &mut ToolState,
    cursor: Cursor,
    sketch: &Sketch,
    typing: bool,
) -> Point2D {
    if !drag_draws(tool) {
        state.hints.clear();
        state.preview.clear();
        return cursor.pos;
    }
    if matches!(tool, SketchTool::CenterArc | SketchTool::EllipticalArc) {
        variants::track_sweep(state, cursor.pos);
    }
    state.cursor = Some(cursor);
    state.model = state.model.with(&state.carried);
    let sketch = &state.model.onto(sketch);
    let mut pool = std::mem::take(&mut state.ids);
    let mut classified = std::mem::take(&mut state.classified);
    let proposal = propose(
        tool,
        state,
        &mut Ids {
            pool: &mut pool,
            next: 0,
        },
        &mut classified,
        cursor,
        sketch,
    );
    state.classified = classified;
    state.ids = pool;
    let typing = typing || state.holds_size();
    if draws_chain(tool) && !typing && on_check_dot(state, &proposal, cursor.px_per_world) {
        state.hints.clear();
        state.preview.clear();
        state.sizes.clear();
        return proposal.pos;
    }
    state.hints = proposal
        .hints
        .into_iter()
        .filter(|c| hint(c).is_some())
        .collect();
    let with = |changes: &[SketchChange]| {
        let mut drawn = sketch.clone();
        for change in changes {
            drawn.apply_change(change.clone());
        }
        drawn
    };
    let drawn = proposal
        .output
        .committed
        .then(|| with(&proposal.output.changes));
    let trial = (!proposal.trial.is_empty()).then(|| with(&proposal.trial));
    state.sizes = sizes::live(
        tool,
        state,
        proposal.pos,
        &proposal.sizes,
        drawn.as_ref().or(trial.as_ref()),
    );
    sizes::hold_side(tool, state, proposal.pos, cursor.px_per_world);
    sizes::hold_line_side(state, sketch, cursor.px_per_world);
    state.preview = if tool == SketchTool::Point {
        proposal
            .output
            .committed
            .then(|| (PreviewLine::Point, vec![proposal.pos]))
            .into_iter()
            .collect()
    } else if let Some(drawn) = &drawn {
        proposal
            .output
            .changes
            .iter()
            .flat_map(|change| match change {
                SketchChange::AddEntity { id, .. }
                | SketchChange::AddSplinePoint { entity: id, .. }
                | SketchChange::SetSplineClosed { entity: id, .. } => vec![*id],
                SketchChange::SetPolygon { id, polygon } => polygon
                    .parts(*id)
                    .into_iter()
                    .map(|(part, _)| part)
                    .collect(),
                _ => vec![],
            })
            .flat_map(|id| new_strokes(drawn, id))
            .collect()
    } else if proposal.guide.is_empty() {
        vec![(
            PreviewLine::Guide,
            proposal.pending.iter().map(|p| p.pos).collect(),
        )]
    } else {
        vec![(PreviewLine::Guide, proposal.guide)]
    };
    proposal.pos
}

/// Holds size `index` at `value`, or frees it, and returns where the click would land.
pub fn type_size(
    tool: SketchTool,
    state: &mut ToolState,
    index: usize,
    value: Option<f64>,
    sketch: &Sketch,
) -> Option<Point2D> {
    *state.typed.get_mut(index)? = value;
    let cursor = state.cursor?;
    Some(follow(tool, state, cursor, sketch, true))
}

/// Places the shape being drawn as a click at the last cursor would, a line with its typed length.
#[must_use]
pub fn place_at_cursor(
    tool: SketchTool,
    state: &mut ToolState,
    sketch: &Sketch,
) -> Option<ToolOutput> {
    let cursor = state.cursor?;
    state.placing = Placing::Enter;
    let out = tool_click(tool, state, cursor, sketch);
    state.placing = Placing::Click;
    Some(out)
}

/// One selected sketch element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SketchPick {
    Point(Uuid),
    Entity(Uuid),
}

/// `MovePoint` and `SetCircleRadius` transactions for every previewed position and radius that
/// changed, pattern copies left to their sources.
#[must_use]
pub fn drag_release_changes(
    sketch: &Sketch,
    preview: &[(Uuid, Point2D)],
    radii: &[(Uuid, f64)],
) -> Vec<SketchChange> {
    let mut copies: std::collections::HashSet<Uuid> = sketch
        .pattern_copies()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    copies.extend(sketch.turned_corners());
    let stored: std::collections::HashMap<Uuid, Point2D> =
        sketch.points.iter().map(|(id, p)| (*id, p.pos)).collect();
    // Solver noise stays below this, so a drag that moves nothing commits nothing.
    preview
        .iter()
        .filter(|(id, pos)| {
            !copies.contains(id) && stored.get(id).is_some_and(|p| dist2d(*p, *pos) > 1e-9)
        })
        .map(|(id, pos)| SketchChange::MovePoint { id: *id, pos: *pos })
        .chain(
            radii
                .iter()
                .filter(|(id, radius)| {
                    !copies.contains(id)
                        && sketch
                            .entity(*id)
                            .and_then(|e| e.saved_radius())
                            .is_some_and(|r| (r - radius).abs() > 1e-9)
                })
                .map(|(id, radius)| SketchChange::SetCircleRadius {
                    id: *id,
                    radius: *radius,
                }),
        )
        .collect()
}

/// Whether nothing but a Horizontal is built on the construction line `line`.
fn is_bare(sketch: &Sketch, line: Uuid) -> bool {
    sketch.construction.contains(&line)
        && sketch.entity(line).is_some_and(|entity| {
            if !matches!(entity, SketchEntity::Line { .. }) {
                return false;
            }
            let ends = entity.points();
            let used = |id: &Uuid| *id == line || ends.contains(id);
            let others = sketch.entities.iter().filter(|(id, _)| *id != line);
            !others
                .flat_map(|(_, e)| e.points())
                .any(|p| ends.contains(&p))
                && sketch.constraints.iter().all(|(_, c)| {
                    matches!(c, SketchConstraint::Horizontal { .. }) || !c.refs().iter().any(used)
                })
        })
}

/// Changes deleting the picked elements plus the endpoints of deleted
/// entities that no remaining entity or fillet uses, and the line of a deleted text.
#[must_use]
pub fn delete_changes(sketch: &Sketch, picks: &[SketchPick]) -> Vec<SketchChange> {
    let mut polygons: Vec<Uuid> = Vec::new();
    for pick in picks {
        let (SketchPick::Point(id) | SketchPick::Entity(id)) = pick;
        if let Some((polygon, _)) = sketch.polygon_of(*id) {
            if !polygons.contains(&polygon) {
                polygons.push(polygon);
            }
        }
    }
    let picks: Vec<SketchPick> = picks
        .iter()
        .copied()
        .filter(|pick| {
            let (SketchPick::Point(id) | SketchPick::Entity(id)) = pick;
            sketch.polygon_of(*id).is_none()
        })
        .collect();
    let picks = picks.as_slice();
    let mut points: Vec<Uuid> = picks
        .iter()
        .filter_map(|pick| match pick {
            SketchPick::Point(id) if *id != ORIGIN => Some(*id),
            SketchPick::Point(_) | SketchPick::Entity(_) => None,
        })
        .collect();
    // A point projections share belongs to the one that put it there.
    let foreign = |point: &Uuid, entity: Uuid| {
        sketch
            .entities
            .iter()
            .any(|(other, _)| *other != entity && projection_points(*other).contains(point))
    };
    // A text takes the line it stood on along while nothing else is built on that.
    let lines: Vec<Uuid> = picks
        .iter()
        .filter_map(|pick| match pick {
            SketchPick::Entity(id) => Some(sketch.text(*id)?.on),
            SketchPick::Point(_) => None,
        })
        .filter(|line| {
            let kept = |text: Uuid| !picks.contains(&SketchPick::Entity(text));
            is_bare(sketch, *line) && !sketch.texts_on(*line).any(kept)
        })
        .collect();
    // A deleted point takes the entities built on it along, a spline goes on without it while two are left.
    let entities: Vec<Uuid> = sketch
        .entities
        .iter()
        .filter(|(id, entity)| {
            if let SketchEntity::Spline { through, .. } = entity {
                let left = through.iter().filter(|p| !points.contains(&p.point));
                return picks.contains(&SketchPick::Entity(*id)) || left.count() < 2;
            }
            picks.contains(&SketchPick::Entity(*id))
                || lines.contains(id)
                || entity
                    .points()
                    .iter()
                    .any(|p| points.contains(p) && !foreign(p, *id))
        })
        .map(|(id, _)| *id)
        .collect();
    let deleted_endpoints: Vec<Uuid> = sketch
        .entities
        .iter()
        .filter(|(id, _)| entities.contains(id))
        .flat_map(|(id, entity)| entity.points().into_iter().filter(|p| !foreign(p, *id)))
        .collect();
    for point in deleted_endpoints {
        let still_used = sketch.is_sharp(point)
            || sketch
                .entities
                .iter()
                .any(|(id, entity)| !entities.contains(id) && entity.points().contains(&point));
        if !still_used && !points.contains(&point) {
            points.push(point);
        }
    }
    polygons
        .into_iter()
        .map(|id| SketchChange::DeletePolygon { id })
        .chain(
            entities
                .into_iter()
                .map(|id| SketchChange::DeleteEntity { id }),
        )
        .chain(
            points
                .into_iter()
                .map(|id| SketchChange::DeletePoint { id }),
        )
        .collect()
}
