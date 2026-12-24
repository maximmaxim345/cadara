#![allow(dead_code)]

#[cfg(not(target_arch = "wasm32"))]
pub mod gpu;
pub mod hand;

use model_mesh::mesh_cache::SharedModel;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_workspace::viewport::scene_nodes::{rich_mesh, RichMesh};

/// The mesh of the settled `model`, made from it like the meshing node makes it.
pub fn drawn(model: BuiltModel) -> std::sync::Arc<RichMesh> {
    let model = SharedModel(std::sync::Arc::new(model), true);
    std::sync::Arc::new(RichMesh {
        model: Some(model.clone()),
        ..rich_mesh(&model.0)
    })
}

/// The model `mesh` was made from, or an empty settled one.
pub fn shown(mesh: &RichMesh) -> SharedModel {
    mesh.model.clone().unwrap_or_else(|| {
        drawn(PersistentData::default().build())
            .model
            .clone()
            .expect("drawn attaches its model")
    })
}
