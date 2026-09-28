use glam::{Mat4, Vec3};
use modeling_module::operation::sketch::ResolvedFrame;

/// Closest the camera gets to its target.
const MIN_DISTANCE: f32 = 0.05;

/// How the camera projects the scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Projection {
    Perspective {
        fov: f32,
    },
    /// World-space height of the visible area.
    Orthographic {
        height: f32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    pub pos: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    /// Orbit center: rotation pivots around this point.
    pub target: Vec3,
    pub projection: Projection,
    pub aspect: f32,
    pub near: f32,
    pub far: f32,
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
}

impl Default for Camera {
    fn default() -> Self {
        let (yaw, pitch) = StandardView::Iso.yaw_pitch();
        let mut camera = Self {
            pos: Vec3::ZERO,
            yaw,
            pitch,
            target: Vec3::ZERO,
            projection: Projection::Perspective {
                fov: 60.0_f32.to_radians(),
            },
            aspect: 1.0,
            near: 0.1,
            far: 1000.0,
        };
        camera.set_distance(6.0);
        camera
    }
}

impl Camera {
    pub fn set_aspect(&mut self, width: f32, height: f32) {
        self.aspect = width / height;
    }

    #[must_use]
    pub fn front(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(cy * cp, sy * cp, sp).normalize()
    }

    /// Horizontal and derived from yaw alone, so the view stays continuous
    /// through straight top-down and bottom-up views.
    #[must_use]
    pub fn right(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        Vec3::new(sy, -cy, 0.0)
    }

    #[must_use]
    pub fn up(&self) -> Vec3 {
        self.right().cross(self.front()).normalize()
    }

    #[must_use]
    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_to_rh(self.pos, self.front(), self.up())
    }

    #[must_use]
    pub fn projection_matrix(&self) -> Mat4 {
        match self.projection {
            Projection::Perspective { fov } => {
                Mat4::perspective_rh(fov, self.aspect, self.near, self.far)
            }
            Projection::Orthographic { height } => {
                let width = height * self.aspect;
                Mat4::orthographic_rh(
                    -width / 2.0,
                    width / 2.0,
                    -height / 2.0,
                    height / 2.0,
                    self.near,
                    self.far,
                )
            }
        }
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
                self.projection = Projection::Orthographic {
                    height: height * factor,
                };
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
        self.set_distance(distance);
    }

    /// Orthographic view straight onto a sketch frame.
    pub fn align_to(&mut self, frame: &ResolvedFrame) {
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
        self.pos = origin + normal * 5.0;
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
        self.projection = Projection::Orthographic { height: 4.0 };
    }

    /// Restores the default perspective view after sketch mode.
    pub fn default_perspective(&mut self) {
        *self = Self::default();
    }

    /// Screen position of a world point inside the widget bounds, `None`
    /// when it falls outside the camera's depth range.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn world_to_screen(&self, world: [f64; 3], bounds: iced::Rectangle) -> Option<iced::Point> {
        let mut camera = self.clone();
        camera.set_aspect(bounds.width, bounds.height);
        let ndc = camera.view_projection_matrix().project_point3(Vec3::new(
            world[0] as f32,
            world[1] as f32,
            world[2] as f32,
        ));
        if !(0.0..=1.0).contains(&ndc.z) {
            return None;
        }
        Some(iced::Point::new(
            f32::midpoint(ndc.x, 1.0).mul_add(bounds.width, bounds.x),
            ((1.0 - ndc.y) / 2.0).mul_add(bounds.height, bounds.y),
        ))
    }

    /// World length one pixel covers at the target's depth.
    #[must_use]
    pub fn world_per_pixel(&self, viewport_height: f32) -> f32 {
        let visible_height = match self.projection {
            Projection::Perspective { fov } => 2.0 * self.distance() * (fov / 2.0).tan(),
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
