use super::{
    camera::{Camera, Projection},
    gesture::{Gesture, GestureKind},
    picking::{pick, screen_ray},
    rich_mesh::RichMesh,
    state::ModelingViewportState,
};
use uuid::Uuid;
use view_cube::{cube_rect, region_at};

pub mod view_cube;

/// How long the camera takes to turn to a clicked view.
const VIEW_ANIMATION: iced::time::Duration = iced::time::Duration::from_millis(350);
/// Orbit radians per pixel of pointer travel.
const ORBIT_RATE: f32 = 0.003;
/// Orbit radians per pixel of a drag on the view cube, faster than a drag
/// in the view since the cube is small.
const CUBE_ORBIT_RATE: f32 = 0.01;

/// A plain `F` press frames the scene. Focused text fields capture it
/// before it reaches the viewport.
fn is_fit_key(event: &iced::Event) -> bool {
    matches!(
        event,
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. })
            if modifiers.is_empty() && *key == iced::keyboard::Key::Character("f".into())
    )
}

/// Frames the first body to appear in an empty scene. A step still being
/// edited in its dialog waits for its final size, and every fit waits
/// until the application reports the free part of the view.
pub(super) fn fit_new_body(state: &mut ModelingViewportState, mesh: &RichMesh, in_sketch: bool) {
    if state.preview.is_some() || state.free_frame.is_none() {
        return;
    }
    let has_body = !mesh.mesh.indices.is_empty();
    if has_body && !state.had_body && !in_sketch {
        state.fit_all();
    }
    state.had_body = has_body;
}

/// Frames the scene beside a newly opened dialog once its draft is `drafted`, if `points` reach under a panel.
pub fn fit_if_covered(
    state: &mut ModelingViewportState,
    event: &iced::Event,
    drafted: impl Fn(Uuid) -> bool,
    points: &[glam::Vec3],
    bounds: iced::Rectangle,
) {
    use iced::mouse::Event as Mouse;
    let acting = matches!(
        event,
        iced::Event::Mouse(Mouse::ButtonPressed(_) | Mouse::WheelScrolled { .. })
    );
    if acting || state.recognizer.holding() {
        state.fit_if_covered = None;
        return;
    }
    if state.view_animation.is_some() {
        return;
    }
    let Some(request) = state
        .fit_if_covered
        .take_if(|r| r.draft.is_none_or(&drafted))
    else {
        return;
    };
    let Some(screen) = state.camera.screen_box(points, bounds) else {
        return;
    };
    let covered = request.covers.iter().any(|cover| {
        screen.intersects(&iced::Rectangle {
            x: cover.x.mul_add(bounds.width, bounds.x),
            y: cover.y.mul_add(bounds.height, bounds.y),
            width: cover.width * bounds.width,
            height: cover.height * bounds.height,
        })
    });
    if !covered {
        return;
    }
    if state.zoom_is_framed() {
        state.fit_animated();
    } else {
        state.pan_into_free_frame(screen, bounds);
    }
}

/// Zooms by `factor` toward the model point under `at`, or toward the
/// focal plane where `at` misses the model.
pub(super) fn zoom(
    state: &mut ModelingViewportState,
    factor: f32,
    at: iced::Point,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    let clip = state.clip(mesh);
    let camera = &mut state.camera;
    let ray = screen_ray(camera, at, bounds);
    let point = pick(mesh, camera, at, bounds, clip).map_or_else(
        || camera.focal_point(ray.origin, ray.dir),
        |hit| ray.origin + ray.dir * hit.t,
    );
    camera.zoom_at(factor, point);
    camera.clip_to(state.scene_bounds);
}

/// Turns the camera by a pointer travel of `delta` pixels.
pub(super) fn orbit(state: &mut ModelingViewportState, delta: iced::Vector) {
    state.orbit(-delta.x * ORBIT_RATE, -delta.y * ORBIT_RATE);
}

/// Moves the scene with a pointer travel of `delta` pixels.
pub(super) fn pan(state: &mut ModelingViewportState, delta: iced::Vector, bounds: iced::Rectangle) {
    state.camera.drag_pan(delta, bounds.height);
}

/// A camera move toward a view, timed from the first frame after it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewAnimation {
    from: Camera,
    to: Camera,
    start: Option<iced::time::Instant>,
}

impl ViewAnimation {
    /// Moves from `from` to `to`, turning the short way around.
    #[must_use]
    pub(super) fn new(from: Camera, mut to: Camera) -> Self {
        use std::f32::consts::{PI, TAU};
        to.yaw = from.yaw + (to.yaw - from.yaw + PI).rem_euclid(TAU) - PI;
        Self {
            from,
            to,
            start: None,
        }
    }

    /// The camera at `now`, and whether the move has ended.
    pub(super) fn camera_at(&mut self, now: iced::time::Instant) -> (Camera, bool) {
        let start = *self.start.get_or_insert(now);
        let t = (now.duration_since(start).as_secs_f32() / VIEW_ANIMATION.as_secs_f32()).min(1.0);
        if t >= 1.0 {
            return (self.to.clone(), true);
        }
        let eased = t * t * 2.0f32.mul_add(-t, 3.0);
        // A move between the projections runs in perspective and ends in the target's projection.
        let (mut from, mut to) = (self.from.clone(), self.to.clone());
        if from.is_orthographic() != to.is_orthographic() {
            from.set_orthographic(false);
            to.set_orthographic(false);
        }
        let lerp = |a: f32, b: f32| (b - a).mul_add(eased, a);
        let mut camera = Camera {
            yaw: lerp(from.yaw, to.yaw),
            pitch: lerp(from.pitch, to.pitch),
            target: from.target.lerp(to.target, eased),
            lens_shift: from.lens_shift.lerp(to.lens_shift, eased),
            ..to.clone()
        };
        if let (Projection::Orthographic { height: a }, Projection::Orthographic { height: b }) =
            (from.projection, to.projection)
        {
            camera.projection = Projection::Orthographic {
                height: a * (b / a).powf(eased),
            };
        }
        camera.set_distance(from.distance() * (to.distance() / from.distance()).powf(eased));
        (camera, false)
    }
}

/// Camera navigation that is not about the model: view turns and the fit key.
pub(super) fn navigate(state: &mut ModelingViewportState, event: &iced::Event) {
    use iced::mouse::Event as Mouse;
    match event {
        iced::Event::Window(iced::window::Event::RedrawRequested(now)) => state.animate_view(*now),
        iced::Event::Mouse(Mouse::WheelScrolled { .. } | Mouse::ButtonPressed(_)) => {
            state.view_animation = None;
        }
        _ => {}
    }
    if is_fit_key(event) {
        state.fit_all();
    }
}

/// Gestures over the view cube: hovering highlights a region, a tap turns
/// the camera to it and a drag from it orbits. Returns whether the cube
/// took the gesture.
pub(super) fn view_cube_gesture(
    state: &mut ModelingViewportState,
    gesture: &Gesture,
    bounds: iced::Rectangle,
) -> bool {
    let rect = cube_rect(bounds, state.top_inset);
    let at = gesture.position;
    if !matches!(gesture.kind, GestureKind::Hover) {
        state.view_cube_hover = None;
    }
    match gesture.kind {
        GestureKind::Hover if rect.contains(at) => {
            state.view_cube_hover = region_at(&state.camera, rect, at);
            state.hovered = None;
            state.hovered_region = None;
            state.hovered_curve = None;
            state.hovered_snap = None;
            state.hovered_snap_pick = None;
            state.snap_candidates.clear();
            state.plane_hover = None;
            state.axis_hover = None;
            state.sketch_hover = None;
            state.manipulator_hover = None;
            state.cursor_position = at;
            true
        }
        GestureKind::Hover => {
            state.view_cube_hover = None;
            false
        }
        GestureKind::DragStart { from } if rect.contains(from) => {
            state.view_cube_press = Some(from);
            state.cursor_position = from;
            cube_drag(state, rect, from, at);
            true
        }
        GestureKind::Drag => state.view_cube_press.is_some_and(|from| {
            cube_drag(state, rect, from, at);
            true
        }),
        GestureKind::DragEnd if state.view_cube_press.is_some() => {
            state.view_cube_press = None;
            if !state.dragging {
                if let Some(region) = region_at(&state.camera, rect, state.cursor_position) {
                    state.orient(region.yaw_pitch(), region.is_face());
                }
            }
            state.dragging = false;
            true
        }
        GestureKind::LongPress if rect.contains(at) => true,
        GestureKind::Tap if rect.contains(at) => {
            state.cursor_position = at;
            if let Some(region) = region_at(&state.camera, rect, at) {
                state.orient(region.yaw_pitch(), region.is_face());
            }
            true
        }
        _ => false,
    }
}

/// A press from the cube at `from` moved to `to`: past the click threshold it orbits, else
/// the region under it stays highlighted.
fn cube_drag(
    state: &mut ModelingViewportState,
    rect: iced::Rectangle,
    from: iced::Point,
    to: iced::Point,
) {
    if state.dragging || from.distance(to) >= 4.0 {
        let c = to - state.cursor_position;
        state.orbit(-c.x * CUBE_ORBIT_RATE, -c.y * CUBE_ORBIT_RATE);
        state.dragging = true;
    }
    state.view_cube_hover = (!state.dragging)
        .then(|| region_at(&state.camera, rect, to))
        .flatten();
    state.cursor_position = to;
}
