use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use modeling_module::persistent_data::BuiltModel;
use uuid::Uuid;

use crate::rich_mesh::{mesh_of, placed_mesh, RichMesh, Run, SourceMesh};

/// How many meshes the cache keeps, the ones used last.
const KEPT: usize = 8;

/// The meshes of the models a project's tabs showed last, so a model shown
/// again is not meshed again, and the meshes of the models they place.
#[derive(Debug, Default)]
pub struct MeshCache(Mutex<Kept>);

#[derive(Debug, Default)]
struct Kept {
    meshes: Vec<Arc<RichMesh>>,
    sources: Sources,
}

/// The meshes of the models the meshes made last place, each meshed once.
#[derive(Debug, Default)]
pub(crate) struct Sources(Vec<Source>);

#[derive(Debug)]
struct Source {
    model: Arc<BuiltModel>,
    mesh: Arc<SourceMesh>,
    /// Per instance the run it added last with where it was placed, reused while it stays there.
    runs: HashMap<Uuid, ([u64; 7], Run)>,
}

impl MeshCache {
    /// The mesh of `model`, meshed unless it is among the meshes used last or was sent with it.
    /// A model placing others moves the meshes of their models into place, each meshed once.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the cache's lock.
    #[must_use]
    pub fn mesh(&self, model: &SharedModel) -> Arc<RichMesh> {
        let mut kept = self
            .0
            .lock()
            .expect("no code panics while holding the mesh cache lock");
        // A model only its own mesh holds can never be shown again.
        kept.meshes.retain(|mesh| {
            mesh.model
                .as_ref()
                .is_some_and(|shown| Arc::strong_count(&shown.0) > 1)
        });
        let found = kept
            .meshes
            .iter()
            .position(|mesh| mesh.model.as_ref() == Some(model))
            .map(|index| kept.meshes.remove(index))
            .or_else(|| {
                // Only the settled flag differs, so the same model keeps its triangles and id.
                let index = kept.meshes.iter().position(|mesh| {
                    mesh.model
                        .as_ref()
                        .is_some_and(|shown| Arc::ptr_eq(&shown.0, &model.0))
                })?;
                Some(Arc::new(RichMesh {
                    model: Some(model.clone()),
                    ..Arc::unwrap_or_clone(kept.meshes.remove(index))
                }))
            });
        let mesh = found.unwrap_or_else(|| {
            let mesh = if model.0.occurrences.is_empty() {
                mesh_of(&model.0)
            } else {
                model
                    .0
                    .derived
                    .get(RichMesh::from_bytes)
                    .unwrap_or_else(|| kept.sources.placed(&model.0))
            };
            Arc::new(RichMesh {
                model: Some(model.clone()),
                ..mesh
            })
        });
        kept.meshes.push(Arc::clone(&mesh));
        if kept.meshes.len() > KEPT {
            kept.meshes.remove(0);
        }
        mesh
    }
}

impl Sources {
    pub(crate) const fn new() -> Self {
        Self(Vec::new())
    }

    /// The mesh of `built`, which places others, made of their meshes moved into place.
    pub(crate) fn placed(&mut self, built: &BuiltModel) -> RichMesh {
        // A source only this holds can never be placed again.
        self.0.retain(|source| Arc::strong_count(&source.model) > 1);
        let mesh = placed_mesh(built, |occurrence, into, first| {
            let start = into.next_run(first);
            let Source { mesh, runs, .. } = self.source(&occurrence.source);
            let bits = occurrence.placement_bits();
            let (at, run) = runs
                .entry(occurrence.id)
                .or_insert_with(|| (bits, mesh.place(occurrence, start)));
            if *at != bits || run.start != start {
                (*at, *run) = (bits, mesh.place(occurrence, start));
            }
            into.add(run, Some(Arc::clone(mesh)));
        });
        let placed: HashSet<(Uuid, *const BuiltModel)> = built
            .occurrences
            .iter()
            .map(|o| (o.id, Arc::as_ptr(&o.source)))
            .collect();
        for Source { model, runs, .. } in &mut self.0 {
            runs.retain(|instance, _| placed.contains(&(*instance, Arc::as_ptr(model))));
        }
        mesh
    }

    fn source(&mut self, model: &Arc<BuiltModel>) -> &mut Source {
        let known = self.0.iter().position(|s| Arc::ptr_eq(&s.model, model));
        let index = known.unwrap_or_else(|| {
            self.0.push(Source {
                model: Arc::clone(model),
                mesh: Arc::new(SourceMesh::of(model)),
                runs: HashMap::new(),
            });
            self.0.len() - 1
        });
        &mut self.0[index]
    }
}

/// A built model compared by identity, so states holding it stay cheap to compare.
#[derive(Debug, Clone)]
pub struct SharedModel(
    pub std::sync::Arc<BuiltModel>,
    /// Whether it is the model of the session on screen, not one standing in while that builds.
    pub bool,
);

impl PartialEq for SharedModel {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0) && self.1 == other.1
    }
}
