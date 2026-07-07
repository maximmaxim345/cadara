use glam::{Mat4, Vec3};
use modeling_module::operation::sketch::ResolvedFrame;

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
    pub projection: Projection,
    pub aspect: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            pos: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            projection: Projection::Perspective {
                fov: 60.0_f32.to_radians(),
            },
            aspect: 1.0,
            near: 0.1,
            far: 1000.0,
        }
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
        Vec3::new(cy * cp, sp, sy * cp).normalize()
    }

    #[must_use]
    pub fn right(&self) -> Vec3 {
        self.front().cross(Vec3::Y).normalize()
    }

    #[must_use]
    pub fn up(&self) -> Vec3 {
        self.front().cross(self.right()).normalize()
    }

    #[must_use]
    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_to_rh(self.pos, self.front(), Vec3::Y)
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

    pub fn move_forward(&mut self, distance: f32) {
        match &mut self.projection {
            Projection::Perspective { .. } => self.pos += self.front() * distance,
            // Zooming in orthographic mode shrinks the visible area instead.
            Projection::Orthographic { height } => {
                *height *= distance.mul_add(-0.1, 1.0);
            }
        }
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
        // Derive yaw/pitch so the camera faces along -normal.
        let front = -normal;
        self.pitch = front
            .y
            .asin()
            .clamp(-89.0_f32.to_radians(), 89.0_f32.to_radians());
        self.yaw = if front.x.abs() < 1e-6 && front.z.abs() < 1e-6 {
            // Straight up/down: any yaw works, keep a stable default.
            -std::f32::consts::FRAC_PI_2
        } else {
            front.z.atan2(front.x)
        };
        self.projection = Projection::Orthographic { height: 4.0 };
    }

    /// Restores the default perspective view after sketch mode.
    pub fn default_perspective(&mut self) {
        *self = Self::default();
    }

    pub fn pan(&mut self, x: f32, y: f32) {
        self.pos += self.right() * x + self.up() * y;
    }

    pub fn rotate(&mut self, yaw_delta: f32, pitch_delta: f32) {
        self.yaw += yaw_delta;
        self.pitch += pitch_delta;
        self.pitch = self
            .pitch
            .clamp(-89.0_f32.to_radians(), 89.0_f32.to_radians());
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
