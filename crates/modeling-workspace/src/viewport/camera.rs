use glam::{Mat4, Quat, Vec2, Vec3};
use modeling_module::operation::sketch::ResolvedFrame;

/// Closest the camera gets to its target.
const MIN_DISTANCE: f32 = 0.05;

/// Size in mm an empty view spans.
pub const DEFAULT_VIEW_SIZE: f32 = 100.0;

/// Vertical field of view of the perspective projection, which the view cube draws with too.
pub const FOV: f32 = 35.0_f32.to_radians();

/// Vertical field of view that a saved view's distance and the grid's spacing are measured at.
pub const SAVED_FOV: f32 = std::f32::consts::FRAC_PI_3;

/// Share of the free frame a framed scene fills along its tighter axis.
pub const FIT_FILL: f32 = 0.85;

/// Smallest and largest height an orthographic zoom shows, in mm.
const MIN_HEIGHT: f32 = 0.01;
const MAX_HEIGHT: f32 = 1.0e6;

/// How far the ground grid reaches from the target, in saved distances.
pub const GRID_REACH: f32 = 4.0;

pub use scene::view::Projection;

#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    pub pos: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    /// Turn about the view axis, counterclockwise on screen.
    pub roll: f32,
    /// Orbit center: rotation pivots around this point.
    pub target: Vec3,
    pub projection: Projection,
    pub aspect: f32,
    pub near: f32,
    pub far: f32,
    /// Normalized device offset of the image, so the view center can sit
    /// in the part of the view that floating panels leave free.
    pub lens_shift: Vec2,
}

/// Named view directions, with +Z up and the front looking along +Y.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandardView {
    Front,
    Back,
    Top,
    Bottom,
    Left,
    Right,
    /// Isometric from the front, right, and top.
    Iso,
}

impl StandardView {
    #[must_use]
    pub fn yaw_pitch(self) -> (f32, f32) {
        use std::f32::consts::{FRAC_PI_2, PI};
        match self {
            Self::Front => (FRAC_PI_2, 0.0),
            Self::Back => (-FRAC_PI_2, 0.0),
            // Top and bottom share the front's heading so orbiting away
            // from them tilts toward the front view.
            Self::Top => (FRAC_PI_2, -FRAC_PI_2),
            Self::Bottom => (FRAC_PI_2, FRAC_PI_2),
            Self::Left => (0.0, 0.0),
            Self::Right => (PI, 0.0),
            Self::Iso => (0.75 * PI, -(1.0 / 3.0_f32.sqrt()).asin()),
        }
    }

    /// Whether the view looks straight onto a face of the view cube.
    #[must_use]
    pub const fn is_face(self) -> bool {
        !matches!(self, Self::Iso)
    }
}

impl Default for Camera {
    fn default() -> Self {
        let (yaw, pitch) = StandardView::Iso.yaw_pitch();
        let mut camera = Self {
            pos: Vec3::ZERO,
            yaw,
            pitch,
            roll: 0.0,
            target: Vec3::ZERO,
            projection: Projection::Perspective { fov: FOV },
            aspect: 1.0,
            near: 0.1,
            far: 1000.0,
            lens_shift: Vec2::ZERO,
        };
        camera.set_distance(from_saved_distance(1.5 * DEFAULT_VIEW_SIZE));
        camera
    }
}

/// Distance from the target at which the perspective projection shows as much as a camera at
/// [`SAVED_FOV`] standing `distance` away.
#[must_use]
pub fn from_saved_distance(distance: f32) -> f32 {
    distance * (SAVED_FOV / 2.0).tan() / (FOV / 2.0).tan()
}

/// The yaw, pitch and roll of a view looking as one of `yaw`, `pitch` and `roll` does after
/// `rotation` turned it.
#[must_use]
pub fn turned(yaw: f32, pitch: f32, roll: f32, rotation: Quat) -> (f32, f32, f32) {
    let looking = |yaw, pitch, roll| Camera {
        yaw,
        pitch,
        roll,
        ..Camera::default()
    };
    let camera = looking(yaw, pitch, roll);
    let (front, right) = (rotation * camera.front(), rotation * camera.right());
    let pitch = front.z.clamp(-1.0, 1.0).asin();
    // Straight up or down the yaw only turns the view, so it takes all of the turn.
    let yaw = if front.x.abs() < 1e-6 && front.y.abs() < 1e-6 {
        right.x.atan2(-right.y)
    } else {
        front.y.atan2(front.x)
    };
    let unrolled = looking(yaw, pitch, 0.0).right();
    let roll = unrolled.cross(right).dot(front).atan2(unrolled.dot(right));
    (yaw, pitch, roll)
}

/// Where world points show inside the widget bounds, from [`Camera::to_screen`].
#[derive(Debug, Clone, Copy)]
pub struct ToScreen {
    matrix: Mat4,
    bounds: iced::Rectangle,
}

impl ToScreen {
    /// Where `world` shows, `None` when it falls outside the camera's depth range.
    #[must_use]
    pub fn at(&self, world: Vec3) -> Option<iced::Point> {
        let ndc = self.matrix.project_point3(world);
        (0.0..=1.0).contains(&ndc.z).then(|| {
            iced::Point::new(
                f32::midpoint(ndc.x, 1.0).mul_add(self.bounds.width, self.bounds.x),
                ((1.0 - ndc.y) / 2.0).mul_add(self.bounds.height, self.bounds.y),
            )
        })
    }
}

impl Camera {
    /// Moves the camera with the scene it looks at when `rotation`, then `translation`, moves
    /// that scene, so the moved scene shows as before.
    pub fn moved_by(&mut self, rotation: Quat, translation: Vec3) {
        self.pos = rotation * self.pos + translation;
        self.target = rotation * self.target + translation;
        (self.yaw, self.pitch, self.roll) = turned(self.yaw, self.pitch, self.roll, rotation);
    }

    pub fn set_aspect(&mut self, width: f32, height: f32) {
        self.aspect = width / height;
    }

    #[must_use]
    pub fn front(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(cy * cp, sy * cp, sp).normalize()
    }

    /// Horizontal before the roll and derived from yaw alone, so the view
    /// stays continuous through straight top-down and bottom-up views.
    #[must_use]
    pub fn right(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        Quat::from_axis_angle(self.front(), self.roll) * Vec3::new(sy, -cy, 0.0)
    }

    #[must_use]
    pub fn up(&self) -> Vec3 {
        self.right().cross(self.front()).normalize()
    }

    /// What the scene shows of the camera, without its aspect.
    #[must_use]
    pub fn view(&self) -> scene::View {
        scene::View {
            eye: self.pos,
            front: self.front(),
            up: self.up(),
            projection: self.projection,
            near: self.near,
            far: self.far,
            lens_shift: self.lens_shift,
        }
    }

    #[must_use]
    pub fn view_matrix(&self) -> Mat4 {
        self.view().view_matrix()
    }

    #[must_use]
    pub fn projection_matrix(&self) -> Mat4 {
        self.projection
            .matrix(self.aspect, self.near, self.far, self.lens_shift)
    }

    #[must_use]
    pub fn view_projection_matrix(&self) -> Mat4 {
        self.projection_matrix() * self.view_matrix()
    }

    /// Distance from the camera to its orbit target.
    #[must_use]
    pub fn distance(&self) -> f32 {
        (self.pos - self.target).length()
    }

    /// Distance from the target at which a perspective camera at [`SAVED_FOV`] shows as much.
    #[must_use]
    pub fn saved_distance(&self) -> f32 {
        self.view_height() / (2.0 * (SAVED_FOV / 2.0).tan())
    }

    /// Places the camera on its current view direction at `distance`
    /// behind the target.
    pub fn set_distance(&mut self, distance: f32) {
        self.pos = self.target - self.front() * distance.max(MIN_DISTANCE);
    }

    /// Scales the view by `factor` around `point`, which keeps its screen
    /// position. Below 1 zooms in.
    pub fn zoom_at(&mut self, factor: f32, point: Vec3) {
        match self.projection {
            Projection::Perspective { .. } => {
                let factor = factor.max(MIN_DISTANCE / self.distance());
                self.pos = point + (self.pos - point) * factor;
                self.target = point + (self.target - point) * factor;
            }
            // Only sideways moves: depth must keep the sketch plane in range.
            Projection::Orthographic { height } => {
                let zoomed = (height * factor).clamp(MIN_HEIGHT, MAX_HEIGHT);
                let factor = zoomed / height;
                self.projection = Projection::Orthographic { height: zoomed };
                let front = self.front();
                let offset = point - self.target;
                let shift = (offset - front * offset.dot(front)) * (1.0 - factor);
                self.pos += shift;
                self.target += shift;
            }
        }
    }

    /// Where a view ray crosses the plane through the target facing the
    /// camera.
    #[must_use]
    pub fn focal_point(&self, origin: Vec3, dir: Vec3) -> Vec3 {
        let front = self.front();
        origin + dir * ((self.target - origin).dot(front) / dir.dot(front))
    }

    /// Looks along a standard direction, keeping the target and distance.
    pub fn set_view(&mut self, view: StandardView) {
        let distance = self.distance();
        (self.yaw, self.pitch) = view.yaw_pitch();
        self.roll = 0.0;
        self.set_distance(distance);
    }

    /// Frames an axis-aligned box inside `frame`, the unobstructed part of
    /// the view in fractions of its size, keeping the view direction.
    pub fn fit(&mut self, min: Vec3, max: Vec3, frame: iced::Rectangle) {
        // Keeps a straight line seen end-on from putting the camera on it.
        const MIN_EXTENT: f32 = 1.0;
        let center = (min + max) / 2.0;
        let half = ((max - min) / 2.0).max(Vec3::splat(MIN_EXTENT / 2.0));
        let (right, up, front) = (self.right(), self.up(), self.front());
        // Corners in camera axes relative to the box center.
        let corners = (0..8).map(|i| {
            let c = Vec3::new(
                if i & 1 == 0 { -half.x } else { half.x },
                if i & 2 == 0 { -half.y } else { half.y },
                if i & 4 == 0 { -half.z } else { half.z },
            );
            Vec3::new(c.dot(right), c.dot(up), c.dot(front))
        });
        // Half extents the box may fill, in normalized device coordinates.
        let (fill_x, fill_y) = (frame.width * FIT_FILL, frame.height * FIT_FILL);
        match self.projection {
            Projection::Perspective { fov } => {
                let tan_y = (fov / 2.0).tan() * fill_y;
                let tan_x = (fov / 2.0).tan() * self.aspect * fill_x;
                // Each corner needs the camera far enough back that it lies
                // inside both the horizontal and the vertical frustum edge.
                let distance = corners
                    .map(|c| (c.x.abs() / tan_x).max(c.y.abs() / tan_y) - c.z)
                    .fold(0.0, f32::max);
                self.target = center;
                self.set_distance(distance);
                self.clip_to(Some((min, max)));
            }
            Projection::Orthographic { .. } => {
                let half_height = corners
                    .map(|c| (c.y.abs() / fill_y).max(c.x.abs() / (fill_x * self.aspect)))
                    .fold(0.0, f32::max);
                self.projection = Projection::Orthographic {
                    height: 2.0 * half_height,
                };
                let offset = center - self.target;
                let shift = offset - front * offset.dot(front);
                self.pos += shift;
                self.target += shift;
                self.clip_to(Some((min, max)));
            }
        }
        // The box center sits on the view axis, so it also stays in place
        // while orbiting. The lens shift moves it to the frame center.
        self.center_in(frame);
    }

    /// Shows the target at the center of `frame`, in fractions of the view size.
    pub fn center_in(&mut self, frame: iced::Rectangle) {
        self.lens_shift = Vec2::new(
            2.0f32.mul_add(frame.center_x(), -1.0),
            2.0f32.mul_add(-frame.center_y(), 1.0),
        );
    }

    /// Shifts the picture so the target shows at `at` in a window of `size`.
    pub fn aim_at(&mut self, at: iced::Point, size: iced::Size) {
        let at = iced::Point::new(at.x / size.width, at.y / size.height);
        self.center_in(iced::Rectangle::new(at, iced::Size::ZERO));
    }

    /// Keeps the clip planes around the target, the scene and, in orthographic, the ground grid.
    pub fn clip_to(&mut self, scene: Option<(Vec3, Vec3)>) {
        match self.projection {
            Projection::Perspective { .. } => {
                let distance = self.distance();
                let reach = scene.map_or(0.0, |(min, max)| {
                    (self.pos - (min + max) / 2.0).length() + (max - min).length() / 2.0
                });
                self.near = distance * 0.01;
                self.far = (distance * 100.0).max(reach * 1.1);
            }
            // The camera depth does not change the image, so the camera
            // stands just far enough back that the scene and the grid lie in
            // front of it from every direction, which keeps them there while
            // orbiting and the depth range as tight as the zoom allows.
            Projection::Orthographic { .. } => {
                let scene = scene.map_or(0.0, |(min, max)| {
                    ((min + max) / 2.0 - self.target).length() + (max - min).length() / 2.0
                });
                let reach = scene.max(GRID_REACH * self.saved_distance());
                let distance = reach + 1.0;
                self.set_distance(distance);
                self.near = Self::default().near;
                self.far = distance + reach + 1.0;
            }
        }
    }

    #[must_use]
    pub const fn is_orthographic(&self) -> bool {
        matches!(self.projection, Projection::Orthographic { .. })
    }

    /// Switches between the projections, keeping how large the target's
    /// depth appears.
    pub fn set_orthographic(&mut self, orthographic: bool) {
        match (self.projection, orthographic) {
            (Projection::Perspective { .. }, true) => {
                self.projection = Projection::Orthographic {
                    height: self.view_height(),
                };
            }
            (Projection::Orthographic { height }, false) => {
                self.projection = Projection::Perspective { fov: FOV };
                self.set_distance(height / (2.0 * (FOV / 2.0).tan()));
            }
            _ => {}
        }
    }

    /// Orthographic view straight onto a sketch frame, from above everything in `scene`.
    pub fn align_to(&mut self, frame: &ResolvedFrame, scene: Option<(Vec3, Vec3)>) {
        #[allow(clippy::cast_possible_truncation)]
        let normal = Vec3::new(
            frame.normal[0] as f32,
            frame.normal[1] as f32,
            frame.normal[2] as f32,
        )
        .normalize();
        #[allow(clippy::cast_possible_truncation)]
        let origin = Vec3::new(
            frame.origin[0] as f32,
            frame.origin[1] as f32,
            frame.origin[2] as f32,
        );
        let (above, extent) = scene.map_or((0.0, 0.0), |(min, max)| {
            let above = (0..8)
                .map(|i| {
                    let corner = Vec3::new(
                        if i & 1 == 0 { min.x } else { max.x },
                        if i & 2 == 0 { min.y } else { max.y },
                        if i & 4 == 0 { min.z } else { max.z },
                    );
                    (corner - origin).dot(normal)
                })
                .fold(0.0, f32::max);
            (above, (max - min).length())
        });
        let distance = (above + 1.0).max(5.0);
        self.pos = origin + normal * distance;
        self.target = origin;
        // Derive yaw/pitch so the camera faces along -normal.
        let front = -normal;
        self.pitch = front.z.asin();
        self.yaw = if front.x.abs() < 1e-6 && front.y.abs() < 1e-6 {
            // Straight up/down: turn so the sketch's x axis points right.
            #[allow(clippy::cast_possible_truncation)]
            (frame.x_axis[0] as f32).atan2(-frame.x_axis[1] as f32)
        } else {
            front.y.atan2(front.x)
        };
        self.roll = 0.0;
        self.projection = Projection::Orthographic {
            height: 0.75 * DEFAULT_VIEW_SIZE,
        };
        let defaults = Self::default();
        self.near = defaults.near;
        self.far = defaults.far.max(distance + extent);
    }

    /// Restores the default perspective view after sketch mode.
    pub fn default_perspective(&mut self) {
        *self = Self {
            aspect: self.aspect,
            ..Self::default()
        };
    }

    /// Screen position of a world point inside the widget bounds, `None`
    /// when it falls outside the camera's depth range.
    #[must_use]
    pub fn world_to_screen(&self, world: [f64; 3], bounds: iced::Rectangle) -> Option<iced::Point> {
        let world = Vec3::from_array(world.map(|n| n as f32));
        self.to_screen(bounds).at(world)
    }

    /// [`Self::world_to_screen`] for many points, working out the view only once.
    #[allow(clippy::cast_possible_truncation)]
    pub fn projector(&self, bounds: iced::Rectangle) -> impl Fn([f64; 3]) -> Option<iced::Point> {
        let to_screen = self.to_screen(bounds);
        move |world| to_screen.at(Vec3::from_array(world.map(|n| n as f32)))
    }

    /// The camera's view in `bounds`, worked out once for many points.
    #[must_use]
    pub fn to_screen(&self, bounds: iced::Rectangle) -> ToScreen {
        let mut camera = self.clone();
        camera.set_aspect(bounds.width, bounds.height);
        ToScreen {
            matrix: camera.view_projection_matrix(),
            bounds,
        }
    }

    /// Screen box around `points` inside the widget bounds, `None` without
    /// points or when one falls outside the camera's depth range.
    #[must_use]
    pub fn screen_box(&self, points: &[Vec3], bounds: iced::Rectangle) -> Option<iced::Rectangle> {
        let mut camera = self.clone();
        camera.set_aspect(bounds.width, bounds.height);
        let matrix = camera.view_projection_matrix();
        let (mut min, mut max) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        for point in points {
            let ndc = matrix.project_point3(*point);
            if !(0.0..=1.0).contains(&ndc.z) {
                return None;
            }
            (min, max) = (min.min(ndc.truncate()), max.max(ndc.truncate()));
        }
        (min.x <= max.x).then(|| iced::Rectangle {
            x: f32::midpoint(min.x, 1.0).mul_add(bounds.width, bounds.x),
            y: ((1.0 - max.y) / 2.0).mul_add(bounds.height, bounds.y),
            width: (max.x - min.x) / 2.0 * bounds.width,
            height: (max.y - min.y) / 2.0 * bounds.height,
        })
    }

    /// World height the view spans at the target's depth.
    #[must_use]
    pub fn view_height(&self) -> f32 {
        match self.projection {
            Projection::Perspective { fov } => 2.0 * self.distance() * (fov / 2.0).tan(),
            Projection::Orthographic { height } => height,
        }
    }

    /// World length one pixel covers at the target's depth.
    #[must_use]
    pub fn world_per_pixel(&self, viewport_height: f32) -> f32 {
        self.view_height() / viewport_height
    }

    /// World length one pixel covers at the depth of `point`.
    #[must_use]
    pub fn world_per_pixel_at(&self, point: Vec3, viewport_height: f32) -> f32 {
        let visible_height = match self.projection {
            Projection::Perspective { fov } => {
                2.0 * (point - self.pos).dot(self.front()).max(self.near) * (fov / 2.0).tan()
            }
            Projection::Orthographic { height } => height,
        };
        visible_height / viewport_height
    }

    /// Drags the scene by a cursor move in pixels, so the point under the
    /// cursor at the target's depth follows it.
    pub fn drag_pan(&mut self, delta: iced::Vector, viewport_height: f32) {
        let scale = self.world_per_pixel(viewport_height);
        self.pan(-delta.x * scale, delta.y * scale);
    }

    pub fn pan(&mut self, x: f32, y: f32) {
        let shift = self.right() * x + self.up() * y;
        self.pos += shift;
        self.target += shift;
    }

    /// Orbits the camera around its target.
    pub fn rotate(&mut self, yaw_delta: f32, pitch_delta: f32) {
        let distance = self.distance();
        self.yaw += yaw_delta;
        self.pitch = (self.pitch + pitch_delta)
            .clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
        self.set_distance(distance);
    }

    /// Orbits the camera around `pivot`, which keeps its place on screen,
    /// and moves the target onto the view axis at the pivot's depth.
    pub fn rotate_around(&mut self, pivot: Vec3, yaw_delta: f32, pitch_delta: f32) {
        let offset = pivot - self.pos;
        let (right, up, front) = (
            offset.dot(self.right()),
            offset.dot(self.up()),
            offset.dot(self.front()),
        );
        self.yaw += yaw_delta;
        self.pitch = (self.pitch + pitch_delta)
            .clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
        self.pos = pivot - (self.right() * right + self.up() * up + self.front() * front);
        self.target = self.pos + self.front() * front.max(MIN_DISTANCE);
    }

    /// Turns the camera by `angle` about the view axis through `pivot`,
    /// which keeps its place on screen. The scene turns counterclockwise.
    pub fn roll_around(&mut self, pivot: Vec3, angle: f32) {
        let turn = Quat::from_axis_angle(self.front(), angle);
        self.pos = pivot + turn * (self.pos - pivot);
        self.target = pivot + turn * (self.target - pivot);
        self.roll += angle;
    }
}

#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct CameraUniform {
    pub view_proj: Mat4,
}

impl From<&Camera> for CameraUniform {
    fn from(camera: &Camera) -> Self {
        Self {
            view_proj: camera.view_projection_matrix(),
        }
    }
}
