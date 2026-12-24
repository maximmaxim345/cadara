//! The drafts other people of a live session have open in the part (`docs/specs/sessions.md`
//! section 4), as one volume the overlay layer draws. Nothing picks, measures or frames it.

use super::sketch_mode::tessellate_entity;
use super::sketch_overlay::{lifted, resolved_sketch};
use computegraph::{node, Background};
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use model_mesh::rich_mesh::{GhostMesh, MeshData};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Step, WALKED};
use modeling_module::ModelingModule;
use std::sync::Arc;
use viewport::ProjectState;

/// A draft and the part built up to it.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnDraft {
    step: Step,
    model: SharedModel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OthersDraftsNode {
    pub data_uuid: project::DataId,
    pub cache: super::SharedCache,
}

#[node(OthersDraftsNode)]
fn run(&self, project: &ProjectState) -> Vec<DrawnDraft> {
    let Some(part) = project.open_data_by_id::<ModelingModule>(self.data_uuid) else {
        return Vec::new();
    };
    let steps = part.persistent_part(WALKED).steps();
    let drafts = part.shared_data().drafts.iter();
    let drafts = drafts.filter(|(_, draft)| draft.fits(steps));
    let drawn = drafts.filter_map(|(id, draft)| {
        let model = self.cache.0.others_tracked(project, self.data_uuid, *id)?;
        Some(DrawnDraft {
            step: draft.step().clone(),
            model: SharedModel(model, true),
        })
    });
    drawn.collect()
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
        for draft in &drafts {
            let mesh = cache.0.attached::<OthersMeshes>().0.mesh(&draft.model);
            for ghost in mesh.preview.iter().flat_map(|p| [&p.added, &p.removed]) {
                let first = u32::try_from(vertices.len()).unwrap_or(u32::MAX);
                vertices.extend_from_slice(&ghost.mesh.vertices);
                indices.extend(ghost.mesh.indices.iter().map(|i| first + i));
                edges.extend_from_slice(&ghost.edges);
            }
            edges.extend(sketch_curves(draft));
        }
        let is_empty = indices.is_empty() && edges.is_empty();
        OthersGhost((!is_empty).then(|| {
            Arc::new(GhostMesh {
                mesh: MeshData {
                    vertices,
                    indices,
                    id: uuid::Uuid::new_v4(),
                },
                edges,
            })
        }))
    })
}

/// The curves of a sketch being drawn, in the world.
fn sketch_curves(draft: &DrawnDraft) -> Vec<Vec<glam::Vec3>> {
    let model = &draft.model.0;
    let frame = model.sketch_frames.iter();
    let frame = frame.rev().find(|(id, _)| *id == draft.step.id);
    let (Some((_, frame)), ModelingOperation::Sketch(sketch)) = (frame, &draft.step.operation)
    else {
        return Vec::new();
    };
    let sketch = resolved_sketch(model, &draft.step, sketch);
    let curves = sketch.entities.iter();
    let curves = curves.filter_map(|(id, _)| tessellate_entity(&sketch, *id, &[], &[]));
    curves
        .map(|curve| curve.iter().map(|p| lifted(frame, *p)).collect())
        .collect()
}
