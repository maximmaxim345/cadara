//! Model-mode picks on the sketches shown in the 3D view: regions, curves,
//! and points.

use super::camera::Camera;
use super::path_line::path_line;
use super::picking::{screen_ray, Ray};
use super::shared::Shared;
use super::sketch_mode::{cursor_on_plane, tessellate_entity};
use super::sketch_overlay::resolved_sketch;
use modeling_module::operation::sketch::{Plane, ResolvedFrame, Sketch, SketchEntity};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::profile::{shown_profile, Profile, RegionRef};
use uuid::Uuid;

/// Cursor-to-curve pick radius in logical pixels, while a field picks curves.
pub(super) const CURVE_PICK_PX: f32 = 12.0;
/// Cursor-to-curve pick radius in plain selection, small so faces right behind a curve stay clickable.
pub(super) const PLAIN_CURVE_PICK_PX: f32 = 5.0;
/// Cursor-to-point pick radius in logical pixels.
pub(super) const POINT_PICK_PX: f32 = 10.0;

/// A sketch step drawn in the 3D view, with its resolved frame, or a 3D path step.
#[derive(Debug, Clone)]
pub struct VisibleSketch {
    pub step_id: Uuid,
    pub sketch: Sketch,
    pub frame: ResolvedFrame,
    pub profile: Profile,
    /// The line of a 3D path step, whose sketch is empty. It picks as the curve with the step's id.
    pub path: Vec<glam::Vec3>,
}

/// Sketches and 3D paths drawn in the 3D view, pickable while modeling, profiles reused from `profiles`.
pub(super) fn visible_sketches(
    session: &modeling_module::session_data::SessionData,
    steps: &[modeling_module::persistent_data::Step],
    model: &BuiltModel,
    profiles: &mut Shared<Vec<(Uuid, Sketch, Profile)>>,
) -> Vec<VisibleSketch> {
    if session.active_sketch.is_some() {
        return Vec::new();
    }
    let hidden = session.hidden_steps(steps);
    let mut sketches: Vec<VisibleSketch> = steps
        .iter()
        .filter(|s| !hidden.contains(&s.id))
        .filter_map(|s| match &s.operation {
            modeling_module::operation::ModelingOperation::Sketch(sk) => {
                let frame = model
                    .sketch_frames
                    .iter()
                    .find(|(id, _)| *id == s.id)
                    .map(|(_, f)| f.clone())?;
                let sketch = resolved_sketch(model, s, sk);
                let profile = profiles
                    .iter()
                    .find(|(id, cached, _)| *id == s.id && *cached == sketch)
                    .map_or_else(
                        || shown_profile(s.id, &sketch).unwrap_or_default(),
                        |(_, _, p)| p.clone(),
                    );
                Some(VisibleSketch {
                    step_id: s.id,
                    sketch,
                    frame,
                    profile,
                    path: Vec::new(),
                })
            }
            _ => None,
        })
        .collect();
    let cached = sketches
        .iter()
        .map(|v| (&v.step_id, &v.sketch, &v.profile))
        .eq(profiles
            .iter()
            .map(|(id, sketch, profile)| (id, sketch, profile)));
    if !cached {
        *profiles = sketches
            .iter()
            .map(|v| (v.step_id, v.sketch.clone(), v.profile.clone()))
            .collect();
    }
    let paths = model.paths.iter().filter(|(id, _)| !hidden.contains(id));
    sketches.extend(paths.map(|(id, path)| VisibleSketch {
        step_id: *id,
        sketch: Sketch::default(),
        frame: ResolvedFrame::world(Plane::XY),
        profile: Profile::default(),
        path: path_line(path),
    }));
    sketches
}

/// Distance along the ray to the sketch plane, `None` when parallel or behind.
#[allow(clippy::cast_possible_truncation)]
fn plane_distance(ray: &Ray, frame: &ResolvedFrame) -> Option<f32> {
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
    (t > 0.0).then_some(t)
}

/// The nearest sketch region under the cursor, with its distance along the ray.
#[must_use]
pub fn region_hit<'a>(
    sketches: impl IntoIterator<Item = &'a VisibleSketch>,
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
) -> Option<(f32, Uuid, RegionRef)> {
    regions_under(sketches, camera, cursor, bounds)
        .into_iter()
        .next()
}

/// The region under the cursor of each sketch, with its distance along the ray, nearest first.
#[must_use]
pub fn regions_under<'a>(
    sketches: impl IntoIterator<Item = &'a VisibleSketch>,
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
) -> Vec<(f32, Uuid, RegionRef)> {
    let ray = screen_ray(camera, cursor, bounds);
    let mut regions: Vec<(f32, Uuid, RegionRef)> = sketches
        .into_iter()
        .filter_map(|visible| {
            let t = plane_distance(&ray, &visible.frame)?;
            let point = cursor_on_plane(&ray, &visible.frame)?;
            let region = visible.profile.region_containing(point)?;
            Some((
                t,
                visible.step_id,
                RegionRef {
                    key: region.key.clone(),
                    probe: point,
                    boundary: region.key.boundary.clone(),
                    pattern: None,
                    accepted: Vec::new(),
                },
            ))
        })
        .collect();
    regions.sort_by(|a, b| a.0.total_cmp(&b.0));
    regions
}

/// Screen position of a world point, `None` outside the depth range.
pub(super) fn to_screen(
    camera: &Camera,
    bounds: iced::Rectangle,
    p: glam::Vec3,
) -> Option<glam::Vec2> {
    let ndc = camera.view_projection_matrix().project_point3(p);
    if !(0.0..=1.0).contains(&ndc.z) {
        return None;
    }
    Some(glam::Vec2::new(
        f32::midpoint(ndc.x, 1.0).mul_add(bounds.width, bounds.x),
        ((1.0 - ndc.y) / 2.0).mul_add(bounds.height, bounds.y),
    ))
}

#[allow(clippy::cast_possible_truncation)]
fn world(frame: &ResolvedFrame, p: modeling_module::operation::sketch::Point2D) -> glam::Vec3 {
    let lifted = frame.lift(p);
    glam::Vec3::new(lifted.x() as f32, lifted.y() as f32, lifted.z() as f32)
}

/// The sketch curve or 3D path nearest to the cursor within `radius` logical pixels, with its distance along the cursor ray.
#[must_use]
pub fn curve_hit<'a>(
    sketches: impl IntoIterator<Item = &'a VisibleSketch>,
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
    radius: f32,
) -> Option<(f32, Uuid, Uuid)> {
    nearest_curve(sketches, camera, cursor, bounds, radius, |_| true)
}

/// The sketch line nearest to the cursor within `radius` logical pixels, construction lines included, like [`curve_hit`].
#[must_use]
pub fn line_hit<'a>(
    sketches: impl IntoIterator<Item = &'a VisibleSketch>,
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
    radius: f32,
) -> Option<(f32, Uuid, Uuid)> {
    let sketches = sketches.into_iter().filter(|shown| shown.path.is_empty());
    nearest_curve(sketches, camera, cursor, bounds, radius, |entity| {
        matches!(entity, SketchEntity::Line { .. })
    })
}

fn nearest_curve<'a>(
    sketches: impl IntoIterator<Item = &'a VisibleSketch>,
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
    radius: f32,
    keep: impl Fn(&SketchEntity) -> bool,
) -> Option<(f32, Uuid, Uuid)> {
    curves_near(sketches, camera, cursor, bounds, radius, keep)
        .into_iter()
        .next()
}

/// Every sketch curve `keep` takes and every 3D path within `radius` logical pixels of the
/// cursor, with its distance along the cursor ray, nearest to the cursor first.
pub fn curves_near<'a>(
    sketches: impl IntoIterator<Item = &'a VisibleSketch>,
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
    radius: f32,
    keep: impl Fn(&SketchEntity) -> bool,
) -> Vec<(f32, Uuid, Uuid)> {
    let ray = screen_ray(camera, cursor, bounds);
    let cursor = glam::Vec2::new(cursor.x, cursor.y);
    let mut near: Vec<(f32, f32, (Uuid, Uuid))> = Vec::new();
    for visible in sketches {
        let entities = visible.sketch.entities.iter().filter(|(_, e)| keep(e));
        let curves = entities.filter_map(|(entity, _)| {
            let polyline = tessellate_entity(&visible.sketch, *entity, &[], &[])?;
            let points = polyline.iter().map(|p| world(&visible.frame, *p));
            Some((*entity, points.collect::<Vec<glam::Vec3>>()))
        });
        let path = (!visible.path.is_empty()).then(|| (visible.step_id, visible.path.clone()));
        for (entity, points) in curves.chain(path) {
            let screen: Vec<Option<glam::Vec2>> = points
                .iter()
                .map(|p| to_screen(camera, bounds, *p))
                .collect();
            let mut best: Option<(f32, f32, (Uuid, Uuid))> = None;
            for (pair, ends) in screen.windows(2).zip(points.windows(2)) {
                let (Some(a), Some(b)) = (pair[0], pair[1]) else {
                    continue;
                };
                let ab = b - a;
                let along = if ab.length_squared() < 1e-12 {
                    0.0
                } else {
                    ((cursor - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
                };
                let distance = (cursor - (a + ab * along)).length();
                if distance <= radius && best.is_none_or(|(d, _, _)| distance < d) {
                    let t = (ends[0].lerp(ends[1], along) - ray.origin).dot(ray.dir);
                    best = Some((distance, t, (visible.step_id, entity)));
                }
            }
            near.extend(best);
        }
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.into_iter()
        .map(|(_, t, (sketch, entity))| (t, sketch, entity))
        .collect()
}

/// Whether a world point shows within the point pick radius of the cursor.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn near_cursor(
    camera: &Camera,
    bounds: iced::Rectangle,
    cursor: iced::Point,
    at: [f64; 3],
) -> bool {
    to_screen(
        camera,
        bounds,
        glam::Vec3::new(at[0] as f32, at[1] as f32, at[2] as f32),
    )
    .is_some_and(|p| p.distance(glam::Vec2::new(cursor.x, cursor.y)) <= POINT_PICK_PX)
}

/// The sketch point nearest to the cursor within the pick radius.
#[must_use]
pub fn point_hit(
    sketches: &[VisibleSketch],
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
) -> Option<(Uuid, Uuid)> {
    point_hit_within(sketches, camera, cursor, bounds, POINT_PICK_PX)
        .map(|(_, sketch, point, _)| (sketch, point))
}

/// The sketch point nearest to the cursor within `radius` logical pixels, with its distance on screen and where it lies.
pub(super) fn point_hit_within(
    sketches: &[VisibleSketch],
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
    radius: f32,
) -> Option<(f32, Uuid, Uuid, glam::Vec3)> {
    let cursor = glam::Vec2::new(cursor.x, cursor.y);
    let mut best: Option<(f32, Uuid, Uuid, glam::Vec3)> = None;
    for visible in sketches {
        for (id, point) in &visible.sketch.points {
            let at = world(&visible.frame, point.pos);
            let Some(screen) = to_screen(camera, bounds, at) else {
                continue;
            };
            let distance = (screen - cursor).length();
            if distance <= radius && best.is_none_or(|(d, ..)| distance < d) {
                best = Some((distance, visible.step_id, *id, at));
            }
        }
    }
    best
}
