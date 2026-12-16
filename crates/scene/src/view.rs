//! Where the eye is and how it projects the scene.
//!
//! The matrices follow glam: the view matrix is `look_to_rh(eye, front, up)`, so the camera
//! looks down its own -Z with +X right and +Y up, and the projection maps depth to 0 at the
//! near plane and 1 at the far plane, then moves the image by the lens shift in clip x and y.
//! `docs/specs/named-views.md` section 5 says what each value means for a render.

use glam::{Mat4, UVec2, Vec2, Vec3};

use crate::depth::OnImage;

/// How the view projects the scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Projection {
    /// `fov` is the vertical field of view.
    Perspective { fov: f32 },
    /// World height of the visible area.
    Orthographic { height: f32 },
}

impl Projection {
    /// From the eye to clip space on a target of `aspect` between `near` and `far`, moved by `lens_shift`.
    #[must_use]
    #[inline]
    pub fn matrix(self, aspect: f32, near: f32, far: f32, lens_shift: Vec2) -> Mat4 {
        let projection = match self {
            Self::Perspective { fov } => Mat4::perspective_rh(fov, aspect, near, far),
            Self::Orthographic { height } => {
                let width = height * aspect;
                Mat4::orthographic_rh(
                    -width / 2.0,
                    width / 2.0,
                    -height / 2.0,
                    height / 2.0,
                    near,
                    far,
                )
            }
        };
        Mat4::from_translation(lens_shift.extend(0.0)) * projection
    }
}

/// The eye of a [`crate::Scene`], without the aspect, which is the renderer's target's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub eye: Vec3,
    /// Unit direction the eye looks in.
    pub front: Vec3,
    /// Unit direction up on screen, at right angles to `front`.
    pub up: Vec3,
    pub projection: Projection,
    pub near: f32,
    pub far: f32,
    /// Offset of the image in clip x and y, so the view center sits in the part of the view
    /// the panels leave free.
    pub lens_shift: Vec2,
}

impl View {
    /// From the world to the eye.
    #[must_use]
    #[inline]
    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_to_rh(self.eye, self.front, self.up)
    }

    /// From the eye to clip space on a target of `aspect`, width over height.
    #[must_use]
    #[inline]
    pub fn projection_matrix(&self, aspect: f32) -> Mat4 {
        self.projection
            .matrix(aspect, self.near, self.far, self.lens_shift)
    }

    #[must_use]
    #[inline]
    pub fn view_projection_matrix(&self, aspect: f32) -> Mat4 {
        self.projection_matrix(aspect) * self.view_matrix()
    }

    /// Where `point` lands on a target of `size` physical pixels, `None` outside the depth range.
    #[must_use]
    pub fn on_image(&self, point: Vec3, size: UVec2) -> Option<OnImage> {
        let size = size.as_vec2();
        let clip = self.view_projection_matrix(size.x / size.y) * point.extend(1.0);
        if clip.w <= 0.0 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        (0.0..=1.0).contains(&ndc.z).then(|| OnImage {
            pixel: Vec2::new(ndc.x + 1.0, 1.0 - ndc.y) / 2.0 * size,
            depth: ndc.z,
        })
    }
}
