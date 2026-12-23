//! Dragging an assembly part along the motion its joints leave it.

use glam::Vec3;
use nalgebra::Isometry3;
use uuid::Uuid;

use super::camera::Camera;
use super::joint_handle::JointHandle;
use super::manipulator::{along_axis, on_plane};
use super::picking::{face_hit, screen_ray, Ray};
use super::state::{ModelingViewportState, PickMode};
use super::turn_start::finger_on_axis;
use super::value_handle::{angle_step, length_floor, length_step};
use model_mesh::rich_mesh::RichMesh;

/// Below this cosine between the view ray and the joint axis, a turn follows the cylinder
/// the grabbed point turns on instead of the plane it turns in.
const EDGE_ON: f32 = 0.3;
/// How far off the axis on screen the cursor has to be before it sets the turn's start.
const AXIS_PX: f32 = 4.0;
/// The relative difference below which a dragged value counts as the stored one.
const SETTLED: f64 = 1e-9;

/// How a part moves when dragged, set by the application per instance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PartMotion {
    /// The placement of `root` shifts in the view plane and its group follows.
    Free { root: Uuid },
    /// Turns about and slides along Z of `axis`, from the joint's stored angle and offset,
    /// held within the lowest and highest angle and offset, infinite where unlimited.
    Joint {
        joint: Uuid,
        axis: Isometry3<f64>,
        turns: bool,
        slides: bool,
        angle_deg: f64,
        offset: f64,
        angle_range: [f64; 2],
        offset_range: [f64; 2],
    },
    /// Loops hold the part, which `joint` places: the application solves where the joints of the
    /// loops go from [`PartDrag::sight`].
    Linkage {
        joint: Uuid,
        /// The axis along Z it turns about and nothing else, `None` for any other motion.
        turns_about: Option<Isometry3<f64>>,
    },
}

/// A part drag in progress.
#[derive(Debug, Clone, PartialEq)]
pub struct PartDrag {
    /// The instances from the one the model places down to the dragged part.
    pub path: Vec<Uuid>,
    pub motion: PartMotion,
    grab: Vec3,
    press: Ray,
    /// The line of sight through the cursor once it moved.
    ray: Option<Ray>,
    /// World millimeters per pixel at the grabbed point.
    per_px: f32,
    /// Whether the drag sets values without snapping.
    fine: bool,
    touch: bool,
    /// A finger that pressed near the axis has not left it yet, so nothing turns.
    on_axis: bool,
    /// The direction off the axis the turn counts from, `None` while the grab and cursor lie on the axis.
    from: Option<Vec3>,
    /// Unsnapped turn of the last update without wrapping, in radians.
    turned: f32,
    /// The joint angle the drag sets, in degrees, the stored one until the drag turns it.
    pub angle_deg: f64,
    /// The joint offset along the axis the drag sets, in millimeters, the stored one until the drag slides it.
    pub offset: f64,
    /// Shift of a free drag in world millimeters.
    pub shift: [f64; 3],
    /// The joint handle the drag grabbed, which leaves the part only that handle's motion.
    pub handle: Option<JointHandle>,
}

#[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
fn vec3(v: nalgebra::Vector3<f64>) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

/// The point of `axis` beside `at`, and the direction of the axis along its Z.
fn hub(axis: &Isometry3<f64>, at: Vec3) -> (Vec3, Vec3) {
    let origin = vec3(axis.translation.vector);
    let z = vec3(axis.rotation * nalgebra::Vector3::z());
    (origin + z * (at - origin).dot(z), z)
}

/// Where `ray` meets the cylinder of `radius` about the line through `origin` along `z`,
/// in front of the camera, else where it passes closest to the line, as an offset off the line.
fn on_cylinder(ray: &Ray, origin: Vec3, z: Vec3, radius: f32) -> Vec3 {
    let off = ray.origin - origin;
    let off = off - z * off.dot(z);
    let dir = ray.dir - z * ray.dir.dot(z);
    let a = dir.length_squared();
    if a < 1e-12 {
        return off;
    }
    let b = off.dot(dir);
    let c = radius.mul_add(-radius, off.length_squared());
    let disc = b.mul_add(b, -a * c);
    let near = (disc >= 0.0)
        .then(|| [(-b - disc.sqrt()) / a, (-b + disc.sqrt()) / a])
        .and_then(|roots| roots.into_iter().find(|t| *t > 0.0));
    off + dir * near.unwrap_or(-b / a)
}

/// `value`, or `stored` when they differ only by rounding, so a drag back to the start stores nothing.
fn settled(value: f64, stored: f64) -> f64 {
    if (value - stored).abs() <= SETTLED * stored.abs().max(1.0) {
        stored
    } else {
        value
    }
}

impl PartDrag {
    /// A drag of the part at `path` grabbed at the world point `grab` under `cursor`.
    #[must_use]
    pub fn new(
        path: Vec<Uuid>,
        motion: PartMotion,
        grab: Vec3,
        camera: &Camera,
        bounds: iced::Rectangle,
        cursor: iced::Point,
        touch: bool,
    ) -> Self {
        let (angle_deg, offset) = match motion {
            PartMotion::Joint {
                angle_deg, offset, ..
            } => (angle_deg, offset),
            PartMotion::Free { .. } | PartMotion::Linkage { .. } => (0.0, 0.0),
        };
        let axis = match &motion {
            PartMotion::Joint { axis, turns, .. } => turns.then_some(axis),
            PartMotion::Linkage { turns_about, .. } => turns_about.as_ref(),
            PartMotion::Free { .. } => None,
        };
        // Seen from the side a turn follows the front of the part, which has only one way to go.
        let on_axis = touch
            && axis.is_some_and(|axis| {
                let (center, z) = hub(axis, grab);
                screen_ray(camera, cursor, bounds).dir.dot(z).abs() >= EDGE_ON
                    && finger_on_axis(camera, bounds, center, cursor)
            });
        Self {
            path,
            motion,
            grab,
            press: screen_ray(camera, cursor, bounds),
            ray: None,
            per_px: camera.world_per_pixel_at(grab, bounds.height),
            fine: false,
            touch,
            on_axis,
            from: None,
            turned: 0.0,
            angle_deg,
            offset,
            shift: [0.0; 3],
            handle: None,
        }
    }

    /// Follows the cursor as closely as the motion allows, snapped unless `fine`.
    pub fn update(
        &mut self,
        camera: &Camera,
        bounds: iced::Rectangle,
        cursor: iced::Point,
        fine: bool,
    ) {
        let ray = screen_ray(camera, cursor, bounds);
        let per_px = camera.world_per_pixel_at(self.grab, bounds.height);
        if let (true, PartMotion::Linkage { turns_about, .. }) = (self.on_axis, self.motion) {
            let (center, z) =
                turns_about.map_or((self.grab, Vec3::Z), |axis| hub(&axis, self.grab));
            if finger_on_axis(camera, bounds, center, cursor) {
                return;
            }
            // Out here the finger holds the part by the point under it, as if it were that large.
            self.grab = on_plane(&ray, center, z).unwrap_or(self.grab);
            self.on_axis = false;
        }
        (self.ray, self.per_px, self.fine) = (Some(ray), per_px, fine);
        match self.motion {
            PartMotion::Linkage { .. } => {}
            PartMotion::Free { .. } => {
                let normal = camera.front();
                if let (Some(to), Some(from)) = (
                    on_plane(&ray, self.grab, normal),
                    on_plane(&self.press, self.grab, normal),
                ) {
                    let shift = to - from;
                    self.shift = [shift.x, shift.y, shift.z].map(f64::from);
                }
            }
            PartMotion::Joint {
                axis,
                turns,
                slides,
                angle_deg,
                offset,
                angle_range,
                offset_range,
                ..
            } => {
                let origin = vec3(axis.translation.vector);
                let z = vec3(axis.rotation * nalgebra::Vector3::z());
                let mut raw_slide = 0.0;
                if slides && self.handle != Some(JointHandle::Turn) {
                    if let (Some(to), Some(from)) = (
                        along_axis(&ray, self.grab, z),
                        along_axis(&self.press, self.grab, z),
                    ) {
                        raw_slide = to - from;
                        let mut total = offset + f64::from(raw_slide);
                        if !fine {
                            let px_per_mm = f64::from(1.0 / per_px);
                            let floor = length_floor(px_per_mm, self.touch);
                            let step = length_step(offset, total, floor);
                            total = (total / step).round() * step;
                        }
                        let [low, high] = offset_range;
                        self.offset = settled(total.min(high).max(low), offset);
                    }
                }
                if self.on_axis {
                    let (center, _) = hub(&axis, self.grab + z * raw_slide);
                    self.on_axis = finger_on_axis(camera, bounds, center, cursor);
                    // The turn counts from where the finger leaves the axis, not from the grab.
                    self.from =
                        (on_plane(&ray, center, z).map(|at| at - center)).filter(|_| !self.on_axis);
                } else if turns && self.handle != Some(JointHandle::Slide) {
                    self.turn_to(&ray, origin, z, raw_slide, per_px, angle_deg, fine);
                    let [low, high] = angle_range;
                    self.angle_deg = self.angle_deg.min(high).max(low);
                }
            }
        }
    }

    /// The world point the drag grabbed.
    #[must_use]
    pub fn grabbed(&self) -> [f64; 3] {
        self.grab.to_array().map(f64::from)
    }

    /// A point on the line of sight through the cursor and its direction, `None` until the cursor moved.
    #[must_use]
    pub fn sight(&self) -> Option<[[f64; 3]; 2]> {
        let ray = self.ray?;
        Some([ray.origin, ray.dir].map(|v| v.to_array().map(f64::from)))
    }

    /// `angle_deg` snapped for a point turning `radius` millimeters from its axis, `None` while the drag snaps nothing.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the step depends on pixels"
    )]
    pub fn snapped_angle(&self, angle_deg: f64, radius: f64) -> Option<f64> {
        let step = angle_step(radius as f32 / self.per_px);
        (!self.fine).then(|| (angle_deg / step).round() * step)
    }

    /// `offset`, dragged from `start`, snapped, `None` while the drag snaps nothing.
    #[must_use]
    pub fn snapped_offset(&self, start: f64, offset: f64) -> Option<f64> {
        let floor = length_floor(f64::from(1.0 / self.per_px), self.touch);
        let step = length_step(start, offset, floor);
        (!self.fine).then(|| (offset / step).round() * step)
    }

    /// Turns the grab, slid by `slide` along the axis through `origin` along `z`, toward `ray`.
    #[allow(clippy::too_many_arguments)]
    fn turn_to(
        &mut self,
        ray: &Ray,
        origin: Vec3,
        z: Vec3,
        slide: f32,
        per_px: f32,
        angle_deg: f64,
        fine: bool,
    ) {
        let grab = self.grab + z * slide;
        let center = origin + z * (grab - origin).dot(z);
        let radial = grab - center;
        let radius = radial.length();
        let to = if ray.dir.dot(z).abs() >= EDGE_ON {
            match on_plane(ray, center, z) {
                Some(at) => at - center,
                None => return,
            }
        } else {
            on_cylinder(ray, center, z, radius)
        };
        let near = per_px * AXIS_PX;
        if self.from.is_none() {
            self.from = [radial, to].into_iter().find(|v| v.length() > near);
        }
        let Some(from) = self.from else {
            return;
        };
        if to.length() <= near {
            return;
        }
        let wrapped = z.dot(from.cross(to)).atan2(from.dot(to));
        let pi = std::f32::consts::PI;
        self.turned += (wrapped - self.turned + pi).rem_euclid(2.0 * pi) - pi;
        let mut total = angle_deg + f64::from(self.turned).to_degrees();
        if !fine {
            let step = angle_step(radius / per_px);
            total = (total / step).round() * step;
        }
        self.angle_deg = settled(total, angle_deg);
    }
}

/// Starts a part drag when the press at the cursor lands on a part the application lets move,
/// the innermost such one of a part inside others.
pub(super) fn grab_part(
    state: &mut ModelingViewportState,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
    touch: bool,
) -> bool {
    if state.inbox.part_motions.is_empty() || state.inbox.pick_mode != PickMode::Normal {
        return false;
    }
    let cursor = state.view.cursor_position;
    let ray = screen_ray(&state.view.camera, cursor, bounds);
    let Some(hit) = face_hit(mesh, &ray, state.clip(mesh)) else {
        return false;
    };
    let pressed: Vec<Uuid> = hit.name.instances().collect();
    let innermost = (state.inbox.part_motions.iter())
        .filter(|(path, _)| pressed.starts_with(path))
        .max_by_key(|(path, _)| path.len())
        .cloned();
    let Some((path, motion)) = innermost else {
        return false;
    };
    let grab = ray.origin + ray.dir * hit.t;
    state.tools.part_drag = Some(PartDrag::new(
        path,
        motion,
        grab,
        &state.view.camera,
        bounds,
        cursor,
        touch,
    ));
    // The press belongs to the part, so its release neither picks nor pans.
    state.view.press_position = None;
    state.view.dragging = false;
    true
}

/// Moves the dragged part toward `position`. Returns whether a part drag took the move.
pub(super) fn drag_part(
    state: &mut ModelingViewportState,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> bool {
    let Some(mut drag) = state.tools.part_drag.take() else {
        return false;
    };
    drag.update(
        &state.view.camera,
        bounds,
        position,
        state.view.modifiers.shift(),
    );
    state.tools.part_drag = Some(drag);
    true
}
