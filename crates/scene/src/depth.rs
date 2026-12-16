//! The depth of the visible surface, which a renderer hands the overlay layer.
//!
//! The overlay layer draws over any renderer the way it draws over the rasterizer, by testing
//! its own geometry against one depth per pixel, with this convention:
//!
//! - Pixels are physical pixels of the renderer's target, rows from the top, columns from the
//!   left, a pixel's center at its index plus one half.
//! - A depth is the z divided by w of [`crate::View::view_projection_matrix`] at the target's
//!   aspect: 0 at the near plane, 1 at the far plane, not reversed. A pixel without surface
//!   holds 1. A nearer surface has a smaller depth, as the rasterizer's `Less` test reads it.
//! - The surface is the first one the eye sees after every plane of [`crate::Scene::clip`]
//!   clipped the world mesh: the triangles picking tests. While a build runs these are the
//!   triangles of the mesh the scene still shows.
//! - A cap, where a plane cuts a solid, and the slab of a sketch's slice lie just behind their
//!   plane, 6 pixels of the plane's depth slope, so overlay lines on the plane draw over them.

/// One depth per pixel of a renderer's target.
#[derive(Debug, Clone, PartialEq)]
pub struct DepthImage {
    width: u32,
    height: u32,
    depths: Vec<f32>,
}

/// Where a world point lands on a renderer's target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OnImage {
    /// In physical pixels from the target's top left corner.
    pub pixel: glam::Vec2,
    /// By the convention of this module.
    pub depth: f32,
}

impl DepthImage {
    /// `depths` row by row from the top.
    ///
    /// # Panics
    /// Panics unless `depths` holds `width * height` values.
    #[must_use]
    pub fn new(width: u32, height: u32, depths: Vec<f32>) -> Self {
        let _ = (width, height, depths);
        todo!()
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The depth of the pixel at column `x` and row `y`, 1 outside the image.
    #[must_use]
    pub fn at(&self, x: u32, y: u32) -> f32 {
        let _ = (x, y);
        todo!()
    }

    /// Whether the visible surface lies in front of `at`, so an overlay there is hidden.
    #[must_use]
    pub fn hides(&self, at: OnImage) -> bool {
        let _ = at;
        todo!()
    }
}
