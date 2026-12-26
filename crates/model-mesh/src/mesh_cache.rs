use std::sync::{Arc, Mutex, TryLockError};

use modeling_module::persistent_data::{BuiltModel, Derive};

use crate::rich_mesh::{mesh_of, placed_mesh, RichMesh, SourceMesh};

/// How many meshes the cache keeps, the ones used last.
const KEPT: usize = 8;

/// The bytes a cache keeps by default, since the mesh of an assembly grows with every instance.
const KEPT_BYTES: usize = 256 << 20;

/// The meshes of the models a project's tabs showed last, so a model shown
/// again is not meshed again, and the meshes of the models they place.
#[derive(Debug)]
pub struct MeshCache {
    kept: Mutex<Kept>,
    /// How many bytes of meshes nothing else holds it keeps.
    bytes: usize,
}

impl Default for MeshCache {
    fn default() -> Self {
        Self::keeping(KEPT_BYTES)
    }
}

#[derive(Debug, Default)]
struct Kept {
    /// Each with its [`RichMesh::size`].
    meshes: Vec<(Arc<RichMesh>, usize)>,
    sources: Sources,
}

/// The meshes of the parts the meshes made last place, each meshed once.
#[derive(Debug, Default)]
pub(crate) struct Sources(Vec<(Arc<BuiltModel>, Arc<SourceMesh>)>);

impl MeshCache {
    /// A cache keeping at most `bytes` of meshes nothing else holds.
    #[must_use]
    pub fn keeping(bytes: usize) -> Self {
        Self {
            kept: Mutex::default(),
            bytes,
        }
    }

    /// Drops the meshes of models placing others that nothing else holds. Such a model shown again
    /// moves the meshes of its sources into place again, which the cache keeps. `false` without
    /// waiting while the cache makes a mesh.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the cache's lock.
    #[must_use]
    pub fn drop_placed(&self) -> bool {
        let mut kept = match self.kept.try_lock() {
            Ok(kept) => kept,
            Err(TryLockError::WouldBlock) => return false,
            Err(TryLockError::Poisoned(_)) => {
                panic!("no code panics while holding the mesh cache lock")
            }
        };
        kept.meshes.retain(|(mesh, _)| {
            Arc::strong_count(mesh) > 1
                || mesh
                    .model
                    .as_ref()
                    .is_some_and(|shown| shown.0.occurrences.is_empty())
        });
        true
    }

    /// The mesh of `model`, meshed unless it is among the meshes used last or was sent with it.
    /// A model placing others moves the meshes of their models into place, each meshed once.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the cache's lock.
    #[must_use]
    pub fn mesh(&self, model: &SharedModel) -> Arc<RichMesh> {
        let mut kept = self
            .kept
            .lock()
            .expect("no code panics while holding the mesh cache lock");
        // A model only its own mesh holds can never be shown again.
        let (live, gone): (Vec<_>, Vec<_>) = kept.meshes.drain(..).partition(|(mesh, _)| {
            mesh.model
                .as_ref()
                .is_some_and(|shown| Arc::strong_count(&shown.0) > 1)
        });
        kept.meshes = live;
        let found = kept
            .meshes
            .iter()
            .position(|(mesh, _)| mesh.model.as_ref() == Some(model))
            .map(|index| kept.meshes.remove(index))
            .or_else(|| {
                // Only the settled flag differs, so the same model keeps its triangles and id.
                let index = kept.meshes.iter().position(|(mesh, _)| {
                    mesh.model
                        .as_ref()
                        .is_some_and(|shown| Arc::ptr_eq(&shown.0, &model.0))
                })?;
                let (mesh, size) = kept.meshes.remove(index);
                let mesh = RichMesh {
                    model: Some(model.clone()),
                    index: mesh.index.shared(),
                    ..Arc::unwrap_or_clone(mesh)
                };
                Some((Arc::new(mesh), size))
            });
        let (mesh, size) = found.unwrap_or_else(|| {
            let Kept { meshes, sources } = &mut *kept;
            let mesh = if model.0.occurrences.is_empty() {
                mesh_of(&model.0)
            } else {
                model
                    .0
                    .derived
                    .get(RichMesh::from_bytes)
                    .unwrap_or_else(|| {
                        let before: Vec<_> =
                            gone.iter().chain(&*meshes).map(|(m, _)| &**m).collect();
                        sources.placed(&model.0, &before)
                    })
            };
            let mesh = RichMesh {
                model: Some(model.clone()),
                ..mesh
            };
            let size = mesh.size();
            (Arc::new(mesh), size)
        });
        kept.meshes.push((Arc::clone(&mesh), size));
        if kept.meshes.len() > KEPT {
            kept.meshes.remove(0);
        }
        drop_beyond(&mut kept.meshes, self.bytes);
        mesh
    }
}

/// Drops the meshes only `meshes` holds that were used longest ago until at most `bytes` are left.
/// Dropping one a view still holds would free nothing.
fn drop_beyond(meshes: &mut Vec<(Arc<RichMesh>, usize)>, mut bytes: usize) {
    for index in (0..meshes.len()).rev() {
        let (mesh, size) = &meshes[index];
        if Arc::strong_count(mesh) > 1 {
            continue;
        }
        if let Some(left) = bytes.checked_sub(*size) {
            bytes = left;
        } else {
            bytes = 0;
            meshes.remove(index);
        }
    }
}

impl Sources {
    pub(crate) const fn new() -> Self {
        Self(Vec::new())
    }

    /// The mesh of `built`, which places others, made of the meshes of the parts it holds at any
    /// depth, moved into place, those that did not move copied from the meshes `before`.
    pub(crate) fn placed(&mut self, built: &BuiltModel, before: &[&RichMesh]) -> RichMesh {
        // A source only this holds can never be placed again.
        self.0.retain(|(source, _)| Arc::strong_count(source) > 1);
        placed_mesh(built, before, |model| self.source(model))
    }

    fn source(&mut self, model: &Arc<BuiltModel>) -> Arc<SourceMesh> {
        if let Some((_, mesh)) = self.0.iter().find(|(m, _)| Arc::ptr_eq(m, model)) {
            return Arc::clone(mesh);
        }
        let mesh = Arc::new(SourceMesh::of(model));
        self.0.push((Arc::clone(model), Arc::clone(&mesh)));
        mesh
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
