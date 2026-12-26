use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError, Weak};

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

/// The meshes of placed parts, which this doesn't keep, each found again while its model lives
/// and it fits in the cache.
#[derive(Debug, Default)]
pub(crate) struct Sources {
    meshes: Vec<Source>,
    /// How often one was asked for.
    clock: u64,
    /// The clock when the last mesh was begun. What was used since goes into the next one too.
    begun: u64,
}

#[derive(Debug)]
struct Source {
    model: Weak<BuiltModel>,
    mesh: Arc<SourceMesh>,
    /// The clock when it was asked for last.
    used: u64,
}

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
    /// showing an assembly of it need not. Found again while anything else keeps `part` and it fits.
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
        let sources = &mut kept.sources.meshes;
        sources.retain(|source| source.model.strong_count() > 0);
        kept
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
            sources.begun = sources.clock;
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
        // They would hold on to source meshes the bound may drop.
        drop(gone);
        kept.meshes.push((Arc::clone(&mesh), size));
        if kept.meshes.len() > KEPT {
            kept.meshes.remove(0);
        }
        kept.drop_beyond(self.bytes);
        mesh
    }
}

impl Kept {
    /// Drops the meshes only this holds that were used longest ago until at most `bytes` are left,
    /// each counted with the source meshes no other holds, then the source meshes in no mesh.
    /// Dropping one a view still holds would free nothing.
    fn drop_beyond(&mut self, mut bytes: usize) {
        let placed = |mesh: &RichMesh| -> HashMap<uuid::Uuid, usize> {
            let parts = mesh.pieces.iter().flat_map(|piece| &piece.parts);
            let sources = parts.filter_map(|part| part.mesh.as_ref());
            sources.map(|source| (source.id(), source.size())).collect()
        };
        let shown = |mesh: &Arc<RichMesh>| Arc::strong_count(mesh) > 1;
        let mut counted: HashSet<uuid::Uuid> = (self.meshes.iter())
            .filter(|(mesh, _)| shown(mesh))
            .flat_map(|(mesh, _)| placed(mesh).into_keys())
            .collect();
        for index in (0..self.meshes.len()).rev() {
            let (mesh, size) = &self.meshes[index];
            if shown(mesh) {
                continue;
            }
            let mut sources = placed(mesh);
            sources.retain(|source, _| !counted.contains(source));
            if let Some(left) = bytes.checked_sub(size + sources.values().sum::<usize>()) {
                bytes = left;
                counted.extend(sources.into_keys());
            } else {
                bytes = 0;
                self.meshes.remove(index);
            }
        }
        self.sources.drop_beyond(bytes);
    }
}

impl Sources {
    pub(crate) const fn new() -> Self {
        Self {
            meshes: Vec::new(),
            clock: 0,
            begun: 0,
        }
    }

    /// The mesh of `built`, which places others, made of the meshes of the parts it holds at any
    /// depth, moved into place, those that did not move copied from the meshes `before`.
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
        let mut sources = self.meshes.iter();
        let found = sources.find(|source| source.model.as_ptr() == Arc::as_ptr(model));
        found.map(|source| &source.mesh)
    }

    /// Drops the meshes nothing else holds beyond `bytes`, those used longest ago first, but none the
    /// last mesh was made of, since a drag inside a placed assembly needs them again at each step.
    fn drop_beyond(&mut self, mut bytes: usize) {
        self.meshes
            .sort_unstable_by_key(|source| Reverse(source.used));
        let begun = self.begun;
        self.meshes.retain(|source| {
            if source.used > begun || Arc::strong_count(&source.mesh) > 1 {
                return true;
            }
            let left = bytes.checked_sub(source.mesh.size());
            bytes = left.unwrap_or(0);
            left.is_some()
        });
    }

    fn source(&mut self, model: &Arc<BuiltModel>) -> Arc<SourceMesh> {
        self.clock += 1;
        let used = self.clock;
        let mut sources = self.meshes.iter_mut();
        // The address of a dead model is not given out again while its weak reference is here.
        if let Some(found) = sources.find(|source| source.model.as_ptr() == Arc::as_ptr(model)) {
            found.used = used;
            return Arc::clone(&found.mesh);
        }
        let mesh = Arc::new(SourceMesh::of(model));
        self.meshes.push(Source {
            model: Arc::downgrade(model),
            mesh: Arc::clone(&mesh),
            used,
        });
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
