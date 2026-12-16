//! Builds one geometry at a time away from the render thread. A frame that
//! finds an obsolete reply discards it and sends only the latest geometry.

use std::sync::Arc;

use scene::Geometry;
use uuid::Uuid;

use super::bvh::{Bvh, Forest, MeshCache};
use super::geometry::sources;

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(not(target_arch = "wasm32"))]
use native::{Failure, Worker};
#[cfg(target_arch = "wasm32")]
use web::{Failure, Worker};

/// Only a native build still in flight can outlive the traced view.
#[derive(Debug, Default)]
pub(in crate::viewport::rendering) struct Pending {
    #[cfg(not(target_arch = "wasm32"))]
    job: Option<(Uuid, std::sync::Weak<Worker>)>,
}

impl Pending {
    pub(super) fn resume(self) -> Builder {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((id, worker)) = self.job {
            if let Some(worker) = worker.upgrade() {
                return Builder {
                    worker: Some(worker),
                    pending: Some(id),
                    fallback: None,
                };
            }
        }
        Builder::default()
    }
}

#[derive(Debug, Default)]
pub(super) struct Builder {
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<Arc<Worker>>,
    #[cfg(target_arch = "wasm32")]
    worker: Option<Worker>,
    pending: Option<Uuid>,
    fallback: Option<MeshCache>,
}

impl Builder {
    pub(super) fn suspend(&self) -> Pending {
        Pending {
            #[cfg(not(target_arch = "wasm32"))]
            job: self.pending.zip(self.worker.as_ref().map(Arc::downgrade)),
        }
    }

    pub(super) fn build(&mut self, geometry: &Arc<Geometry>) -> Option<Forest> {
        if self.fallback.is_none() {
            let error = match self.poll(geometry) {
                Ok(result) => return result,
                Err(error) => error,
            };
            log::warn!("Building ray tracing acceleration structures locally after a worker failure: {error:?}");
            self.worker = None;
            self.pending = None;
        }
        Some(self.fallback.get_or_insert_default().build(geometry))
    }

    fn poll(&mut self, geometry: &Arc<Geometry>) -> Result<Option<Forest>, Failure> {
        let worker = match &mut self.worker {
            Some(worker) => worker,
            None => self.worker.insert(Worker::new()?),
        };
        if let Some(pending) = self.pending {
            let Some(forest) = worker.receive()? else {
                return Ok(None);
            };
            self.pending = None;
            if pending == geometry.id() {
                return Ok(Some(forest));
            }
        }
        worker.send(geometry)?;
        self.pending = Some(geometry.id());
        Ok(None)
    }
}

impl MeshCache {
    fn build(&mut self, geometry: &Geometry) -> Forest {
        let (meshes, instances) = sources(geometry);
        let ids: Vec<_> = meshes.iter().map(|mesh| mesh.id).collect();
        self.assemble(&ids, &instances, |i| {
            Bvh::build(meshes[i].positions, &meshes[i].indices)
        })
    }
}
