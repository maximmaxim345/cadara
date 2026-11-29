use std::sync::{Arc, Mutex};

use super::rich_mesh::{mesh_of, RichMesh};
use super::state::SharedModel;

/// How many meshes the cache keeps, the ones used last.
const KEPT: usize = 8;

/// The meshes of the models a project's tabs showed last, so a model shown
/// again is not meshed again.
#[derive(Debug, Default)]
pub struct MeshCache(Mutex<Vec<Arc<RichMesh>>>);

impl MeshCache {
    /// The mesh of `model`, meshed unless it is among the meshes used last or was sent with it.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the cache's lock.
    #[must_use]
    pub fn mesh(&self, model: &SharedModel) -> Arc<RichMesh> {
        let mut meshes = self
            .0
            .lock()
            .expect("no code panics while holding the mesh cache lock");
        // A model only its own mesh holds can never be shown again.
        meshes.retain(|mesh| {
            mesh.model
                .as_ref()
                .is_some_and(|shown| Arc::strong_count(&shown.0) > 1)
        });
        let kept = meshes
            .iter()
            .position(|mesh| mesh.model.as_ref() == Some(model))
            .map(|index| meshes.remove(index));
        let mesh = kept.unwrap_or_else(|| {
            Arc::new(RichMesh {
                model: Some(model.clone()),
                ..mesh_of(&model.0)
            })
        });
        meshes.push(Arc::clone(&mesh));
        if meshes.len() > KEPT {
            meshes.remove(0);
        }
        mesh
    }
}
