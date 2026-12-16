//! What the overlay layer draws over the surface of a frame, and all it reads to draw it.
//!
//! The surface renderer draws the [`scene::Scene`] of a frame. The overlay layer then draws
//! over it in the same pass, testing against the depth the surface renderer wrote by the
//! convention of [`scene::depth`]. Of the scene it reads the [`scene::View`] and the
//! [`scene::Clip`] (an [`OverlayInput`]), and nothing of the renderer that drew the surface,
//! so a second surface renderer slots in without changing an overlay. It shares code, not
//! state, with the surface stage: the camera and section uniforms and the shader prelude both
//! stages compile (`viewport/shader.wgsl`), so a change there reaches both.
//!
//! The camera uniform, the stroke depths and the culling of cut edges read the view. What a
//! [`scene::View`] leaves out comes from the camera of the view state it is made from, in
//! [`OverlayContent::state`]: the orbit target, which sets how large a pixel is for the grid,
//! the sketch and idle strokes, the camera's right vector, which handles and snap markers face,
//! and its yaw, pitch and roll, which turn the view cube.

use std::sync::Arc;

use model_mesh::rich_mesh::RichMesh;

use super::reference_images::ImageDrawData;
use super::sketch_overlay::SketchDrawData;
use super::state::ModelingViewportState;

/// What draws over the surface: highlights, edges, the sketch, handles, ghosts and the rest,
/// made from the view state and the mesh picking tests.
#[derive(Debug, Clone)]
pub struct OverlayContent {
    pub state: ModelingViewportState,
    /// The mesh picking tests, the world mesh of the scene, whose edges draw over the surface.
    pub mesh: Arc<RichMesh>,
    /// The model before a previewed draft whose edges its field picks, for their highlights.
    pub before_draft: Option<Arc<RichMesh>>,
    pub sketch: SketchDrawData,
    pub images: ImageDrawData,
}

/// Everything the overlay layer draws from, besides the depth of the surface.
#[derive(Debug, Clone, Copy)]
pub struct OverlayInput<'a> {
    pub view: &'a scene::View,
    /// The planes that cut the scene, which cut the overlays on the model too.
    pub clip: &'a scene::Clip,
    pub content: &'a OverlayContent,
}

impl<'a> OverlayInput<'a> {
    /// The view and planes of `scene` with `content`.
    #[must_use]
    pub const fn of(scene: &'a scene::Scene, content: &'a OverlayContent) -> Self {
        Self {
            view: &scene.view,
            clip: &scene.clip,
            content,
        }
    }
}
