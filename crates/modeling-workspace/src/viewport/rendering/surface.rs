use iced::wgpu;

/// The stage that draws the surface of a [`scene::Scene`], which the overlay layer then draws
/// over. It draws the color of the surface into the target and writes the depth of the visible
/// surface by the convention of [`scene::depth`] into the depth attachment of the pass, which
/// is all the overlay layer reads of the pass.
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
/// - Where the view shows no surface, depth stays at 1. Color stays as loaded unless
///   the view asks for a studio. Even its shadow catcher leaves depth at 1.
/// - A surface computing its depth another way stays within what the overlays allow: tints and
///   the veil of sketch mode draw the same triangles again, and reference images draw triangles
///   that may lie on the surface, all with `LessEqual` and a constant depth bias of -2, two of
///   the smallest steps `Depth32Float` resolves at that depth (together 2^-23 for depths from
///   0.5 to 1). Lines on faces and shown ghosts move toward the eye by the depth of 3 physical
///   pixels at their distance, and strokes such as the model's edges by that of 3 logical
///   pixels. The grid moves away from it by `LINE_DEPTH_OFFSET`, 2.384e-7 of its depth.
///   A surface nearer than the rasterizer's depth of the same triangles by more than that hides
///   tints and lines in speckles. The rasterizer meets it by writing exactly that depth, through
///   the same positions with an `@invariant` clip position.
///
/// Each renderer prepares its resources in an update of its own, which `RenderPipeline` calls
/// by name while the primitive updates. Work needing a separate queue submission, such as
/// native ray queries, runs before this common pass.
pub(super) trait Surface {
    /// Runs the work the draw needs in passes of its own, with the depth texture as scratch. The
    /// main pass clears that texture after, so nothing left in it reaches `draw`.
    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        viewport: iced::Rectangle<u32>,
    );

    /// Draws `layer` into a pass whose depth starts cleared to 1 and whose viewport is set to the
    /// view. The overlay layer draws next in the pass of the model.
    fn draw(&self, render_pass: &mut wgpu::RenderPass<'_>, layer: Layer);
}

/// What a [`Surface`] draws in a pass. The scene's backdrop draws in a pass of its own between
/// the ground and the model.
#[derive(Debug, Clone, Copy)]
pub(super) enum Layer {
    /// The ground and the model, for a scene without a backdrop.
    Whole = 0,
    /// Only what lies behind everything, the studio of a view that asks for one.
    Ground = 1,
    /// Only the model.
    Model = 2,
}
