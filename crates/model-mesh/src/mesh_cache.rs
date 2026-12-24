use std::sync::{Arc, Mutex, MutexGuard, Weak};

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

/// The meshes of placed models, each meshed once while its model lives, which this doesn't keep.
#[derive(Debug, Default)]
pub(crate) struct Sources(Vec<(Weak<BuiltModel>, Arc<SourceMesh>)>);

impl MeshCache {
    /// A cache keeping at most `bytes` of meshes nothing else holds.
    #[must_use]
    pub fn keeping(bytes: usize) -> Self {
        Self {
            kept: Mutex::default(),
            bytes,
        }
    }

    /// The mesh each placement of `part` copies, read now unless it is here, so the frame first
    /// showing an assembly of it need not. Found again while anything else keeps `part`.
    ///
    /// # Panics
    /// Panics like [`Self::mesh`].
    #[must_use]
    pub fn source(&self, part: &Arc<BuiltModel>) -> Arc<SourceMesh> {
        self.kept().sources.source(part)
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        let mut kept = self
            .kept
            .lock()
            .expect("no code panics while holding the mesh cache lock");
        kept.sources.0.retain(|(part, _)| part.strong_count() > 0);
        kept
    }

    /// The mesh of `model`, meshed unless it is among the meshes used last or a part's was sent with it.
    /// A model placing others moves the meshes of their models into place, each meshed once.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the cache's lock.
    #[must_use]
    pub fn mesh(&self, model: &SharedModel) -> Arc<RichMesh> {
        let mut kept = self.kept();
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
                sources.part(&model.0)
            } else {
                let before: Vec<_> = gone.iter().chain(&*meshes).map(|(m, _)| &**m).collect();
                sources.placed(&model.0, &before)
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

    /// The mesh of `built`, which places others, made of their meshes moved into place, those
    /// that did not move copied from the meshes `before`.
    pub(crate) fn placed(&mut self, built: &BuiltModel, before: &[&RichMesh]) -> RichMesh {
        placed_mesh(built, before, |model| self.source(model))
    }

    /// The mesh of a part on its own, of the source mesh assemblies place when it is here.
    fn part(&self, model: &Arc<BuiltModel>) -> RichMesh {
        let source = self.found(model);
        source.map_or_else(|| mesh_of(model), |source| source.alone(model))
    }

    fn found(&self, model: &Arc<BuiltModel>) -> Option<&Arc<SourceMesh>> {
        // The address of a dead model is not given out again while its weak reference is here.
        let mut sources = self.0.iter();
        let found = sources.find(|(source, _)| source.as_ptr() == Arc::as_ptr(model));
        found.map(|(_, mesh)| mesh)
    }

    fn source(&mut self, model: &Arc<BuiltModel>) -> Arc<SourceMesh> {
        if let Some(mesh) = self.found(model) {
            return Arc::clone(mesh);
        }
        // Its parts' meshes are at hand, while the kernel would read the whole shape at each move inside.
        let mesh = Arc::new(if model.occurrences.is_empty() {
            SourceMesh::of(model)
        } else {
            SourceMesh::placing(model, |placed| self.source(placed))
        });
        self.0.push((Arc::downgrade(model), Arc::clone(&mesh)));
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
