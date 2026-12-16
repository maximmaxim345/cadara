//! The depth of the visible surface, which a renderer hands the overlay layer.
//!
//! The overlay layer draws over any renderer the way it draws over the rasterizer, by testing
//! its own geometry against one depth per pixel, with this convention:
//!
//! - Pixels are physical pixels of the view, rows from its top, columns from its left, a
//!   pixel's center at its index plus one half. Where the view is a rectangle inside a larger
//!   target, as in the modeling view, pixel (0, 0) is that rectangle's top left corner.
//! - A depth is the z divided by w of [`crate::View::view_projection_matrix`] at the view's
//!   aspect: 0 at the near plane, 1 at the far plane, not reversed. A pixel without surface
//!   holds 1. A nearer surface has a smaller depth, as the rasterizer's `Less` test reads it.
//! - The surface is the first one the eye sees after every plane of [`crate::Scene::clip`]
//!   clipped the world mesh: the triangles picking tests. While a build runs these are the
//!   triangles of the mesh the scene still shows.
//! - A cap, where a plane cuts a solid and the eye looks into it, and the slab of a sketch's
//!   slice lie just behind their plane, so overlay lines on the plane draw over them: at the
//!   plane's depth plus 6 times its slope, the change of the plane's depth per pixel summed over
//!   x and y (`fwidth`), but never behind the first kept surface behind the cap less
//!   2 * 2.384e-7 of that surface's depth.
//! - The overlays test this depth with little slack: face tints draw the same triangles again
//!   with a depth bias of two of the smallest steps the depth format resolves there, so a depth
//!   nearer than the rasterized depth of those triangles by more hides them in speckles. The
//!   `Surface` docs of `modeling-workspace` give the slack of each overlay.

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
        assert_eq!(
            depths.len(),
            width as usize * height as usize,
            "a depth image holds one depth per pixel"
        );
        Self {
            width,
            height,
            depths,
        }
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
        if x < self.width && y < self.height {
            self.depths[y as usize * self.width as usize + x as usize]
        } else {
            1.0
        }
    }

    /// Whether the visible surface hides `at`: an overlay shows where its depth is less than the
    /// image's, as the rasterizer's `Less` test passes it.
    #[must_use]
    pub fn hides(&self, at: OnImage) -> bool {
        let pixel = at.pixel.floor();
        if pixel.min_element() < 0.0 {
            return at.depth >= 1.0;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a pixel index, not below 0"
        )]
        let [x, y] = pixel.to_array().map(|v| v as u32);
        at.depth >= self.at(x, y)
    }
}
