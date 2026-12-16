use iced::wgpu;

/// Where a frame draws: the view's bounds in logical pixels and the target's size in physical pixels.
#[derive(Debug, Clone, Copy)]
pub(super) struct Frame {
    pub(super) bounds: iced::Rectangle,
    pub(super) target_size: iced::Size<u32>,
    pub(super) scale_factor: f32,
}

impl Frame {
    /// Width over height of the view.
    pub(super) fn aspect(&self) -> f32 {
        self.bounds.width / self.bounds.height
    }

    /// The view in physical pixels of the target.
    pub(super) fn viewport(&self) -> iced::Rectangle<u32> {
        (self.bounds * self.scale_factor).snap().unwrap_or_default()
    }
}

/// The stage that draws the surface of a [`scene::Scene`], which the overlay layer then draws
/// over. It draws the color of the surface into the target and writes the depth of the visible
/// surface by the convention of [`scene::depth`] into the depth attachment of the pass, which
/// is all the overlay layer reads of it.
///
/// # The pass
///
/// - The color target has the format `RenderPipeline::new` is given, the one iced draws in,
///   and holds what iced drew under the view. The depth attachment is `Depth32Float`, and both
///   have a single sample.
/// - The view is the rectangle `Frame::viewport` of the target, set as the viewport of the pass
///   (iced's clip bounds, equal to `Frame::viewport` while the view is unclipped). Pixel (0, 0)
///   of [`scene::depth`] is its top left corner, so an image of the view's size lands at the
///   viewport's offset in the target.
/// - Where the view shows no surface, the surface leaves the color as loaded and the depth at 1.
/// - A surface computing its depth another way stays within what the overlays allow: tints and
///   the veil of sketch mode draw the same triangles again, and shown ghosts and reference
///   images draw triangles that may lie on the surface, all with `LessEqual` and a constant
///   depth bias of -2, two of the smallest steps `Depth32Float` resolves at that depth
///   (together 2^-23 for depths from 0.5 to 1). Lines on faces move toward the eye by
///   `LINE_DEPTH_OFFSET`, 2.384e-7 of their depth, and strokes such as the model's edges by the
///   depth of 3 pixels at their distance. A surface nearer than the rasterizer's depth of the
///   same triangles by more than that hides tints and lines in speckles. The rasterizer meets
///   it by writing exactly that depth, through the same positions with an `@invariant` clip
///   position.
///
/// There is no hook yet for work off the drawing thread or for refining over several frames:
/// `update` runs while the frame is prepared on the drawing thread, and the frame shows what
/// `draw` draws.
pub(super) trait Surface {
    /// Takes the scene of the next frame.
    fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &scene::Scene,
        frame: &Frame,
    );

    /// Runs the work the draw needs in passes of its own, with the depth texture as scratch. The
    /// main pass clears that texture after, so nothing left in it reaches `draw`.
    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        viewport: iced::Rectangle<u32>,
    );

    /// Draws into the pass the overlay layer draws in next, whose depth starts cleared to 1 and
    /// whose viewport is set to the view.
    fn draw(&self, render_pass: &mut wgpu::RenderPass<'_>);
}
