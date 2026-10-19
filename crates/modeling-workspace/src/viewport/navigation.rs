use super::{
    camera::{Camera, Projection},
    picking::{pick, screen_ray},
    rich_mesh::RichMesh,
    state::ModelingViewportState,
};
use uuid::Uuid;
use view_cube::{cube_rect, region_at};

pub mod view_cube;

/// How long the camera takes to turn to a clicked view.
const VIEW_ANIMATION: iced::time::Duration = iced::time::Duration::from_millis(350);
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
    if acting || state.l_button_pressed || state.r_button_pressed {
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

/// Zooms toward the model point under the cursor, or toward the focal
/// plane where the cursor misses the model.
pub(super) fn wheel_zoom(
    state: &mut ModelingViewportState,
    delta: iced::mouse::ScrollDelta,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    let clip = state.clip(mesh);
    let cursor = state.cursor_position;
    let camera = &mut state.camera;
    let (y, per_step) = match delta {
        iced::mouse::ScrollDelta::Lines { x: _, y } => (y, 0.15),
        iced::mouse::ScrollDelta::Pixels { x: _, y } => (y, 0.005),
    };
    let ray = screen_ray(camera, cursor, bounds);
    let point = pick(mesh, camera, cursor, bounds, clip).map_or_else(
        || camera.focal_point(ray.origin, ray.dir),
        |hit| ray.origin + ray.dir * hit.t,
    );
    camera.zoom_at((-y * per_step).exp(), point);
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

/// Camera navigation that is not about the model: view turns, the fit key
/// and the view cube. Returns whether the event needs no further handling.
pub(super) fn navigate(
    state: &mut ModelingViewportState,
    event: &iced::Event,
    bounds: iced::Rectangle,
) -> bool {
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
    view_cube_input(state, event, bounds)
}

/// Cursor moves and left clicks over the view cube: hovering highlights a
/// region, clicking turns the camera to it and dragging orbits. Returns
/// whether the cube took the event.
fn view_cube_input(
    state: &mut ModelingViewportState,
    event: &iced::Event,
    bounds: iced::Rectangle,
) -> bool {
    use iced::mouse::{Button, Event as Mouse};
    let rect = cube_rect(bounds, state.top_inset);
    let iced::Event::Mouse(event) = event else {
        return false;
    };
    match event {
        Mouse::CursorMoved { position } => {
            if let Some(press) = state.view_cube_press {
                if state.dragging || press.distance(*position) >= 4.0 {
                    let c = *position - state.cursor_position;
                    state.orbit(-c.x * CUBE_ORBIT_RATE, -c.y * CUBE_ORBIT_RATE);
                    state.dragging = true;
                }
            } else if state.l_button_pressed || state.r_button_pressed || !rect.contains(*position)
            {
                state.view_cube_hover = None;
                return false;
            }
            state.view_cube_hover = (!state.dragging)
                .then(|| region_at(&state.camera, rect, *position))
                .flatten();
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
            state.cursor_position = *position;
            true
        }
        Mouse::ButtonPressed(Button::Left)
            if rect.contains(state.cursor_position) && !state.r_button_pressed =>
        {
            state.view_cube_press = Some(state.cursor_position);
            state.dragging = false;
            true
        }
        Mouse::ButtonReleased(Button::Left) if state.view_cube_press.is_some() => {
            state.view_cube_press = None;
            if !state.dragging {
                if let Some(region) = region_at(&state.camera, rect, state.cursor_position) {
                    state.orient(region.yaw_pitch(), region.is_face());
                }
            }
            state.dragging = false;
            true
        }
        _ => false,
    }
}
