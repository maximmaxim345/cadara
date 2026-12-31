//! The placement manipulator: arrows, quarter rings and a center square on
//! a placement origin, aligned to the world axes or kept within a
//! plane, and how dragging them changes the placement.

use super::camera::Camera;
use super::outbox::ViewRequest;
use super::picking::{screen_ray, Ray};
use super::sketch_picks::to_screen;
use super::state::ModelingViewportState;
use super::turn_start::finger_on_axis;
use glam::Vec3;
use modeling_module::placement::Placement;
use modeling_module::tool::sizes::Rounding;
use nalgebra::{UnitQuaternion, Vector3};
use uuid::Uuid;

/// Arrow length on screen, in logical pixels.
pub const ARROW_PX: f32 = 60.0;
/// Length of the arrowhead beyond the shaft.
pub const ARROW_HEAD_PX: f32 = 12.0;
const RING_PX: f32 = 40.0;
/// Half the side of the center square.
pub const CENTER_PX: f32 = 6.0;
pub(super) const GRAB_PX: f32 = 8.0;
/// [`GRAB_PX`] for a finger.
pub(super) const TOUCH_GRAB_PX: f32 = 22.0;
const RING_START: f32 = std::f32::consts::PI / 12.0;
const RING_SPAN: f32 = std::f32::consts::PI / 3.0;
const ROTATION_STEP_DEG: f64 = 15.0;

/// The instance, moved body or reference image the manipulator sits on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Manipulator {
    pub step: Uuid,
    pub placement: Placement,
    /// Where the handles sit before the placement's shift.
    pub pivot: [f64; 3],
    /// The plane it moves and turns within, `None` for all three world axes.
    pub plane: Option<PlaneAxes>,
    /// Whether it draws as large as an assembly part's handles under touch density.
    pub touch_sized: bool,
}

/// The axes a manipulator kept within a plane shifts along, it turns about their cross product.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaneAxes {
    pub x: Vec3,
    pub y: Vec3,
}

impl Manipulator {
    /// The directions its placement shifts along and turns about.
    #[must_use]
    pub fn axes(&self) -> [Vec3; 3] {
        self.plane.map_or(AXES, |p| [p.x, p.y, p.x.cross(p.y)])
    }

    /// Where its handles sit.
    #[must_use]
    pub fn origin(&self) -> Vec3 {
        origin(self.pivot, &self.placement, self.axes())
    }

    const fn offers(&self, handle: Handle) -> bool {
        self.plane.is_none()
            || matches!(
                handle,
                Handle::Arrow(0 | 1) | Handle::Ring(2) | Handle::Center
            )
    }
}

/// A grabbable part of the manipulator, with the world axis index it acts along.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    Arrow(usize),
    Ring(usize),
    Center,
}

/// A drag in progress.
#[derive(Debug, Clone, PartialEq)]
pub struct Drag {
    pub handle: Handle,
    pub start: Placement,
    pivot: [f64; 3],
    axes: [Vec3; 3],
    /// The square drags within the manipulator's plane rather than the view plane.
    planar: bool,
    press: Ray,
    /// Millimeters for arrows and the square, degrees for rings.
    pub value: f64,
    moved: bool,
    /// Ring angle of the previous update, unsnapped and without wrapping.
    turned: f64,
    /// A finger that pressed near the axis of a ring has not left it yet.
    on_axis: bool,
    /// Rotation of the previous update.
    rotation: [f64; 3],
    /// The unit whose round numbers the shift snaps to.
    pub rounding: Rounding,
}

/// A placement produced by a drag, drained by the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moved {
    pub step: Uuid,
    pub placement: Placement,
    /// The placement its drag started from.
    pub start: Placement,
    /// The first placement of its drag.
    pub first: bool,
}

const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];

/// Where the handles of a placement shifted from `pivot` along `axes` sit.
#[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
fn origin(pivot: [f64; 3], placement: &Placement, axes: [Vec3; 3]) -> Vec3 {
    let [x, y, z] = [0, 1, 2].map(|i| {
        (0..3).fold(pivot[i], |at, j| {
            f64::from(axes[j][i]).mul_add(placement.translation[j], at)
        })
    });
    Vec3::new(x as f32, y as f32, z as f32)
}

/// Direction from the camera toward `at`.
pub(super) fn view_direction(camera: &Camera, bounds: iced::Rectangle, at: Vec3) -> Vec3 {
    to_screen(camera, bounds, at).map_or_else(
        || camera.front(),
        |p| screen_ray(camera, iced::Point::new(p.x, p.y), bounds).dir,
    )
}

/// World polylines of the handles the view can use, drawn `scale` times as large. An arrow ends in its head's base and tip.
#[must_use]
pub fn handles(
    camera: &Camera,
    bounds: iced::Rectangle,
    manipulator: &Manipulator,
    scale: f32,
) -> Vec<(Handle, Vec<Vec3>)> {
    let at = manipulator.origin();
    let unit = scale * camera.world_per_pixel_at(at, bounds.height);
    let view = view_direction(camera, bounds, at);
    let axes = manipulator.axes();
    let mut out = Vec::new();
    for (i, axis) in axes.iter().enumerate() {
        // An arrow pointing at the viewer has no length to drag along.
        if manipulator.offers(Handle::Arrow(i)) && axis.dot(view).abs() < 0.97 {
            out.push((
                Handle::Arrow(i),
                vec![
                    at + *axis * CENTER_PX * 1.5 * unit,
                    at + *axis * ARROW_PX * unit,
                    at + *axis * (ARROW_PX + ARROW_HEAD_PX) * unit,
                ],
            ));
        }
        // A ring seen edge-on has no angle to drag through.
        if manipulator.offers(Handle::Ring(i)) && axis.dot(view).abs() > 0.15 {
            let (u, v) = (axes[(i + 1) % 3], axes[(i + 2) % 3]);
            let arc = (0..=12)
                .map(|k| {
                    // The arc stops short of both arrows so their handles stay apart.
                    #[allow(clippy::cast_precision_loss, reason = "a dozen steps")]
                    let angle = (k as f32 / 12.0).mul_add(RING_SPAN, RING_START);
                    let (sin, cos) = angle.sin_cos();
                    at + (u * cos + v * sin) * RING_PX * unit
                })
                .collect();
            out.push((Handle::Ring(i), arc));
        }
    }
    out
}

pub(super) fn segment_distance(p: glam::Vec2, a: glam::Vec2, b: glam::Vec2) -> f32 {
    let ab = b - a;
    let along = if ab.length_squared() < 1e-9 {
        0.0
    } else {
        ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
    };
    p.distance(a + ab * along)
}

/// The handle under `cursor` of a manipulator drawn `scale` times as large: the square first, then the nearest arrow or ring within `grab_px`.
#[must_use]
pub fn handle_at(
    camera: &Camera,
    bounds: iced::Rectangle,
    manipulator: &Manipulator,
    cursor: iced::Point,
    grab_px: f32,
    scale: f32,
) -> Option<Handle> {
    let cursor = glam::Vec2::new(cursor.x, cursor.y);
    let center = to_screen(camera, bounds, manipulator.origin())?;
    let offset = (cursor - center).abs();
    let reach = CENTER_PX.mul_add(scale, 2.0);
    if offset.x <= reach && offset.y <= reach {
        return Some(Handle::Center);
    }
    handles(camera, bounds, manipulator, scale)
        .into_iter()
        .filter_map(|(handle, line)| {
            let points: Vec<glam::Vec2> = line
                .iter()
                .map(|p| to_screen(camera, bounds, *p))
                .collect::<Option<_>>()?;
            let distance = points
                .windows(2)
                .map(|pair| segment_distance(cursor, pair[0], pair[1]))
                .fold(f32::INFINITY, f32::min);
            (distance <= grab_px).then_some((handle, distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(handle, _)| handle)
}

impl Drag {
    #[must_use]
    pub fn new(
        handle: Handle,
        manipulator: &Manipulator,
        camera: &Camera,
        bounds: iced::Rectangle,
        cursor: iced::Point,
    ) -> Self {
        Self {
            handle,
            start: manipulator.placement,
            pivot: manipulator.pivot,
            axes: manipulator.axes(),
            planar: manipulator.plane.is_some(),
            press: screen_ray(camera, cursor, bounds),
            value: 0.0,
            moved: false,
            turned: 0.0,
            on_axis: false,
            rotation: manipulator.placement.rotation_deg,
            rounding: Rounding::default(),
        }
    }

    /// The drag of a finger that pressed at `cursor`, which turns a ring only once clear of its axis.
    #[must_use]
    pub fn by_finger(self, camera: &Camera, bounds: iced::Rectangle, cursor: iced::Point) -> Self {
        let center = origin(self.pivot, &self.start, self.axes);
        Self {
            on_axis: matches!(self.handle, Handle::Ring(_))
                && finger_on_axis(camera, bounds, center, cursor),
            ..self
        }
    }

    /// Withdraws the pending move without ending the pinch that took over the drag.
    pub(super) fn drop_instance_move(&self, state: &mut ModelingViewportState) {
        let pending = state.outbox.take(|request| match request {
            ViewRequest::ManipulatorMoved(moved) => Some(moved.first),
            _ => None,
        });
        // Until the workspace has read a move, there is no draft edit to undo.
        if !self.moved || pending.contains(&true) {
            return;
        }
        if let Some(handle) = state.inbox.manipulator {
            state
                .outbox
                .replace(ViewRequest::ManipulatorDropped(handle.step, self.start));
        }
    }

    /// The placement for `cursor`, snapped unless `fine`, `None` where the view gives no answer.
    pub fn update(
        &mut self,
        camera: &Camera,
        bounds: iced::Rectangle,
        cursor: iced::Point,
        fine: bool,
        step: Uuid,
        previous: Option<Moved>,
    ) -> Option<Moved> {
        let ray = screen_ray(camera, cursor, bounds);
        let at = origin(self.pivot, &self.start, self.axes);
        if self.on_axis {
            if finger_on_axis(camera, bounds, at, cursor) {
                return None;
            }
            // The turn counts from where the finger leaves the axis.
            (self.on_axis, self.press) = (false, ray);
        }
        let mut placement = self.start;
        match self.handle {
            Handle::Arrow(i) => {
                let axis = self.axes[i];
                let delta =
                    f64::from(along_axis(&ray, at, axis)? - along_axis(&self.press, at, axis)?);
                placement.translation[i] =
                    self.start.translation[i] + snapped(delta, fine, self.rounding);
                self.value = placement.translation[i] - self.start.translation[i];
            }
            Handle::Center => {
                let normal = if self.planar {
                    self.axes[2]
                } else {
                    camera.front()
                };
                let delta = on_plane(&ray, at, normal)? - on_plane(&self.press, at, normal)?;
                for (i, axis) in self.axes.iter().enumerate() {
                    // An axis along the normal stays out of the plane.
                    if axis.cross(normal).length() > 1e-4 {
                        placement.translation[i] = self.start.translation[i]
                            + snapped(f64::from(delta.dot(*axis)), fine, self.rounding);
                    }
                }
                let moved = (0..3).map(|i| placement.translation[i] - self.start.translation[i]);
                self.value = moved.map(|c| c * c).sum::<f64>().sqrt();
            }
            Handle::Ring(i) => {
                let axis = self.axes[i];
                let from = on_plane(&self.press, at, axis)? - at;
                let to = on_plane(&ray, at, axis)? - at;
                let wrapped = f64::from(axis.dot(from.cross(to)).atan2(from.dot(to))).to_degrees();
                self.turned += (wrapped - self.turned + 180.0).rem_euclid(360.0) - 180.0;
                let angle = if fine {
                    self.turned
                } else {
                    (self.turned / ROTATION_STEP_DEG).round() * ROTATION_STEP_DEG
                };
                self.rotation = rotated(&self.start, i, angle, self.rotation);
                placement.rotation_deg = self.rotation;
                self.value = angle;
            }
        }
        let first = !self.moved || previous.is_some_and(|p| p.first);
        self.moved = true;
        Some(Moved {
            step,
            placement,
            start: self.start,
            first,
        })
    }
}

fn snapped(mm: f64, fine: bool, rounding: Rounding) -> f64 {
    let step = rounding.size(1.0, 0.05);
    if fine {
        mm
    } else {
        (mm / step).round() * step
    }
}

/// Where the point on the axis line through `at` nearest `ray` sits along the axis.
pub(super) fn along_axis(ray: &Ray, at: Vec3, axis: Vec3) -> Option<f32> {
    let b = axis.dot(ray.dir);
    let denominator = b.mul_add(-b, 1.0);
    if denominator < 1e-6 {
        return None;
    }
    let w = at - ray.origin;
    Some(b.mul_add(ray.dir.dot(w), -axis.dot(w)) / denominator)
}

pub(super) fn on_plane(ray: &Ray, at: Vec3, normal: Vec3) -> Option<Vec3> {
    let facing = normal.dot(ray.dir);
    if facing.abs() < 1e-6 {
        return None;
    }
    let s = normal.dot(at - ray.origin) / facing;
    (s > 0.0).then(|| ray.origin + ray.dir * s)
}

/// The Euler angles of `start` turned by `angle` degrees about world axis `axis`, nearest `near`.
fn rotated(start: &Placement, axis: usize, angle: f64, near: [f64; 3]) -> [f64; 3] {
    let mut rotation = start.rotation_deg;
    if angle.abs() < 1e-12 {
        return rotation;
    }
    // The outermost Euler rotation is about Z, so a Z turn adds to its angle alone.
    if axis == 2 {
        rotation[2] += angle;
        return rotation;
    }
    let turned = UnitQuaternion::from_axis_angle(&Vector3::ith_axis(axis), angle.to_radians())
        * modeling_module::occurrence::isometry(start).rotation;
    let [x, y, z] = modeling_module::occurrence::rotation_deg(&turned);
    let unwrap = |triple: [f64; 3]| {
        let mut out = triple;
        for (angle, near) in out.iter_mut().zip(near) {
            *angle = ((near - *angle) / 360.0).round().mul_add(360.0, *angle);
        }
        out
    };
    let distance = |t: &[f64; 3]| {
        t.iter()
            .zip(near)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
    };
    // The same rotation also reads as the X and Z angles half turned and Y mirrored.
    [unwrap([x, y, z]), unwrap([x + 180.0, 180.0 - y, z + 180.0])]
        .into_iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .expect("two candidate triples")
}

/// Starts a manipulator drag when the press lands within `grab_px` of one of its handles.
pub(super) fn grab_manipulator(
    state: &mut ModelingViewportState,
    bounds: iced::Rectangle,
    touch: bool,
) -> bool {
    let Some(manipulator) = state.inbox.manipulator else {
        return false;
    };
    let cursor = state.view.cursor_position;
    let scale = state.manipulator_scale(&manipulator);
    let Some(handle) = handle_at(
        &state.view.camera,
        bounds,
        &manipulator,
        cursor,
        state.grab_px(touch),
        scale,
    ) else {
        return false;
    };
    let camera = &state.view.camera;
    let drag = Drag {
        rounding: state.inbox.rounding,
        ..Drag::new(handle, &manipulator, camera, bounds, cursor)
    };
    state.tools.manipulator_drag = Some(if touch {
        drag.by_finger(camera, bounds, cursor)
    } else {
        drag
    });
    // The press belongs to the manipulator, so its release neither picks nor pans.
    state.view.press_position = None;
    state.view.dragging = false;
    true
}

/// Moves the dragged handle to `position`, or updates which handle is hovered.
/// Returns whether the manipulator took the move.
pub(super) fn drag_manipulator(
    state: &mut ModelingViewportState,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> bool {
    let Some(manipulator) = state.inbox.manipulator else {
        state.tools.manipulator_hover = None;
        state.tools.manipulator_drag = None;
        return false;
    };
    if let Some(mut drag) = state.tools.manipulator_drag.take() {
        let fine = state.view.modifiers.shift();
        let previous = state.outbox.iter().find_map(|request| match request {
            ViewRequest::ManipulatorMoved(moved) => Some(*moved),
            _ => None,
        });
        if let Some(moved) = drag.update(
            &state.view.camera,
            bounds,
            position,
            fine,
            manipulator.step,
            previous,
        ) {
            state.outbox.replace(ViewRequest::ManipulatorMoved(moved));
        }
        state.tools.manipulator_hover = Some(drag.handle);
        state.tools.manipulator_drag = Some(drag);
        return true;
    }
    let grab = state.grab_px(false);
    let scale = state.manipulator_scale(&manipulator);
    state.tools.manipulator_hover = handle_at(
        &state.view.camera,
        bounds,
        &manipulator,
        position,
        grab,
        scale,
    );
    false
}
