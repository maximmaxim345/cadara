//! The reference images the view draws, with their image files.

use computegraph::node;
use model_mesh::mesh_cache::SharedModel;
use project::{Attachment, AttachmentId};
use std::sync::Arc;
use viewport::ProjectState;

pub use super::overlay_layer::decodable;
#[cfg(all(debug_driver, not(target_arch = "wasm32")))]
pub use super::overlay_layer::hold_decoding;
#[cfg(debug_driver)]
pub use super::overlay_layer::image_decoding;
#[cfg(not(target_arch = "wasm32"))]
pub use super::overlay_layer::{KeptImage, KeptImages};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImageDrawData {
    /// Visible reference images in step order, so later ones draw over earlier ones.
    pub images: Vec<ImageQuad>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImageQuad {
    pub image: AttachmentId,
    /// The image file, `None` when the project lacks it.
    pub file: Option<ImageFile>,
    /// World corners in texture order: bottom left, bottom right, top right, top left.
    pub corners: [glam::Vec3; 4],
    pub opacity: f32,
}

/// An image file of the project, equal only to the same shared attachment.
#[derive(Debug, Clone)]
pub struct ImageFile(pub Arc<Attachment>);

impl PartialEq for ImageFile {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReferenceImagesNode {
    pub data_uuid: project::DataId,
}

#[node(ReferenceImagesNode)]
fn run(&self, project: &ProjectState, model: &SharedModel) -> ImageDrawData {
    let Some(data_view) =
        project.open_data_by_id::<modeling_module::ModelingModule>(self.data_uuid)
    else {
        return ImageDrawData::default();
    };
    let hidden = data_view
        .session_data()
        .hidden_steps(data_view.persistent().steps());
    #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
    let images = model
        .0
        .images
        .iter()
        .filter(|(step, _)| !hidden.contains(step))
        .map(|(_, placed)| ImageQuad {
            image: placed.image,
            file: project.attachment(placed.image).cloned().map(ImageFile),
            corners: placed
                .corners
                .map(|c| glam::Vec3::new(c.x as f32, c.y as f32, c.z as f32)),
            opacity: placed.opacity as f32,
        })
        .collect();
    ImageDrawData { images }
}
