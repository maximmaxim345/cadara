//! The drafts other people of a live session have open in the part or assembly
//! (`docs/specs/sessions.md` section 4), as one volume the overlay layer draws. Nothing picks,
//! measures or frames it.

use super::sketch_mode::tessellate_entity;
use super::sketch_overlay::{lifted, resolved_sketch};
use assembly_module::AssemblyModule;
use computegraph::{node, Background};
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use model_mesh::rich_mesh::{GhostMesh, MeshData};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Step, WALKED};
use modeling_module::ModelingModule;
use std::sync::Arc;
use uuid::Uuid;
use viewport::ProjectState;

/// A draft of a part, with the part built up to it, or of an assembly, with the parts it moves.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnDraft {
    /// `None` in an assembly.
    step: Option<Step>,
    model: SharedModel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OthersDraftsNode {
    pub data_uuid: project::DataId,
    pub cache: super::SharedCache,
}

#[node(OthersDraftsNode)]
fn run(&self, project: &ProjectState) -> Vec<DrawnDraft> {
    let drawn = |id: Uuid, step: Option<Step>| {
        let model = self.cache.0.others_tracked(project, self.data_uuid, id)?;
        Some(DrawnDraft {
            step,
            model: SharedModel(model, true),
        })
    };
    if let Some(part) = project.open_data_by_id::<ModelingModule>(self.data_uuid) {
        let steps = part.persistent_part(WALKED).steps();
        let drafts = part.shared_data().drafts.iter();
        let drafts = drafts.filter(|(_, draft)| draft.fits(steps));
        return drafts
            .filter_map(|(id, draft)| drawn(*id, Some(draft.step().clone())))
            .collect();
    }
    let Some(assembly) = project.open_data_by_id::<AssemblyModule>(self.data_uuid) else {
        return Vec::new();
    };
    let drafts = assembly.shared_data().drafts.keys();
    drafts.filter_map(|id| drawn(*id, None)).collect()
}

/// What the drafts of others add and cut and the curves of their sketches, compared by identity.
#[derive(Debug, Clone, Default)]
pub struct OthersGhost(pub Option<Arc<GhostMesh>>);

impl PartialEq for OthersGhost {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Their meshes, apart from those of the user's own models, which must not wait for one or make
/// room for it.
#[derive(Debug, Default)]
struct OthersMeshes(MeshCache);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OthersGhostNode {
    pub cache: super::SharedCache,
}

#[node(OthersGhostNode)]
fn run(&self, drafts: &Vec<DrawnDraft>) -> Background<OthersGhost> {
    let (cache, drafts) = (self.cache.clone(), drafts.clone());
    Background::new(move || {
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let mut edges = Vec::new();
        let mut add = |mesh: &MeshData| {
            let first = u32::try_from(vertices.len()).unwrap_or(u32::MAX);
            vertices.extend_from_slice(&mesh.vertices);
            indices.extend(mesh.indices.iter().map(|i| first + i));
        };
        for draft in &drafts {
            let mesh = cache.0.attached::<OthersMeshes>().0.mesh(&draft.model);
            let Some(step) = &draft.step else {
                add(&mesh.mesh);
                edges.extend(mesh.edges.iter().map(|edge| edge.polyline.clone()));
                edges.extend_from_slice(&mesh.unnamed_edges);
                continue;
            };
            for ghost in mesh.preview.iter().flat_map(|p| [&p.added, &p.removed]) {
                add(&ghost.mesh);
                edges.extend_from_slice(&ghost.edges);
            }
            edges.extend(sketch_curves(&draft.model.0, step));
        }
        let is_empty = indices.is_empty() && edges.is_empty();
        OthersGhost((!is_empty).then(|| {
            Arc::new(GhostMesh {
                mesh: MeshData {
                    vertices,
                    indices,
                    id: Uuid::new_v4(),
                },
                edges,
            })
        }))
    })
}

/// The curves of a sketch being drawn, in the world.
fn sketch_curves(model: &BuiltModel, step: &Step) -> Vec<Vec<glam::Vec3>> {
    let frame = model.sketch_frames.iter();
    let frame = frame.rev().find(|(id, _)| *id == step.id);
    let (Some((_, frame)), ModelingOperation::Sketch(sketch)) = (frame, &step.operation) else {
        return Vec::new();
    };
    let sketch = resolved_sketch(model, step, sketch);
    let curves = sketch.entities.iter();
    let curves = curves.filter_map(|(id, _)| tessellate_entity(&sketch, *id, &[], &[]));
    curves
        .map(|curve| curve.iter().map(|p| lifted(frame, *p)).collect())
        .collect()
}
