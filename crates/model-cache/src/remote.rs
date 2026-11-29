//! Builds in a replica of the project held by another instance of the
//! program, such as a Web Worker, while the model built last stands in.
//!
//! Each request carries what changed in the project view since the view sent
//! last, so the replica holds the very view the request was made on. The
//! replica returns every entry it built with the record of what it read,
//! which the page then checks against its own views like a build of its own.

use crate::inputs::Chain;
use crate::reads::Read;
use crate::{Build, Built, Entry, ModelCache, Shown};
use assembly_module::build::{SourceError, WrittenAssembly};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::transfer::{ModelIndex, ReadError, Reader, Writer};
use project::{
    CacheValidator, DataId, ModuleRegistry, ProjectView, ReadChangesError, TrackedProjectView,
    ViewChanges,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Carries build requests to a [`Replica`], whose replies the host hands to [`ModelCache::land`].
pub trait Remote: Send + Sync + std::fmt::Debug {
    /// Sends `request` to the replica, which answers it under the same `id`.
    fn send(&self, id: u64, request: Vec<u8>);
}

#[derive(Debug)]
pub struct Link {
    remote: Arc<dyn Remote>,
    /// The view the replica holds once it read every request sent, `None` for a new replica.
    sent: Mutex<Option<Arc<ProjectView>>>,
    next_id: AtomicU64,
    abandoned: AtomicBool,
}

impl Link {
    pub(crate) fn abandoned(&self) -> bool {
        self.abandoned.load(Ordering::Relaxed)
    }

    fn sent(&self) -> MutexGuard<'_, Option<Arc<ProjectView>>> {
        self.sent
            .lock()
            .expect("no build panics while holding the lock")
    }
}

/// One entry a replica built, with its shapes in the reply's message.
#[derive(Debug, Serialize, Deserialize)]
struct Landed {
    key: (DataId, Build),
    validator: CacheValidator,
    reads: Vec<Read>,
    looped: bool,
    /// The parts and assemblies it placed, whose entries come before it in the reply.
    sources: Vec<DataId>,
    value: Result<WrittenShown, SourceError>,
}

#[derive(Debug, Serialize, Deserialize)]
enum WrittenShown {
    Part(ModelIndex),
    Assembly(WrittenAssembly),
}

/// What [`ModelCache::built_soon`] has for a data.
#[derive(Debug)]
pub enum Soon {
    Built(Result<Arc<BuiltModel>, SourceError>),
    /// The replica builds it, [`ModelCache::land`] takes the result.
    Building,
    /// The replica failed on it, until the data changes.
    Failed,
}

/// Error of [`Replica::serve`].
#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error("The request is cut short.")]
    Short,
    #[error(transparent)]
    Changes(#[from] ReadChangesError),
    #[error("The request is not valid: {0}.")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Write(#[from] occara::shape::OperationError),
}

impl ModelCache {
    /// Builds in a replica `remote` carries requests to, while the model
    /// built last stands in. The first build of a data builds where asked.
    #[must_use]
    pub fn remote(remote: Arc<dyn Remote>) -> Self {
        Self {
            remote: Some(Link {
                remote,
                sent: Mutex::new(None),
                next_id: AtomicU64::new(0),
                abandoned: AtomicBool::new(false),
            }),
            ..Self::default()
        }
    }

    /// Asks the replica to build `key` on `view`, or notes `view` for after the request running.
    pub(crate) fn send(&self, view: &Arc<ProjectView>, key: (DataId, Build)) {
        let mut running = self.running();
        if let Some(run) = running.get_mut(&key) {
            if !Arc::ptr_eq(&run.view, view) {
                run.next = Some(Arc::clone(view));
            }
            return;
        }
        let request = self.dispatch(view, key);
        running.insert(key, crate::background::Running::sent(view, request));
    }

    fn dispatch(&self, view: &Arc<ProjectView>, key: (DataId, Build)) -> u64 {
        let link = self
            .remote
            .as_ref()
            .expect("only a remote cache sends requests");
        let mut sent = link.sent();
        let changes = view.changes_since(sent.as_deref()).to_bytes();
        *sent = Some(Arc::clone(view));
        drop(sent);
        let mut request = Vec::with_capacity(8 + changes.len());
        request.extend_from_slice(&(changes.len() as u64).to_le_bytes());
        request.extend_from_slice(&changes);
        request.extend_from_slice(&serde_json::to_vec(&key).expect("ids serialize to JSON"));
        let id = link.next_id.fetch_add(1, Ordering::Relaxed);
        link.remote.send(id, request);
        id
    }

    /// Takes the replica's reply to request `id`, `None` when the replica
    /// failed on it. A failed replica must be replaced by a new one before
    /// this is called, which then receives every request still waiting.
    /// `false` when no request waits for `id`.
    pub fn land(&self, id: u64, reply: Option<&[u8]>) -> bool {
        let mut running = self.running();
        let key = running
            .iter()
            .find(|(_, run)| run.request() == Some(id))
            .map(|(key, _)| *key);
        let Some((key, run)) = key.and_then(|key| running.remove_entry(&key)) else {
            return false;
        };
        drop(running);
        let (view, next) = run.into_views();
        let landed = reply.is_some_and(|reply| self.insert_reply(&view, key, reply).is_ok());
        if !landed {
            self.fail(&view, key);
        }
        if let Some(next) = next.filter(|next| self.cached(next, key).is_none()) {
            self.send(&next, key);
        }
        self.landed.notify_all();
        true
    }

    /// The model `data` builds to on `view`, asking the replica for it when
    /// none holds. Without a replica it builds here.
    pub fn built_soon(&self, view: &Arc<ProjectView>, data: DataId) -> Soon {
        let key = (data, Build::Built);
        if let Some(found) = self.cached(view, key) {
            return Soon::Built(found.value.map(|shown| Arc::clone(shown.model())));
        }
        if self.remote.as_ref().is_none_or(Link::abandoned) {
            return Soon::Built(self.built(view, data));
        }
        if self
            .failed()
            .get(&key)
            .is_some_and(|failed| failed.holds(key, view))
        {
            return Soon::Failed;
        }
        self.send(view, key);
        Soon::Building
    }

    /// Builds where asked from now on, dropping the requests still waiting, for a replica that never runs.
    pub fn abandon_remote(&self) {
        if let Some(link) = &self.remote {
            link.abandoned.store(true, Ordering::Relaxed);
        }
        self.running().retain(|_, run| run.request().is_none());
        self.landed.notify_all();
    }

    /// Notes the failure of `key` on `view` and sends the requests still waiting to the new replica.
    fn fail(&self, view: &Arc<ProjectView>, key: (DataId, Build)) {
        let (tracked, recorder) = TrackedProjectView::new(Arc::clone(view));
        Read::Data(key.0).repeat(&tracked);
        if key.1 == Build::Shown {
            Read::Session(key.0).repeat(&tracked);
        }
        self.failed()
            .insert(key, crate::background::Failed::new(view, recorder.freeze()));
        if let Some(link) = &self.remote {
            *link.sent() = None;
        }
        let mut running = self.running();
        let waiting: Vec<_> = running
            .iter()
            .filter(|(_, run)| run.request().is_some())
            .map(|(key, run)| (*key, Arc::clone(&run.view)))
            .collect();
        for (key, view) in waiting {
            let request = self.dispatch(&view, key);
            if let Some(run) = running.get_mut(&key) {
                run.resend(request);
            }
        }
    }

    /// Keeps the entries of `reply`, built for `requested` on `view`.
    fn insert_reply(
        &self,
        view: &Arc<ProjectView>,
        requested: (DataId, Build),
        reply: &[u8],
    ) -> Result<(), ReadError> {
        let (reader, landed): (Reader, Vec<Landed>) = Reader::read(reply)?;
        let mut resolved: HashMap<(DataId, Build), Built> = HashMap::new();
        let mut entries = self.lock();
        for landed in landed {
            if let Some((_, own)) = crate::valid(&entries, landed.key, view, &mut HashMap::new()) {
                resolved.insert(landed.key, own);
                continue;
            }
            let value = match landed.value {
                Ok(WrittenShown::Part(model)) => Ok(Shown::Part(Arc::clone(
                    reader.model(model).ok_or(ReadError::Index)?,
                ))),
                Ok(WrittenShown::Assembly(assembly)) => Ok(Shown::Assembly(Arc::new(
                    assembly.read(&reader).ok_or(ReadError::Index)?,
                ))),
                Err(error) => Err(error),
            };
            let sources: Option<Vec<(DataId, Built)>> = landed
                .sources
                .iter()
                .map(|data| Some((*data, resolved.get(&(*data, Build::Built))?.clone())))
                .collect();
            let looped = landed.looped || sources.is_none();
            entries.entry(landed.key).or_default().insert(
                0,
                Entry {
                    view: Arc::clone(view),
                    validator: landed.validator,
                    sources: sources.unwrap_or_default(),
                    reads: landed.reads.into(),
                    looped,
                    value: value.clone(),
                    used: self.clock.fetch_add(1, Ordering::Relaxed),
                },
            );
            resolved.insert(landed.key, value);
        }
        crate::drop_oldest(&mut entries);
        drop(entries);
        if resolved.contains_key(&requested) {
            Ok(())
        } else {
            Err(ReadError::Index)
        }
    }
}

/// A replica of a project that builds what a [`ModelCache::remote`] asks for.
#[derive(Debug)]
pub struct Replica {
    view: Option<Arc<ProjectView>>,
    cache: ModelCache,
}

impl Replica {
    /// A replica holding no view yet, readying each model it builds with `prepare` before sending it.
    #[must_use]
    pub fn new(prepare: fn(&BuiltModel)) -> Self {
        Self {
            view: None,
            cache: ModelCache {
                prepare: Some(prepare),
                ..ModelCache::default()
            },
        }
    }

    /// Applies the changes of `request` and builds what it asks for, the reply for [`ModelCache::land`].
    ///
    /// # Errors
    /// Returns [`ServeError`] when the request is not one [`ModelCache::remote`] sends.
    pub fn serve(&mut self, request: &[u8], reg: &ModuleRegistry) -> Result<Vec<u8>, ServeError> {
        let (length, rest) = request.split_first_chunk::<8>().ok_or(ServeError::Short)?;
        let length = usize::try_from(u64::from_le_bytes(*length)).map_err(|_| ServeError::Short)?;
        let (changes, key) = rest.split_at_checked(length).ok_or(ServeError::Short)?;
        let changes = ViewChanges::from_bytes(changes, reg)?;
        let key: (DataId, Build) = serde_json::from_slice(key)?;
        let view = Arc::new(changes.apply(self.view.take().map(Arc::unwrap_or_clone), reg));
        self.view = Some(Arc::clone(&view));
        self.cache.retain(&view);
        let _ = self.cache.entry(&view, key.0, key.1, &Chain::default());
        let mut writer = Writer::new();
        let mut landed = Vec::new();
        self.collect(key, &view, &mut writer, &mut landed);
        Ok(writer.finish(&landed)?)
    }

    /// Adds the entry at `key` holding on `view` to `landed` after the entries of its sources.
    fn collect(
        &self,
        key: (DataId, Build),
        view: &ProjectView,
        writer: &mut Writer,
        landed: &mut Vec<Landed>,
    ) {
        if landed.iter().any(|l| l.key == key) {
            return;
        }
        let entries = self.cache.lock();
        let Some((index, _)) = crate::valid(&entries, key, view, &mut HashMap::new()) else {
            return;
        };
        let entry = &entries[&key][index];
        let sources: Vec<DataId> = entry.sources.iter().map(|(data, _)| *data).collect();
        let validator = entry.validator.clone();
        let reads = entry.reads.to_vec();
        let looped = entry.looped;
        let value = entry.value.clone();
        drop(entries);
        for source in &sources {
            self.collect((*source, Build::Built), view, writer, landed);
        }
        let value = value.map(|shown| match shown {
            Shown::Part(model) => WrittenShown::Part(writer.model(&model)),
            Shown::Assembly(assembly) => WrittenShown::Assembly(assembly.write(writer)),
        });
        landed.push(Landed {
            key,
            validator,
            reads,
            looped,
            sources,
            value,
        });
    }
}
