//! Zooming out after a typed size or dimension, so the geometry it changed stays in view.

use super::picking::screen_ray;
use super::sketch_mode::cursor_on_plane;
use super::state::ModelingViewportState;
use iced::time::Instant;
use modeling_module::free_curve::Chain;
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity};
use modeling_module::oval::OvalPart;
use std::collections::HashMap;
use uuid::Uuid;

/// A typed change of the active sketch the view waits for, to keep what it changes in view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SketchFollow {
    sketch: Uuid,
    /// The sketch as shown before the change.
    before: Sketch,
    /// The point that stays on screen, else the changed point that moved least.
    anchor: Option<Point2D>,
    /// When the view first waited for the change, which it gives up on after [`WAIT`].
    since: Option<Instant>,
}

/// How long the view waits for a typed change to show, which a value equal to the old one never does.
const WAIT: std::time::Duration = std::time::Duration::from_secs(1);

/// Movement below this many pixels is solver noise or rounding, not a change the user sees.
const MOVED_PX: f64 = 0.5;

/// Holding the fixed point still may zoom out at most this many times as far as zooming about the free area's center.
const HOLD_COST: f32 = 1.5;

/// Pixels a point may lie outside the free area before the view follows it.
const SLACK_PX: f32 = 0.5;

impl ModelingViewportState {
    /// Follows the next change of the active `sketch`, shown as `before` until then, holding `anchor` still.
    pub fn follow_sketch_change(&mut self, sketch: Uuid, before: Sketch, anchor: Option<Point2D>) {
        self.view.sketch_follow = Some(SketchFollow {
            sketch,
            before,
            anchor,
            since: None,
        });
    }

    /// Follows the shape the active tool just placed on `before` with typed sizes, holding its first point still.
    pub fn follow_typed_placement(&mut self, sketch: Uuid, before: &Sketch) {
        if let Some(first) = self.tools.tool_state.typed_placed.take() {
            self.follow_sketch_change(sketch, before.clone(), Some(first));
        }
    }
}

/// Zooms out once the awaited change shows, so the geometry it changed fits the free area.
///
/// The fixed point holds still unless that zooms out much farther than zooming about the free
/// area's center. A press or wheel scroll drops the wait.
pub fn follow(
    state: &mut ModelingViewportState,
    active: Option<(Uuid, &Sketch)>,
    event: &iced::Event,
    bounds: iced::Rectangle,
    now: Instant,
) {
    use iced::mouse::Event as Mouse;
    if matches!(
        event,
        iced::Event::Mouse(Mouse::ButtonPressed(_) | Mouse::WheelScrolled { .. })
            | iced::Event::Touch(iced::touch::Event::FingerPressed { .. })
    ) {
        state.view.sketch_follow = None;
        return;
    }
    let (view, files) = (&mut *state.view, &state.tools.sketch_files);
    let Some(follow) = &mut view.sketch_follow else {
        return;
    };
    if now.duration_since(*follow.since.get_or_insert(now)) > WAIT {
        view.sketch_follow = None;
        return;
    }
    let follow = &*follow;
    let Some((_, shown)) =
        active.filter(|(id, shown)| *id == follow.sketch && **shown != follow.before)
    else {
        return;
    };
    let Some(frame) = view.last_sketch_frame.clone() else {
        return;
    };
    if let Some(kept) = &mut view.before_keyboard {
        kept.follow.get_or_insert_with(|| follow.clone());
    }
    let (points, anchor) = changed(
        follow,
        shown,
        view.camera.world_per_pixel(bounds.height),
        files,
    );
    state.view.sketch_follow = None;
    let screen = |p: Point2D| {
        let world = frame.lift(p);
        state
            .view
            .camera
            .world_to_screen([world.x(), world.y(), world.z()], bounds)
    };
    let Some(anchor) = anchor.and_then(screen) else {
        return;
    };
    let Some(points) = points.into_iter().map(screen).collect::<Option<Vec<_>>>() else {
        return;
    };
    let free = state.free_rect(bounds);
    let outside = |p: &iced::Point| {
        p.x < free.x - SLACK_PX
            || p.y < free.y - SLACK_PX
            || p.x > free.x + free.width + SLACK_PX
            || p.y > free.y + free.height + SLACK_PX
    };
    if !points.iter().any(outside) {
        return;
    }
    let fill = state.free_screen_rect(bounds);
    let scale_about = |center: iced::Point| {
        points
            .iter()
            .chain([&anchor])
            .map(|p| {
                limit(p.x, center.x, fill.x, fill.x + fill.width).min(limit(
                    p.y,
                    center.y,
                    fill.y,
                    fill.y + fill.height,
                ))
            })
            .fold(1.0f32, f32::min)
    };
    let (mut center, mut scale) = (fill.center(), scale_about(fill.center()));
    if fill.contains(anchor) {
        let held = scale_about(anchor);
        if held * HOLD_COST >= scale {
            (center, scale) = (anchor, held);
        }
    }
    if scale >= 1.0 || scale <= 0.0 {
        return;
    }
    let Some(at) = cursor_on_plane(&screen_ray(&state.view.camera, center, bounds), &frame) else {
        return;
    };
    let at = frame.lift(at);
    #[allow(clippy::cast_possible_truncation)]
    let at = glam::Vec3::new(at.x() as f32, at.y() as f32, at.z() as f32);
    let framed = state.zoom_is_framed();
    let view = &mut *state.view;
    let from = view.camera.clone();
    view.camera.zoom_at(1.0 / scale, at);
    view.camera.clip_to(view.scene_bounds);
    if framed {
        state.note_framed();
    }
    state.animate_to(from);
}

/// How far zooming out about `c` brings `p` between `lo` and `hi`, 1 while it lies there.
fn limit(p: f32, c: f32, lo: f32, hi: f32) -> f32 {
    if p > hi {
        (hi - c) / (p - c)
    } else if p < lo {
        (c - lo) / (c - p)
    } else {
        1.0
    }
}

/// The points spanning the curves of `after` that moved from the sketch `follow` saw before by
/// more than [`MOVED_PX`] at `world_per_px`, or are new, and the point that stays on screen:
/// the anchor of `follow`, else the changed point that moved least.
fn changed(
    follow: &SketchFollow,
    after: &Sketch,
    world_per_px: f32,
    inputs: &dyn ProjectInputs,
) -> (Vec<Point2D>, Option<Point2D>) {
    let (before, anchor) = (&follow.before, follow.anchor);
    let moved = MOVED_PX * f64::from(world_per_px);
    let was: HashMap<Uuid, Point2D> = before.points.iter().map(|(id, p)| (*id, p.pos)).collect();
    let radius: HashMap<Uuid, f64> = before
        .entities
        .iter()
        .filter_map(|(id, e)| Some((*id, e.saved_radius()?)))
        .collect();
    let travel = |id: Uuid| {
        let now = after.point_position(id)?;
        Some(was.get(&id).map_or(f64::INFINITY, |p| p.distance(now)))
    };
    let mut points = vec![];
    let mut still: Option<(f64, Point2D)> = None;
    for (id, entity) in &after.entities {
        let ends: Vec<Uuid> = match entity {
            SketchEntity::Text(text) => after.entity(text.on).map_or_default(|line| line.points()),
            SketchEntity::Projected { .. } => continue,
            _ => entity.points(),
        };
        let travels: Vec<(Point2D, f64)> = ends
            .iter()
            .filter_map(|p| Some((after.point_position(*p)?, travel(*p)?)))
            .collect();
        let resized = entity
            .saved_radius()
            .is_some_and(|r| radius.get(id).is_none_or(|old| (old - r).abs() > moved));
        if !resized && travels.iter().all(|(_, d)| *d <= moved) {
            continue;
        }
        for &(at, d) in &travels {
            if still.is_none_or(|(least, _)| d < least) {
                still = Some((d, at));
            }
        }
        points.extend(extent(after, *id, entity, inputs));
    }
    let anchor = anchor.or_else(|| still.map(|(_, at)| at));
    (points, anchor)
}

/// Points spanning `entity`: a line's ends, the box around a circle or points along other curves.
fn extent(
    sketch: &Sketch,
    id: Uuid,
    entity: &SketchEntity,
    inputs: &dyn ProjectInputs,
) -> Vec<Point2D> {
    let at = |id: Uuid| sketch.point_position(id);
    match *entity {
        SketchEntity::Line { start, end } => [at(start), at(end)].into_iter().flatten().collect(),
        SketchEntity::Circle { center, radius } => at(center).map_or_else(Vec::new, |c| {
            vec![
                Point2D::new(c.x - radius, c.y - radius),
                Point2D::new(c.x + radius, c.y + radius),
            ]
        }),
        SketchEntity::Arc { center, start, end } => {
            let (Some(center), Some(start), Some(end)) = (at(center), at(start), at(end)) else {
                return vec![];
            };
            let angle = |p: Point2D| (p.y - center.y).atan2(p.x - center.x);
            let from = angle(start);
            let sweep = (angle(end) - from).rem_euclid(std::f64::consts::TAU);
            let radius = center.distance(start);
            (0..=16)
                .map(|i| {
                    let turn = (f64::from(i) / 16.0).mul_add(sweep, from);
                    Point2D::new(
                        radius.mul_add(turn.cos(), center.x),
                        radius.mul_add(turn.sin(), center.y),
                    )
                })
                .collect()
        }
        SketchEntity::Ellipse { .. } | SketchEntity::EllipticalArc { .. } => {
            OvalPart::of(sketch, entity).map_or_default(|part| part.points(16))
        }
        SketchEntity::Spline { .. } | SketchEntity::Curve(_) => Chain::of(sketch, entity)
            .map_or_default(|chain| modeling_module::free_curve::sampled(chain.pieces(), 16)),
        SketchEntity::Text(_) => sketch
            .placed_text(id, inputs)
            .map_or_default(|text| text.corners),
        SketchEntity::Projected { .. } => vec![],
    }
}
