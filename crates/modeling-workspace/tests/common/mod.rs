#![allow(dead_code)]

pub mod hand;

use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_workspace::viewport::scene_nodes::{rich_mesh, RichMesh};
use modeling_workspace::viewport::state::SharedModel;
use occara::geom::{Point, Vector};
use occara::shape::{Edge, Shape, Wire};

/// A `size` mm cube with its corner at the origin.
pub fn cube(size: f64) -> Shape {
    let corners =
        [(0.0, 0.0), (size, 0.0), (size, size), (0.0, size)].map(|(x, y)| Point::new(x, y, 0.0));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn occara::shape::AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, size))
        .unwrap()
}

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
