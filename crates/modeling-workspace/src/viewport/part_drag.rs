//! Dragging an assembly part along the motion its joints leave it.

use glam::Vec3;
use modeling_module::tool::sizes::Rounding;
use nalgebra::{Isometry3, UnitQuaternion};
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

/// Below this cosine between the view ray and the normal of the plane a part slides in, the
/// part follows only across the view, where the cursor still tells how far. A cursor moved
/// toward the horizon of the plane later pulls no farther than a ray this flat reaches.
const FLAT: f32 = 0.1;

/// Above this cosine between the view ray and the way from a ball's center to the grab, the grab
/// rolls on the far side of the sphere.
const OUTLINE: f32 = 0.1;

/// The slides a Planar joint leaves a part in the plane across its axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AcrossMotion {
    /// Where the part slides as each of the two offsets grows.
    pub directions: [nalgebra::Vector3<f64>; 2],
    /// The joint's stored offsets in millimeters.
    pub offsets: [f64; 2],
    /// The lowest and highest of each offset, infinite where unlimited.
    pub ranges: [[f64; 2]; 2],
}

/// The turns every way about a point a Ball joint leaves a part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BallMotion {
    /// The center, with the axes [`PartDrag::roll`] turns about.
    pub frame: Isometry3<f64>,
    /// Whether the joint's numbers count the turn the other way round than the part turns.
    pub reversed: bool,
    /// The joint's stored tilt and direction in degrees.
    pub swing_deg: [f64; 2],
}

/// How a part moves when dragged, set by the application per instance.
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "an assembly holds one per part, and copies them freely"
)]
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
        /// Set for a Planar joint, whose part slides across the axis and turns by its handle only.
        across: Option<AcrossMotion>,
        /// Set for a Ball joint, whose part rolls about its center and turns about `axis` by its handle only.
        ball: Option<BallMotion>,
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
    /// The offsets across the joint axis the drag sets, in millimeters, the stored ones until the drag slides them.
    pub across: [f64; 2],
    /// The turn a Ball joint gets before its stored one, in the frame of its [`BallMotion`].
    pub roll: UnitQuaternion<f64>,
    /// Shift of a free drag in world millimeters.
    pub shift: [f64; 3],
    /// The joint handle the drag grabbed, which leaves the part only that handle's motion.
    pub handle: Option<JointHandle>,
    /// The unit whose round numbers the slide snaps to.
    pub rounding: Rounding,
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

/// Where `ray` meets the sphere of `radius` about `center`, on its `far` side or the near one,
/// else the point of its outline the ray passes closest to, as an offset off the center.
fn on_sphere(ray: &Ray, center: Vec3, radius: f32, far: bool) -> Option<Vec3> {
    let dir = ray.dir.try_normalize()?;
    let off = ray.origin - center;
    let beside = off - dir * off.dot(dir);
    let depth = radius.mul_add(radius, -beside.length_squared());
    if depth <= 0.0 {
        return Some(beside.try_normalize()? * radius);
    }
    Some(beside + dir * if far { depth.sqrt() } else { -depth.sqrt() })
}

/// `value`, or `stored` when they differ only by rounding, so a drag back to the start stores nothing.
fn settled(value: f64, stored: f64) -> f64 {
    if (value - stored).abs() <= SETTLED * stored.abs().max(1.0) {
        stored
    } else {
        value
    }
}

/// `value` rounded to `step`, or `start` while the drag moved it by less than half a step, so a
/// number the cursor did not mean to change keeps what is stored.
fn snapped(start: f64, value: f64, step: f64) -> f64 {
    if (value - start).abs() < step / 2.0 {
        start
    } else {
        (value / step).round() * step
    }
}

/// `ray`, bent to go at least [`FLAT`] along `into`, the way the press looked at the plane.
fn steepened(ray: &Ray, into: Vec3) -> Ray {
    let facing = ray.dir.dot(into);
    if facing >= FLAT {
        return *ray;
    }
    let along = (ray.dir - into * facing).normalize_or_zero();
    Ray {
        dir: along * FLAT.mul_add(-FLAT, 1.0).sqrt() + into * FLAT,
        ..*ray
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
        let (angle_deg, offset, across) = match motion {
            PartMotion::Joint {
                angle_deg,
                offset,
                across,
                ..
            } => (angle_deg, offset, across.map_or([0.0; 2], |a| a.offsets)),
            PartMotion::Free { .. } | PartMotion::Linkage { .. } => (0.0, 0.0, [0.0; 2]),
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
            across,
            roll: UnitQuaternion::identity(),
            shift: [0.0; 3],
            handle: None,
            rounding: Rounding::default(),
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
                    self.shift = std::array::from_fn(|i| {
                        // An axis along the normal stays out of the plane, which rounding leaves.
                        if Vec3::AXES[i].cross(normal).length() > 1e-4 {
                            f64::from(shift[i])
                        } else {
                            0.0
                        }
                    });
                }
            }
            PartMotion::Joint {
                axis,
                angle_deg,
                offset,
                angle_range,
                offset_range,
                across,
                ball,
                ..
            } => {
                let origin = vec3(axis.translation.vector);
                let z = vec3(axis.rotation * nalgebra::Vector3::z());
                let mut raw_slide = 0.0;
                if self.slides() {
                    if let (Some(to), Some(from)) = (
                        along_axis(&ray, self.grab, z),
                        along_axis(&self.press, self.grab, z),
                    ) {
                        raw_slide = to - from;
                        let mut total = offset + f64::from(raw_slide);
                        if !fine {
                            let px_per_mm = f64::from(1.0 / per_px);
                            let floor = length_floor(px_per_mm, self.touch, self.rounding);
                            total = snapped(
                                offset,
                                total,
                                length_step(offset, total, floor, self.rounding),
                            );
                        }
                        let [low, high] = offset_range;
                        self.offset = settled(total.min(high).max(low), offset);
                    }
                }
                if let Some(across) = across.filter(|_| self.slides_across()) {
                    self.slide_across(&ray, z, across, per_px, fine);
                }
                if let Some(ball) = ball.filter(|_| self.rolls()) {
                    self.roll_to(&ray, &ball, per_px);
                }
                if self.turns() && self.on_axis {
                    let (center, _) = hub(&axis, self.grab + z * raw_slide);
                    self.on_axis = finger_on_axis(camera, bounds, center, cursor);
                    // The turn counts from where the finger leaves the axis, not from the grab.
                    self.from =
                        (on_plane(&ray, center, z).map(|at| at - center)).filter(|_| !self.on_axis);
                } else if self.turns() {
                    self.turn_to(&ray, origin, z, raw_slide, per_px, angle_deg, fine);
                    let [low, high] = angle_range;
                    self.angle_deg = self.angle_deg.min(high).max(low);
                }
            }
        }
    }

    /// Whether the drag sets the joint's angle.
    #[must_use]
    pub const fn turns(&self) -> bool {
        match (self.motion, self.handle) {
            (PartMotion::Joint { turns, .. }, Some(JointHandle::Turn)) => turns,
            (
                PartMotion::Joint {
                    turns,
                    across,
                    ball,
                    ..
                },
                None,
            ) => turns && across.is_none() && ball.is_none(),
            _ => false,
        }
    }

    /// Whether the drag sets the joint's offset along its axis.
    #[must_use]
    pub fn slides(&self) -> bool {
        self.handle != Some(JointHandle::Turn)
            && matches!(self.motion, PartMotion::Joint { slides: true, .. })
    }

    /// Whether the drag sets the joint's offsets across its axis.
    #[must_use]
    pub const fn slides_across(&self) -> bool {
        self.handle.is_none()
            && matches!(
                self.motion,
                PartMotion::Joint {
                    across: Some(_),
                    ..
                }
            )
    }

    /// Whether the drag rolls the part of a Ball joint.
    #[must_use]
    pub const fn rolls(&self) -> bool {
        self.handle.is_none() && matches!(self.motion, PartMotion::Joint { ball: Some(_), .. })
    }

    /// Rolls the grab over the sphere about the center of `ball` toward `ray`, the shortest way.
    fn roll_to(&mut self, ray: &Ray, ball: &BallMotion, per_px: f32) {
        let center = vec3(ball.frame.translation.vector);
        let grabbed = self.grab - center;
        let radius = grabbed.length();
        if radius <= per_px * AXIS_PX {
            return;
        }
        // A grab about at the outline comes toward the viewer.
        let far = grabbed.normalize().dot(self.press.dir) > OUTLINE;
        let at = |ray: &Ray| {
            on_sphere(ray, center, radius, far)
                .map(|at| nalgebra::Vector3::from(at.to_array().map(f64::from)))
        };
        let Some((from, to)) = at(&self.press).zip(at(ray)) else {
            return;
        };
        // Opposite points leave the way open, so the part waits for the next move.
        let Some(turn) = UnitQuaternion::rotation_between(&from, &to) else {
            return;
        };
        let turn = ball.frame.rotation.inverse() * turn * ball.frame.rotation;
        self.roll = if ball.reversed { turn.inverse() } else { turn };
    }

    /// Slides the grab in the plane along `normal` toward `ray`.
    fn slide_across(
        &mut self,
        ray: &Ray,
        normal: Vec3,
        across: AcrossMotion,
        per_px: f32,
        fine: bool,
    ) {
        let facing = self.press.dir.dot(normal);
        let shift = if facing.abs() >= FLAT {
            let ray = steepened(ray, normal * facing.signum());
            on_plane(&ray, self.grab, normal)
                .zip(on_plane(&self.press, self.grab, normal))
                .map(|(to, from)| to - from)
        } else {
            let aside = normal.cross(self.press.dir).normalize_or_zero();
            along_axis(ray, self.grab, aside)
                .zip(along_axis(&self.press, self.grab, aside))
                .map(|(to, from)| aside * (to - from))
        };
        let Some(shift) = shift else {
            return;
        };
        let floor = length_floor(f64::from(1.0 / per_px), self.touch, self.rounding);
        for (index, start) in across.offsets.into_iter().enumerate() {
            let mut total = start + f64::from(shift.dot(vec3(across.directions[index])));
            if !fine {
                total = snapped(
                    start,
                    total,
                    length_step(start, total, floor, self.rounding),
                );
            }
            let [low, high] = across.ranges[index];
            self.across[index] = settled(total.min(high).max(low), start);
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

    /// `angle_deg`, dragged from `start`, snapped for a point turning `radius` millimeters from its axis, `None` while the drag snaps nothing.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the step depends on pixels"
    )]
    pub fn snapped_angle(&self, start: f64, angle_deg: f64, radius: f64) -> Option<f64> {
        let step = angle_step(radius as f32 / self.per_px);
        (!self.fine).then(|| snapped(start, angle_deg, step))
    }

    /// `offset`, dragged from `start`, snapped, `None` while the drag snaps nothing.
    #[must_use]
    pub fn snapped_offset(&self, start: f64, offset: f64) -> Option<f64> {
        let floor = length_floor(f64::from(1.0 / self.per_px), self.touch, self.rounding);
        let step = length_step(start, offset, floor, self.rounding);
        (!self.fine).then(|| snapped(start, offset, step))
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
            total = snapped(angle_deg, total, angle_step(radius / per_px));
        }
        self.angle_deg = settled(total, angle_deg);
    }
}

/// Starts a part drag when the press at the cursor lands on a part the application lets move, the
/// innermost such one of a part inside others. A part it doesn't is noted as held and stops drawing
/// hovered, as the drag then pans.
pub(super) fn grab_part(
    state: &mut ModelingViewportState,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
    touch: bool,
) -> bool {
    if state.inbox.pick_mode != PickMode::Normal {
        return false;
    }
    let cursor = state.view.cursor_position;
    let ray = screen_ray(&state.view.camera, cursor, bounds);
    let Some(hit) = face_hit(mesh, &ray, state.clip(mesh)) else {
        return false;
    };
    let pressed: Vec<Uuid> = hit.name.instances().collect();
    let Some(outermost) = pressed.first().copied() else {
        return false;
    };
    let innermost = (state.inbox.part_motions.iter())
        .filter(|(path, _)| pressed.starts_with(path))
        .max_by_key(|(path, _)| path.len())
        .cloned();
    let Some((path, motion)) = innermost else {
        // Kept, so the pointer hovers what lies under it again after the drag.
        let hover_camera = state.view.hover_camera.take();
        state.clear_hover();
        state.view.hover_camera = hover_camera;
        state.tools.held_press = Some(outermost);
        return false;
    };
    let grab = ray.origin + ray.dir * hit.t;
    state.tools.part_drag = Some(PartDrag {
        rounding: state.inbox.rounding,
        ..PartDrag::new(
            path,
            motion,
            grab,
            &state.view.camera,
            bounds,
            cursor,
            touch,
        )
    });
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
