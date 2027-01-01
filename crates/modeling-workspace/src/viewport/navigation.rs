use super::{
    camera::{Camera, Projection},
    gesture::{Gesture, GestureKind, PointerKind},
    picking::{pick, screen_ray},
    state::{FitIfCovered, ModelingViewportState},
};
use iced::time::{Duration, Instant};
use model_mesh::rich_mesh::RichMesh;
use uuid::Uuid;
use view_cube::{region_at, region_tapped};

pub mod view_cube;

/// How long the camera takes to turn to a clicked view.
const VIEW_ANIMATION: Duration = Duration::from_millis(350);
/// How long the dot of a grabbed pivot stays after its orbit ends.
pub const PIVOT_DOT_AFTER: Duration = Duration::from_millis(300);
/// Orbit radians per pixel of pointer travel.
pub(super) const ORBIT_RATE: f32 = 0.003;
/// Orbit radians per pixel of two fingers' travel, so half the shorter side of `bounds` turns half a turn.
pub(super) fn touch_orbit_rate(bounds: iced::Rectangle) -> f32 {
    std::f32::consts::TAU / bounds.width.min(bounds.height).max(1.0)
}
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

/// Frames the first body to appear in an empty scene, unless an undo or redo
/// brought it back, and a scene of sketches alone or with a step in its dialog
/// when it opens. The first step still being edited in its dialog waits for its
/// final size, and every fit waits until the application reports the free part
/// of the view.
pub(super) fn fit_new_body(state: &mut ModelingViewportState, mesh: &RichMesh, in_sketch: bool) {
    if state.inbox.preview.is_some() {
        state.inbox.body_from_history = false;
        if state.view.opened {
            return;
        }
    }
    if state.inbox.free_frame.is_none() {
        return;
    }
    // A mesh of a model standing in while the shown one builds says nothing about the scene.
    if !mesh.model.as_ref().is_some_and(|model| model.1) {
        return;
    }
    let has_body = !mesh.mesh.indices.is_empty();
    let opens = !std::mem::replace(&mut state.view.opened, true);
    let appears = has_body && !state.inbox.body_from_history;
    // A saved view shown on opening counts as one that had a body.
    if (appears || opens) && !state.view.had_body && !in_sketch {
        state.fit_all();
    }
    state.inbox.body_from_history &= !has_body;
    state.view.had_body = has_body;
}

/// Whether `event` or a gesture in progress moves the view by hand, which framing gives way to.
fn acts(state: &ModelingViewportState, event: &iced::Event) -> bool {
    use iced::mouse::Event as Mouse;
    let acting = matches!(
        event,
        iced::Event::Mouse(Mouse::ButtonPressed(_) | Mouse::WheelScrolled { .. })
            | iced::Event::Touch(iced::touch::Event::FingerPressed { .. })
    );
    acting || state.view.recognizer.holding()
}

/// Frames the scene after a sketch once the model with that sketch has `settled`.
pub(super) fn fit_after_sketch(
    state: &mut ModelingViewportState,
    event: &iced::Event,
    settled: bool,
) {
    if !state.view.sketch_fit_pending {
        return;
    }
    if acts(state, event) {
        state.view.sketch_fit_pending = false;
    } else if settled {
        state.view.sketch_fit_pending = false;
        state.fit_animated();
    }
}

/// Frames the scene beside a newly opened or closed dialog once its draft is `drafted` and the
/// model `settled`, if `points`, or the `changed` ones the draft adds or removes, reach under a panel.
pub fn fit_if_covered(
    state: &mut ModelingViewportState,
    event: &iced::Event,
    settled: bool,
    drafted: impl Fn(Uuid) -> bool,
    points: &[glam::Vec3],
    changed: &[glam::Vec3],
    bounds: iced::Rectangle,
) {
    if acts(state, event) {
        state.inbox.fit_if_covered = None;
        return;
    }
    if state.view.view_animation.is_some() || !settled {
        return;
    }
    let Some(request) = state
        .inbox
        .fit_if_covered
        .take_if(|r| r.draft.is_none_or(&drafted))
    else {
        return;
    };
    if request.resized {
        frame_resized(state, &request, points, bounds);
        return;
    }
    // A restored close-up, a scene larger than the view, stays as it was saved.
    if request.restore
        && state
            .view
            .camera
            .screen_box(points, bounds)
            .is_none_or(|scene| scene.width > bounds.width || scene.height > bounds.height)
    {
        return;
    }
    if request.keep_close_up && shows_close_up(state, points, bounds) {
        return;
    }
    let shown = state.view_of(&state.view.camera);
    if request.closed && state.framed_beside_dialog() {
        state.fit_animated();
    } else {
        frame_if_covered(state, &request, points, changed, bounds);
    }
    if request.arrows {
        bring_arrows_into_view(state, &request, points, bounds);
    }
    let framed = state.view_of(
        state
            .view
            .view_animation
            .as_ref()
            .map_or(&state.view.camera, |a| &a.to),
    );
    if request.restore {
        if let Some((_, restored)) = state.view.restored.as_mut() {
            *restored = framed;
        }
    } else if !framed.same_as(&shown) {
        state.view.restored = None;
    }
}

/// Brings `points` out from under the covers of a resized window, unless the user placed the view.
/// Every size starts from the view before the first one, so a window back at its size shows it again.
/// A sketch in a lower window first keeps its size on screen, which a phone turned on its side halves.
fn frame_resized(
    state: &mut ModelingViewportState,
    request: &FitIfCovered,
    points: &[glam::Vec3],
    bounds: iced::Rectangle,
) {
    if !state.view_is_framed() {
        return;
    }
    let from = state.view.camera.clone();
    let before = state.view.before_resize.take();
    let before = before.unwrap_or_else(|| (from.clone(), state.view.framed_size));
    state.view.camera = before.0.clone();
    let sketching = state.view.last_active_sketch.is_some();
    if let Projection::Orthographic { height } = &mut state.view.camera.projection {
        if sketching && before.1.height > bounds.height {
            *height *= bounds.height / before.1.height;
        }
    }
    state.note_framed();
    if sketching && state.view.scene_bounds.is_none() {
        state.frame_empty_sketch();
    } else {
        frame_if_covered(state, request, points, &[], bounds);
    }
    if let Some(moved) = state.view.view_animation.take() {
        state.view.camera = moved.to;
    }
    state.view.before_resize = Some(before);
    if !state
        .view_of(&state.view.camera)
        .same_as(&state.view_of(&from))
    {
        state.view.restored = None;
        state.animate_to(from);
    }
}

/// Whether the user zoomed to where the scene of `points` is too large for the free area or
/// reaches behind the camera.
fn shows_close_up(
    state: &ModelingViewportState,
    points: &[glam::Vec3],
    bounds: iced::Rectangle,
) -> bool {
    let free = state.free_screen_rect(bounds);
    !state.zoom_is_framed()
        && state
            .view
            .camera
            .screen_box(points, bounds)
            .is_none_or(|scene| scene.width > free.width || scene.height > free.height)
}

pub(super) fn frame_if_covered(
    state: &mut ModelingViewportState,
    request: &FitIfCovered,
    points: &[glam::Vec3],
    changed: &[glam::Vec3],
    bounds: iced::Rectangle,
) {
    if uncover_draft(state, request, points, changed, bounds) {
        return;
    }
    let focused = !request.focus.is_empty();
    let checked = if focused {
        request.focus.as_slice()
    } else if request.changed {
        changed
    } else {
        points
    };
    let Some(screen) = state.view.camera.screen_box(checked, bounds) else {
        // Points past the camera's depth range lie out of the view.
        if !checked.is_empty() && !focused {
            state.fit_animated();
        }
        return;
    };
    let free = state.free_screen_rect(bounds);
    let small = screen.width < free.width / 2.0 && screen.height < free.height / 2.0;
    let chosen = state.view.framed_zoom.is_some() && !state.zoom_is_framed();
    if request.zoom_in && small && !chosen {
        state.fit_animated();
        return;
    }
    let covered = request.covers(screen, bounds);
    let hidden = covered || ((request.zoom_out || focused) && !screen.is_within(&bounds));
    if !hidden {
        return;
    }
    let too_large = screen.width > free.width || screen.height > free.height;
    let scene = state
        .view
        .camera
        .screen_box(points, bounds)
        .filter(|scene| scene.width <= free.width && scene.height <= free.height);
    if let Some(scene) = scene.filter(|_| request.pan_first) {
        state.pan_into_free_frame(scene, bounds);
    } else if state.zoom_is_framed() || (request.zoom_out && too_large) {
        state.fit_animated();
    } else if !(focused && too_large) {
        state.pan_into_free_frame(screen, bounds);
    }
}

/// Moves the view on from where it is or is going when an arrow of the placement manipulator ends
/// under a panel or out of the view there, until the arrows and the scene of `points` lie in the
/// free area.
fn bring_arrows_into_view(
    state: &mut ModelingViewportState,
    request: &FitIfCovered,
    points: &[glam::Vec3],
    bounds: iced::Rectangle,
) {
    let Some(manipulator) = state.inbox.manipulator else {
        return;
    };
    let scale = state.manipulator_scale(&manipulator);
    let arrows = |camera: &Camera| {
        let lines = super::manipulator::handles(camera, bounds, &manipulator, scale);
        let arrows = lines
            .iter()
            .filter(|(handle, _)| matches!(handle, super::manipulator::Handle::Arrow(_)));
        let ends: Vec<_> = arrows.flat_map(|(_, line)| line.iter().copied()).collect();
        camera.screen_box(&ends, bounds)
    };
    let going = state.view.view_animation.as_ref().map(|a| a.to.clone());
    let mut camera = going.unwrap_or_else(|| state.view.camera.clone());
    let seen =
        |arrows: iced::Rectangle| arrows.is_within(&bounds) && !request.covers(arrows, bounds);
    if arrows(&camera).is_none_or(seen) {
        return;
    }
    let framed = state.framed_at(&camera);
    let free = state.free_rect(bounds);
    // The arrows keep their size on screen, so each step leaves a smaller rest to zoom out.
    for _ in 0..12 {
        let (Some(arrows), Some(scene)) = (arrows(&camera), camera.screen_box(points, bounds))
        else {
            return;
        };
        let both = arrows.union(&scene);
        let too_large = (both.width / free.width).max(both.height / free.height);
        if too_large > 1.001 {
            camera.zoom_at(too_large, camera.target);
            continue;
        }
        let shift = shift_into(both, free);
        let scale = camera.world_per_pixel_at(manipulator.origin(), bounds.height);
        camera.pan(-shift.x * scale, shift.y * scale);
        break;
    }
    if framed {
        state.view.framed_zoom = Some(camera.view_height());
    }
    let from = std::mem::replace(&mut state.view.camera, camera);
    state.animate_to(from);
}

/// Half the width of a value handle's arrow on screen.
const HANDLE_HALF_WIDTH_PX: f32 = 8.0;

/// At a zoom the user chose, pans the step of a just opened dialog and its handle into the free
/// area, the whole scene with them when it fits, and nothing while both show. `false` when the
/// scene decides instead: at a zoom framing chose, and for a dialog that draws no step of its own.
fn uncover_draft(
    state: &mut ModelingViewportState,
    request: &FitIfCovered,
    points: &[glam::Vec3],
    changed: &[glam::Vec3],
    bounds: iced::Rectangle,
) -> bool {
    let opened = request.draft.is_some() && !request.changed && request.focus.is_empty();
    if !opened || changed.is_empty() || state.zoom_is_framed() {
        return false;
    }
    let free = state.free_screen_rect(bounds);
    let handle = state.tools.value_handle.as_ref();
    // What is to show of `points`, only the handle along an axis they are too large for and where
    // they reach behind the camera.
    let wanted = |camera: &Camera, points: &[glam::Vec3]| {
        let all = camera.screen_box(points, bounds);
        // A handle seen from its end has no outline before the pan turns it to the side.
        let line = handle.map(|handle| {
            (handle.outline(handle.value, camera, bounds))
                .unwrap_or_else(|| vec![handle.at(handle.value)])
        });
        let handle = line
            .and_then(|line| camera.screen_box(&line, bounds))
            .map(|line| line.expand(HANDLE_HALF_WIDTH_PX))
            .or(all)?;
        let mut wanted = all.map_or(handle, |all| all.union(&handle));
        if wanted.width > free.width {
            (wanted.x, wanted.width) = (handle.x, handle.width);
        }
        if wanted.height > free.height {
            (wanted.y, wanted.height) = (handle.y, handle.height);
        }
        Some(wanted)
    };
    let from = state.view.camera.clone();
    let Some(step) = wanted(&from, changed) else {
        return false;
    };
    if step.is_within(&bounds) && !request.covers(step, bounds) {
        return true;
    }
    let scene = from.screen_box(points, bounds);
    let scene_fits = scene.is_some_and(|s| s.width <= free.width && s.height <= free.height);
    let shown = if scene_fits { points } else { changed };
    let depth = |point: &glam::Vec3| (*point - from.pos).dot(from.front());
    let nearest = if from.screen_box(shown, bounds).is_some() {
        (shown.iter().copied()).min_by(|a, b| depth(a).total_cmp(&depth(b)))
    } else {
        handle.map(|handle| handle.at(handle.value))
    };
    let mut to = from.clone();
    // In perspective points behind the nearest one move less, so repeated pans close in.
    for _ in 0..64 {
        let Some((wanted, nearest)) = wanted(&to, shown).zip(nearest) else {
            break;
        };
        let shift = shift_into(wanted, free);
        if shift.x.abs().max(shift.y.abs()) < 0.25 {
            break;
        }
        let scale = to.world_per_pixel_at(nearest, bounds.height);
        to.pan(-shift.x * scale, shift.y * scale);
    }
    if to != from {
        state.view.view_animation = Some(ViewAnimation::new(from, to));
    }
    true
}

/// How far `screen` moves to lie in `free`, or to cover it where larger.
pub(super) fn shift_into(screen: iced::Rectangle, free: iced::Rectangle) -> iced::Vector {
    let shift = |lo: f32, size: f32, free_lo: f32, free_size: f32| {
        let (hi, free_hi) = (lo + size, free_lo + free_size);
        if size <= free_size {
            (free_lo - lo).max(0.0) + (free_hi - hi).min(0.0)
        } else {
            (free_lo - lo).min(0.0) + (free_hi - hi).max(0.0)
        }
    };
    iced::Vector::new(
        shift(screen.x, screen.width, free.x, free.width),
        shift(screen.y, screen.height, free.y, free.height),
    )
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
    let scene = state.view.scene_bounds;
    let camera = &mut state.view.camera;
    let ray = screen_ray(camera, at, bounds);
    let point = pick(mesh, camera, at, bounds, clip).map_or_else(
        || camera.focal_point(ray.origin, ray.dir),
        |hit| ray.origin + ray.dir * hit.t,
    );
    camera.zoom_at(factor, point);
    camera.clip_to(scene);
}

/// What an orbit turns around.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PivotKind {
    /// The model point under the pointer.
    Grabbed,
    /// The center of the geometry in view.
    Middle,
    /// `camera.target`, with nothing in view.
    Target,
}

/// The point an orbit turns around, kept after it ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitPivot {
    pub point: glam::Vec3,
    pub kind: PivotKind,
    /// A button or finger still holds the orbit.
    pub held: bool,
    last: Instant,
}

/// The center of the bounding box of the model vertices inside the view.
fn middle(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) -> Option<glam::Vec3> {
    let mut camera = state.view.camera.clone();
    camera.set_aspect(bounds.width, bounds.height);
    let to_clip = camera.view_projection_matrix();
    let clip = state.clip(mesh);
    let (min, max) = mesh
        .mesh
        .vertices
        .iter()
        .copied()
        .filter(|p| {
            let ndc = to_clip.project_point3(*p);
            ndc.x.abs() <= 1.0
                && ndc.y.abs() <= 1.0
                && (0.0..=1.0).contains(&ndc.z)
                && clip.keeps(*p)
        })
        .fold(None, |acc: Option<(glam::Vec3, glam::Vec3)>, p| {
            Some(acc.map_or((p, p), |(min, max)| (min.min(p), max.max(p))))
        })?;
    Some((min + max) / 2.0)
}

/// The pivot of an orbit starting at `at`: the model point there unless it lies deeper than the
/// middle of the view, else that middle.
#[must_use]
pub fn pivot_at(
    state: &ModelingViewportState,
    at: iced::Point,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) -> (glam::Vec3, PivotKind) {
    let camera = &state.view.camera;
    let ray = screen_ray(camera, at, bounds);
    let grabbed =
        pick(mesh, camera, at, bounds, state.clip(mesh)).map(|hit| ray.origin + ray.dir * hit.t);
    let depth = |p: glam::Vec3| (p - camera.pos).dot(camera.front());
    match (grabbed, middle(state, mesh, bounds)) {
        (Some(point), Some(middle)) if depth(point) <= depth(middle) => (point, PivotKind::Grabbed),
        (Some(point), None) => (point, PivotKind::Grabbed),
        (_, Some(middle)) => (middle, PivotKind::Middle),
        (None, None) => (camera.target, PivotKind::Target),
    }
}

/// Turns the camera by a pointer travel of `delta` pixels at `rate` radians per pixel around the
/// pivot taken at `start`, or around the pivot of the orbit in progress.
pub(super) fn orbit(
    state: &mut ModelingViewportState,
    delta: iced::Vector,
    rate: f32,
    start: Option<iced::Point>,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
    now: Instant,
) {
    if let Some(at) = start {
        let (point, kind) = pivot_at(state, at, mesh, bounds);
        state.view.pivot = Some(OrbitPivot {
            point,
            kind,
            held: state.view.recognizer.holding(),
            last: now,
        });
    }
    let point = match &mut state.view.pivot {
        Some(pivot) => {
            pivot.last = now;
            pivot.point
        }
        None => state.view.camera.target,
    };
    let delta = unrolled(&state.view.camera, delta);
    state.orbit_around(point, -delta.x * rate, -delta.y * rate);
    let scene = state.view.scene_bounds;
    state.view.camera.clip_to(scene);
}

/// Turns the camera by `angle` about the view axis through the model point under `at`, or
/// through the focal plane where `at` misses the model. The scene turns counterclockwise.
pub(super) fn roll(
    state: &mut ModelingViewportState,
    angle: f32,
    at: iced::Point,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    let clip = state.clip(mesh);
    let scene = state.view.scene_bounds;
    let camera = &mut state.view.camera;
    let ray = screen_ray(camera, at, bounds);
    let point = pick(mesh, camera, at, bounds, clip).map_or_else(
        || camera.focal_point(ray.origin, ray.dir),
        |hit| ray.origin + ray.dir * hit.t,
    );
    camera.roll_around(point, angle);
    camera.clip_to(scene);
}

/// Whether a held orbit is in progress.
pub(super) fn orbiting(state: &ModelingViewportState) -> bool {
    state.view.pivot.is_some_and(|p| p.held)
}

/// Ends the held orbit, its dot fading [`PIVOT_DOT_AFTER`] later.
pub(super) fn end_orbit(state: &mut ModelingViewportState, now: Instant) {
    if let Some(pivot) = state.view.pivot.as_mut().filter(|p| p.held) {
        pivot.held = false;
        pivot.last = now;
    }
}

/// Shows the dot of a grabbed pivot while its orbit runs and [`PIVOT_DOT_AFTER`] after.
pub(super) fn update_pivot_dot(state: &mut ModelingViewportState, now: Instant) {
    state.view.pivot_dot = state
        .view
        .pivot
        .filter(|p| {
            p.kind == PivotKind::Grabbed
                && (p.held || now.saturating_duration_since(p.last) < PIVOT_DOT_AFTER)
        })
        .map(|p| p.point);
}

/// Moves the scene with a pointer travel of `delta` pixels.
pub(super) fn pan(state: &mut ModelingViewportState, delta: iced::Vector, bounds: iced::Rectangle) {
    state.view.camera.drag_pan(delta, bounds.height);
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
        to.roll = from.roll + (to.roll - from.roll + PI).rem_euclid(TAU) - PI;
        Self {
            from,
            to,
            start: None,
        }
    }

    /// The camera the move ends at.
    pub(super) const fn end(&self) -> &Camera {
        &self.to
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
            roll: lerp(from.roll, to.roll),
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
        iced::Event::Mouse(Mouse::WheelScrolled { .. } | Mouse::ButtonPressed(_))
        | iced::Event::Touch(iced::touch::Event::FingerPressed { .. }) => {
            state.view.view_animation = None;
        }
        _ => {}
    }
    if is_fit_key(event) && !state.inbox.fit_key_types {
        state.view.before_keyboard = None;
        state.fit_all();
    }
}

/// Gestures over the view cube: hovering highlights a region, a tap turns
/// the camera to it and a drag from it orbits. A finger's tap beside the cube
/// takes its nearest face, but while `sketching`, where it may draw. Returns
/// whether the cube took the gesture.
pub(super) fn view_cube_gesture(
    state: &mut ModelingViewportState,
    gesture: &Gesture,
    bounds: iced::Rectangle,
    sketching: bool,
) -> bool {
    let rect = state.view_cube_rect(bounds);
    let at = gesture.position;
    let pressed = match gesture.kind {
        GestureKind::DragStart { from } => from,
        _ => at,
    };
    let tap = matches!(
        gesture.kind,
        GestureKind::Tap | GestureKind::DoubleTap { .. }
    );
    let cube = if tap && gesture.pointer == PointerKind::Touch && !sketching {
        region_tapped(&state.view.camera, rect, at)
    } else {
        region_at(&state.view.camera, rect, pressed)
    };
    if !matches!(gesture.kind, GestureKind::Hover) {
        state.view.view_cube_hover = None;
    }
    match gesture.kind {
        GestureKind::Hover if cube.is_some() => {
            state.view.view_cube_hover = cube;
            state.view.hovered = None;
            state.view.hovered_region = None;
            state.view.hovered_curve = None;
            state.view.hovered_snap = None;
            state.view.hovered_snap_pick = None;
            state.view.snap_candidates.clear();
            state.view.point_hover = None;
            state.view.plane_hover = None;
            state.view.axis_hover = None;
            state.tools.sketch_hover = None;
            state.tools.manipulator_hover = None;
            state.view.cursor_position = at;
            true
        }
        GestureKind::Hover => {
            state.view.view_cube_hover = None;
            false
        }
        GestureKind::DragStart { from } if cube.is_some() => {
            state.view.view_cube_press = Some(from);
            state.view.dragging = true;
            state.view.cursor_position = from;
            cube_orbit(state, at);
            true
        }
        GestureKind::Drag if state.view.view_cube_press.is_some() => {
            cube_orbit(state, at);
            true
        }
        GestureKind::DragEnd if state.view.view_cube_press.is_some() => {
            state.view.view_cube_press = None;
            state.view.gesture_start = None;
            state.view.dragging = false;
            true
        }
        GestureKind::LongPress if cube.is_some() => true,
        GestureKind::Tap | GestureKind::DoubleTap { .. } => cube.is_some_and(|region| {
            state.view.cursor_position = at;
            state.orient(region.yaw_pitch(), region.is_face());
            true
        }),
        _ => false,
    }
}

/// A pointer travel on screen as it runs on the view before the camera's roll, which orbits turn
/// by.
#[must_use]
pub fn unrolled(camera: &Camera, delta: iced::Vector) -> iced::Vector {
    let (sin, cos) = camera.roll.sin_cos();
    iced::Vector::new(
        delta.x.mul_add(cos, -delta.y * sin),
        delta.x.mul_add(sin, delta.y * cos),
    )
}

fn cube_orbit(state: &mut ModelingViewportState, to: iced::Point) {
    let c = unrolled(&state.view.camera, to - state.view.cursor_position);
    state.orbit(-c.x * CUBE_ORBIT_RATE, -c.y * CUBE_ORBIT_RATE);
    state.view.cursor_position = to;
}
