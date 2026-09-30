use super::{
    camera::{Camera, Projection},
    picking::{pick, screen_ray},
    rich_mesh::RichMesh,
    state::ModelingViewportState,
};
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

/// Frames the scene once the dialog requesting it shows in `session`, if the scene reaches under the dialog.
pub(super) fn fit_if_covered(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    bounds: iced::Rectangle,
) {
    let Some((step, cover)) = state.fit_if_covered else {
        return;
    };
    if session.draft.as_ref().map(|d| d.step.id) != Some(step) {
        return;
    }
    state.fit_if_covered = None;
    let Some((min, max)) = state.scene_bounds else {
        return;
    };
    let corners = (0..8).filter_map(|i| {
        let corner = glam::Vec3::select(
            glam::BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0),
            max,
            min,
        );
        state
            .camera
            .world_to_screen(corner.to_array().map(f64::from), bounds)
    });
    let Some(screen) = corners
        .map(|p| iced::Rectangle::new(p, iced::Size::ZERO))
        .reduce(|a, b| a.union(&b))
    else {
        return;
    };
    let cover = iced::Rectangle {
        x: cover.x.mul_add(bounds.width, bounds.x),
        y: cover.y.mul_add(bounds.height, bounds.y),
        width: cover.width * bounds.width,
        height: cover.height * bounds.height,
    };
    if screen.intersects(&cover) {
        state.fit_all();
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
    let clip = state.section.as_ref().and_then(|s| s.clip(mesh));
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
        let eased = t * t * 2.0f32.mul_add(-t, 3.0);
        let (from, to) = (&self.from, &self.to);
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
        (camera, t >= 1.0)
    }
}

/// Camera navigation that is not about the model: view turns, the fit key
/// and the view cube. Returns whether the event needs no further handling.
pub(super) fn navigate(
    state: &mut ModelingViewportState,
    event: &iced::Event,
    bounds: iced::Rectangle,
    in_sketch: bool,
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
    view_cube_input(state, event, bounds, in_sketch)
}

/// Cursor moves and left clicks over the view cube: hovering highlights a
/// region, clicking turns the camera to it and dragging orbits. Returns
/// whether the cube took the event. Sketch mode keeps the cube inert.
fn view_cube_input(
    state: &mut ModelingViewportState,
    event: &iced::Event,
    bounds: iced::Rectangle,
    in_sketch: bool,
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
                    state
                        .camera
                        .rotate(-c.x * CUBE_ORBIT_RATE, c.y * CUBE_ORBIT_RATE);
                    state.dragging = true;
                }
            } else if state.l_button_pressed || state.r_button_pressed || !rect.contains(*position)
            {
                state.view_cube_hover = None;
                return false;
            }
            state.view_cube_hover = (!in_sketch && !state.dragging)
                .then(|| region_at(&state.camera, rect, *position))
                .flatten();
            state.hovered = None;
            state.hovered_region = None;
            state.hovered_curve = None;
            state.hovered_snap = None;
            state.snap_candidates.clear();
            state.plane_hover = None;
            state.sketch_hover = None;
            state.manipulator_hover = None;
            state.cursor_position = *position;
            true
        }
        Mouse::ButtonPressed(Button::Left)
            if rect.contains(state.cursor_position) && !state.r_button_pressed =>
        {
            if !in_sketch {
                state.view_cube_press = Some(state.cursor_position);
                state.dragging = false;
            }
            true
        }
        Mouse::ButtonReleased(Button::Left) if state.view_cube_press.is_some() => {
            state.view_cube_press = None;
            if !state.dragging {
                if let Some(region) = region_at(&state.camera, rect, state.cursor_position) {
                    state.orient(region.yaw_pitch());
                }
            }
            state.dragging = false;
            true
        }
        _ => false,
    }
}
