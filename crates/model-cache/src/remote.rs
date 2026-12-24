//! Builds in a replica of the project held by another instance of the
//! program, such as a Web Worker, while the model built last stands in.
//!
//! Each request carries what changed in the project view since the view sent
//! last, so the replica holds the very view the request was made on. The
//! replica returns every entry it built with the record of what it read,
//! which the page then checks against its own views like a build of its own.

use crate::background::{Failed, Running};
use crate::copies::Size;
use crate::inputs::{Chain, OuterRead};
use crate::reads::Read;
use crate::PartStep;
use crate::{Build, Built, Entry, Kinds, ModelCache, Shown};
use assembly_module::build::SourceError;
use modeling_module::expression::ParameterOverrides;
use modeling_module::inputs::Halt;
use modeling_module::operation::import::{self, Outline, Replacement, Revision};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::step_error::{ImportError, WalkError};
use modeling_module::transfer::{ModelIndex, ReadError, Reader, Writer};
use occara::step::ReadWatch;
use project::{
    Attachment, CacheValidator, DataId, ModuleRegistry, ProjectView, ReadChangesError, ViewChanges,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use uuid::Uuid;

/// Carries build requests to a [`Replica`], whose replies the host hands to [`ModelCache::land`].
pub trait Remote: Send + Sync + std::fmt::Debug {
    /// Sends `request` to the replica, which answers it under the same `id`.
    fn send(&self, id: u64, request: Vec<u8>);

    /// Sends `file` to the replica for [`Replica::read`], which answers it under the same `id`.
    fn read(&self, id: u64, file: &[u8]);

    /// Drops the file of request `id`, unless the replica started on it.
    fn drop_read(&self, id: u64);

    /// Sends `request` to the replica for [`Replica::compare`], which answers it under the same `id`.
    fn compare(&self, id: u64, request: Vec<u8>);

    /// Ends the replica, dropping the requests it holds, and starts a new one for the requests sent from now on.
    fn restart(&self);

    /// Whether the first build of a data runs in the replica too, with an empty model standing in.
    fn first_away(&self) -> bool {
        false
    }
}

#[derive(Debug)]
pub struct Link {
    remote: Arc<dyn Remote>,
    /// The view the replica holds once it read every request sent, `None` for a new replica.
    sent: Mutex<Option<Arc<ProjectView>>>,
    next_id: AtomicU64,
    abandoned: AtomicBool,
    /// The files the replica reads ahead of the steps importing them or compares, by request.
    reads: Mutex<BTreeMap<u64, FileRead>>,
}

#[derive(Debug)]
struct FileRead {
    file: Arc<Attachment>,
    /// The imports the file is compared with, on their view, `None` for a file only read.
    compared: Option<(Arc<ProjectView>, Vec<Replacement>)>,
    state: ReadState,
}

/// How far the replica got with a file of [`ModelCache::read_file`] or [`ModelCache::compare_file`].
#[derive(Debug, Clone, PartialEq)]
pub enum ReadState {
    /// The percent of the file it read.
    Running(u8),
    /// What the file holds, or why no step can import it.
    Read(Result<Outline, ImportError>),
    /// What the file changes of each import it was compared with, or why they can't be compared.
    Compared(Vec<Result<Revision, ImportError>>),
    /// The replica ended on it, such as out of memory.
    Failed,
    /// No replica runs any more, so the file is read where it is asked for.
    Abandoned,
}

impl Link {
    pub(crate) fn abandoned(&self) -> bool {
        self.abandoned.load(Ordering::Relaxed)
    }

    pub(crate) fn first_away(&self) -> bool {
        self.remote.first_away()
    }

    fn reads(&self) -> MutexGuard<'_, BTreeMap<u64, FileRead>> {
        self.reads
            .lock()
            .expect("no read panics while holding the lock")
    }

    /// The read the replica serves before any request sent after it.
    fn first_read(&self) -> Option<u64> {
        self.reads()
            .iter()
            .find(|(_, read)| matches!(read.state, ReadState::Running(_)))
            .map(|(id, _)| *id)
    }

    fn sent(&self) -> MutexGuard<'_, Option<Arc<ProjectView>>> {
        self.sent
            .lock()
            .expect("no build panics while holding the lock")
    }

    /// What brings the replica to `view`, headed by its length, which counts as sent.
    fn changes_to(&self, view: &Arc<ProjectView>) -> Vec<u8> {
        let mut sent = self.sent();
        let changes = view.changes_since(sent.as_deref()).to_bytes();
        *sent = Some(Arc::clone(view));
        drop(sent);
        headed(&changes)
    }

    /// Sends the file of `read` to the replica as request `id`.
    fn send_file(&self, id: u64, read: &FileRead) {
        let Some((view, replacements)) = &read.compared else {
            self.remote.read(id, &read.file);
            return;
        };
        let mut request = self.changes_to(view);
        let replacements =
            serde_json::to_vec(replacements).expect("imports and parts serialize to JSON");
        request.extend_from_slice(&headed(&replacements));
        request.extend_from_slice(&read.file);
        self.remote.compare(id, request);
    }
}

/// One entry a replica built, with its shapes in the reply's message.
#[derive(Debug, Serialize, Deserialize)]
struct Landed {
    key: (DataId, Build),
    validator: CacheValidator,
    reads: Vec<Read>,
    outer: Option<OuterRead>,
    looped: bool,
    /// Where its model sits in the reply.
    model: Option<ModelIndex>,
    /// The builds of the parts and assemblies it placed, whose entries come before it in the reply.
    sources: Vec<(DataId, Build)>,
    /// The steps its walk left out, which what it read does not say.
    left_out: Vec<(Uuid, Halt)>,
    /// What [`crate::Kind::write`] of the data's kind wrote.
    value: Result<serde_json::Value, SourceError>,
}

/// The steps the walk of `built` left out after a stop or a crash.
fn left_out(built: &Built) -> Vec<(Uuid, Halt)> {
    let errors = built.iter().flat_map(|shown| &shown.model().errors);
    errors
        .filter_map(|error| match error.error {
            WalkError::Halted(halt) => Some((error.step, halt)),
            _ => None,
        })
        .collect()
}

/// What [`ModelCache::built_soon`] and [`ModelCache::shown_soon`] have for a data.
#[derive(Debug)]
pub enum Soon<T = Arc<BuiltModel>> {
    Built(Result<T, SourceError>),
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
    pub fn remote(kinds: Kinds, remote: Arc<dyn Remote>) -> Self {
        Self {
            remote: Some(Link {
                remote,
                sent: Mutex::new(None),
                next_id: AtomicU64::new(0),
                abandoned: AtomicBool::new(false),
                reads: Mutex::default(),
            }),
            ..Self::new(kinds)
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
        let mut request = link.changes_to(view);
        let halts: Vec<(PartStep, Halt)> = self.halts().iter().map(|(s, h)| (*s, *h)).collect();
        request.extend_from_slice(
            &serde_json::to_vec(&(key, halts)).expect("ids and halts serialize to JSON"),
        );
        let id = link.next_id.fetch_add(1, Ordering::Relaxed);
        link.remote.send(id, request);
        id
    }

    /// Has the replica read `file` ahead of the steps importing it, so its next build finds it read.
    /// The request to ask [`Self::read_state`] for, `None` without a replica.
    pub fn read_file(&self, file: Arc<Attachment>) -> Option<u64> {
        self.start_file(file, None)
    }

    /// Has the replica compare the imports of `replacements` on `view` with `file`, reading the file
    /// when it wasn't the one read last. The request like that of [`Self::read_file`].
    pub fn compare_file(
        &self,
        view: Arc<ProjectView>,
        replacements: Vec<Replacement>,
        file: Arc<Attachment>,
    ) -> Option<u64> {
        self.start_file(file, Some((view, replacements)))
    }

    fn start_file(
        &self,
        file: Arc<Attachment>,
        compared: Option<(Arc<ProjectView>, Vec<Replacement>)>,
    ) -> Option<u64> {
        let link = self.remote.as_ref().filter(|link| !link.abandoned())?;
        let id = link.next_id.fetch_add(1, Ordering::Relaxed);
        let read = FileRead {
            file,
            compared,
            state: ReadState::Running(0),
        };
        let mut reads = link.reads();
        let read = reads.entry(id).or_insert(read);
        link.send_file(id, read);
        drop(reads);
        Some(id)
    }

    #[must_use]
    pub fn read_state(&self, id: u64) -> Option<ReadState> {
        Some(self.remote.as_ref()?.reads().get(&id)?.state.clone())
    }

    /// Notes that the replica read `percent` of the file of request `id`.
    pub fn reading(&self, id: u64, percent: u8) {
        self.set_read(id, ReadState::Running(percent));
    }

    /// Drops the read of request `id`, ending a replica that reads it.
    pub fn end_read(&self, id: u64) {
        let Some(link) = &self.remote else {
            return;
        };
        let served = self.served_request() == Some(id);
        let ended = link.reads().remove(&id);
        if !ended.is_some_and(|read| matches!(read.state, ReadState::Running(_))) {
            return;
        }
        if served {
            link.remote.restart();
            self.resend_waiting();
        } else {
            link.remote.drop_read(id);
        }
    }

    /// The state `reply` brings the file of request `id` to, `None` when none is worked on for it.
    fn landed_file(&self, id: u64, reply: Option<&[u8]>) -> Option<ReadState> {
        let reads = self.remote.as_ref()?.reads();
        let read = reads
            .get(&id)
            .filter(|read| matches!(read.state, ReadState::Running(_)))?;
        let compared = read.compared.is_some();
        drop(reads);
        let landed = reply.and_then(|reply| {
            if compared {
                serde_json::from_slice(reply).map(ReadState::Compared).ok()
            } else {
                serde_json::from_slice(reply).map(ReadState::Read).ok()
            }
        });
        Some(landed.unwrap_or(ReadState::Failed))
    }

    /// Notes `state` for the read of request `id` while it runs.
    fn set_read(&self, id: u64, state: ReadState) {
        let Some(link) = &self.remote else {
            return;
        };
        let mut reads = link.reads();
        let running = reads
            .get_mut(&id)
            .filter(|read| matches!(read.state, ReadState::Running(_)));
        if let Some(read) = running {
            read.state = state;
        }
        drop(reads);
    }

    /// Takes the replica's reply to request `id`, `None` when the replica
    /// failed on it. A failed replica must be replaced by a new one before
    /// this is called, which then receives every request still waiting. A
    /// reply that can't be read replaces the replica here.
    /// `false` when no request waits for `id`.
    pub fn land(&self, id: u64, reply: Option<&[u8]>) -> bool {
        if let Some(read) = self.landed_file(id, reply) {
            self.set_read(id, read);
            if reply.is_none() {
                self.resend_waiting();
            }
            return true;
        }
        let mut running = self.running();
        let key = running
            .iter()
            .find(|(_, run)| run.request() == Some(id))
            .map(|(key, _)| *key);
        let Some((key, run)) = key.and_then(|key| running.remove_entry(&key)) else {
            return false;
        };
        drop(running);
        let (walking, released) = (run.walking(), run.released());
        let (view, mut next) = run.into_views();
        // A copy opened since may show the state a released build made.
        let unwanted = released && !next.as_ref().is_some_and(|next| next.is_read_only_copy());
        let taken =
            reply.is_some_and(|reply| unwanted || self.insert_reply(&view, key, reply).is_ok());
        if !taken {
            if let Some(step) = walking.filter(|_| reply.is_none() && !released) {
                if !self.crashed().insert(step) {
                    self.halts().insert(step, Halt::Crashed);
                }
                self.resend_waiting();
                next = Some(next.unwrap_or(view));
            } else {
                if let Some(link) = reply.and(self.remote.as_ref()) {
                    link.remote.restart();
                }
                if !released {
                    self.failed()
                        .insert(key, Failed::on(&self.kinds, &view, key));
                }
                self.resend_waiting();
            }
        }
        if let Some(next) = next.filter(|next| self.cached(next, key).is_none()) {
            self.send(&next, key);
        }
        self.notify_landed();
        true
    }

    /// Notes the step the replica walks for request `id`, `None` once its walk ended.
    pub fn walking(&self, id: u64, step: Option<PartStep>) {
        if let Some(run) = self
            .running()
            .values()
            .find(|run| run.request() == Some(id))
        {
            run.note(step);
        }
    }

    /// The request the replica serves.
    #[must_use]
    pub fn served_request(&self) -> Option<u64> {
        let build = served(&self.running()).and_then(Running::request);
        let read = self.remote.as_ref().and_then(Link::first_read);
        build.into_iter().chain(read).min()
    }

    /// Ends the replica while a request for `data` waits, and sends every
    /// request again to a new one, without the step the one it served
    /// walked, or without that request when it walked none or a read only
    /// copy asked for it last. A build only closed copies asked for goes too,
    /// and what waits behind it counts as served.
    pub(crate) fn stop_remote(&self, link: &Link, data: DataId) {
        let mut running = self.running();
        let waits = |(key, run): (&(DataId, Build), &Running)| key.0 == data && run.wanted();
        if !running.iter().any(waits) {
            return;
        }
        running.retain(|_, run| run.skip_released());
        let Some((&key, served)) = served_entry(&running) else {
            return;
        };
        let reads_first = link.first_read() < served.request() && link.first_read().is_some();
        if key.1 == Build::BeforeDraft {
            running.remove(&key);
        } else {
            let newest = Arc::clone(served.next.as_ref().unwrap_or(&served.view));
            if newest.is_read_only_copy() {
                running.remove(&key);
                self.failed()
                    .insert(key, Failed::on(&self.kinds, &newest, key));
            } else if let Some(step) = served.walking() {
                self.halts().insert(step, Halt::Stopped);
            } else if let Some(run) = running.remove(&key) {
                self.failed()
                    .insert(key, Failed::on(&self.kinds, &run.view, key));
            }
        }
        drop(running);
        // A file read before the builds keeps its replica, whose reply to the stopped build is dropped.
        if !reads_first {
            link.remote.restart();
            self.resend_waiting();
        }
        self.notify_landed();
    }

    /// The model `data` builds to on `view`, asking the replica or a
    /// background build for it when none holds, and waiting up to a second
    /// for a background build. It builds here only while builds never run away.
    pub fn built_soon(self: &Arc<Self>, view: &Arc<ProjectView>, data: DataId) -> Soon {
        match self.soon(view, (data, Build::Built)) {
            Soon::Built(built) => Soon::Built(built.map(|shown| Arc::clone(shown.model()))),
            Soon::Building => Soon::Building,
            Soon::Failed => Soon::Failed,
        }
    }

    /// Like [`Self::built_soon`], as the session of `view` shows `data`.
    /// `None` when `data` is of no kind of the cache.
    pub fn shown_soon(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Option<Soon<Shown>> {
        Some(self.soon(view, (data, crate::shown_build(&self.kinds, view, data)?)))
    }

    fn soon(self: &Arc<Self>, view: &Arc<ProjectView>, key: (DataId, Build)) -> Soon<Shown> {
        if let Some(found) = self.cached(view, key) {
            return Soon::Built(found.value);
        }
        if !self.builds_away() {
            return Soon::Built(
                self.entry(
                    view,
                    key.0,
                    key.1,
                    &ParameterOverrides::new(),
                    &Chain::default(),
                )
                .value,
            );
        }
        if self
            .failed()
            .get(&key)
            .is_some_and(|failed| failed.holds(&self.kinds, key, view))
        {
            return Soon::Failed;
        }
        match self.background.clone() {
            Some(background) => {
                self.request(view, key, background);
                if let Some(found) = self.wait(view, key, crate::background::SOON_WAIT) {
                    return Soon::Built(found.value);
                }
            }
            None => self.send(view, key),
        }
        Soon::Building
    }

    /// Replaces the replica and sends it every request still waiting.
    pub(crate) fn restart_remote(&self) {
        if let Some(link) = &self.remote {
            link.remote.restart();
        }
        self.resend_waiting();
    }

    /// Builds where asked from now on, dropping the requests still waiting, for a replica that never runs.
    pub fn abandon_remote(&self) {
        if let Some(link) = &self.remote {
            link.abandoned.store(true, Ordering::Relaxed);
            for read in link.reads().values_mut() {
                if matches!(read.state, ReadState::Running(_)) {
                    read.state = ReadState::Abandoned;
                }
            }
        }
        self.running().retain(|_, run| run.request().is_none());
        self.notify_landed();
    }

    /// Sends every request still waiting to a new replica.
    fn resend_waiting(&self) {
        if let Some(link) = &self.remote {
            *link.sent() = None;
            for (id, read) in link.reads().iter_mut() {
                if matches!(read.state, ReadState::Running(_)) {
                    read.state = ReadState::Running(0);
                    link.send_file(*id, read);
                }
            }
        }
        let mut running = self.running();
        running.retain(|_, run| run.skip_released());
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
        // An assembly takes the parts the page has already, not another copy of them, unless
        // the replica left other steps out of one.
        let mut own: HashMap<(DataId, Build), Built> = HashMap::new();
        let (reader, landed) = Reader::read_sharing(reply, |landed: &Vec<Landed>| {
            let entries = self.lock();
            let mut checked = HashMap::new();
            let mut held = HashMap::new();
            for landed in landed {
                if !landed.sources.iter().all(|source| own.contains_key(source)) {
                    continue;
                }
                let kept = crate::valid(&self.kinds, &entries, landed.key, view, &mut checked);
                let Some((_, built)) = kept.filter(|(_, kept)| left_out(kept) == landed.left_out)
                else {
                    continue;
                };
                if let (Some(model), Ok(shown)) = (landed.model, &built) {
                    held.insert(model, Arc::clone(shown.model()));
                }
                own.insert(landed.key, built);
            }
            drop(entries);
            held
        })?;
        let mut resolved: HashMap<(DataId, Build), Built> = HashMap::new();
        let mut entries = self.lock();
        for landed in landed {
            if let Some(own) = own.remove(&landed.key) {
                resolved.insert(landed.key, own);
                continue;
            }
            let value = match landed.value {
                Ok(written) => Ok(self
                    .kinds
                    .of_data(view, landed.key.0)
                    .and_then(|kind| kind.read_written(written, &reader))
                    .ok_or(ReadError::Index)?),
                Err(error) => Err(error),
            };
            let sources: Option<Vec<crate::inputs::Source>> = landed
                .sources
                .iter()
                .map(|key| Some((*key, resolved.get(key)?.clone())))
                .collect();
            let looped = landed.looped || sources.is_none();
            let entry = Entry {
                view: Arc::clone(view),
                validator: landed.validator,
                sources: sources.unwrap_or_default(),
                reads: landed.reads.into(),
                spent: looped,
                outer: landed.outer,
                size: Arc::new(Size::of(&value)),
                value: value.clone(),
                used: 0,
                own_used: None,
                copy_used: None,
            };
            entries.entry(landed.key).or_default().insert(0, entry);
            let own = self.used_by_project(view);
            crate::use_entry(&mut entries, landed.key, 0, crate::now(), own);
            resolved.insert(landed.key, value);
        }
        drop(entries);
        self.stored();
        if resolved.contains_key(&requested) {
            Ok(())
        } else {
            Err(ReadError::Index)
        }
    }
}

/// `bytes` after their length, which [`split_headed`] reads.
fn headed(bytes: &[u8]) -> Vec<u8> {
    let mut headed = Vec::with_capacity(8 + bytes.len());
    headed.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    headed.extend_from_slice(bytes);
    headed
}

/// The bytes [`headed`] wrote at the start of `request`, and what follows them.
fn split_headed(request: &[u8]) -> Result<(&[u8], &[u8]), ServeError> {
    let (length, rest) = request.split_first_chunk::<8>().ok_or(ServeError::Short)?;
    let length = usize::try_from(u64::from_le_bytes(*length)).map_err(|_| ServeError::Short)?;
    rest.split_at_checked(length).ok_or(ServeError::Short)
}

/// The request a replica serves: it serves them in order, so the one sent first of those waiting.
pub fn served_entry(
    running: &HashMap<(DataId, Build), Running>,
) -> Option<(&(DataId, Build), &Running)> {
    running
        .iter()
        .filter(|(_, run)| run.request().is_some())
        .min_by_key(|(_, run)| run.request())
}

pub fn served(running: &HashMap<(DataId, Build), Running>) -> Option<&Running> {
    served_entry(running).map(|(_, run)| run)
}

/// How many files a replica keeps for imports still to come, which an import given up never takes.
const KEPT_READS: usize = 3;

/// A replica of a project that builds what a [`ModelCache::remote`] asks for.
#[derive(Debug)]
pub struct Replica {
    view: Option<Arc<ProjectView>>,
    cache: ModelCache,
    /// Hears the step each walk starts, and `None` once it ended.
    report: Option<fn(Option<PartStep>)>,
    /// The files read last, each until a view brings the import of it.
    read: VecDeque<Arc<Attachment>>,
}

impl Replica {
    /// A replica building the data of `kinds`, holding no view yet, sending the mesh of each
    /// model it builds with the model.
    #[must_use]
    pub fn new(kinds: Kinds) -> Self {
        Self {
            view: None,
            cache: ModelCache {
                for_page: true,
                ..ModelCache::new(kinds)
            },
            report: None,
            read: VecDeque::new(),
        }
    }

    /// Keeps at most `bytes` of the meshes of older models placing others.
    #[must_use]
    pub fn keeping(mut self, bytes: usize) -> Self {
        self.cache = self.cache.keeping(bytes);
        self
    }

    /// About how many bytes the meshes of older models placing others take.
    #[must_use]
    pub fn older_meshes(&self) -> usize {
        crate::older_placing(&self.cache.lock())
            .map(|(_, model)| model.derived.size())
            .sum()
    }

    /// Lets `report` hear the step each walk starts, and `None` once it ended.
    #[must_use]
    pub const fn reporting(mut self, report: fn(Option<PartStep>)) -> Self {
        self.report = Some(report);
        self
    }

    /// Reads `file` ahead of the steps importing it, calling `report` at each new percent, the reply
    /// for [`ModelCache::land`].
    ///
    /// # Panics
    /// Never, since nothing stops the read and its reply serializes.
    pub fn read(&mut self, file: Vec<u8>, report: fn(u8)) -> Vec<u8> {
        let file = self.held(Attachment::new(file));
        let read = import::read_ahead(&file, &ReadWatch::reporting(report))
            .expect("nothing stops the read of a replica");
        self.keep_read(file);
        serde_json::to_vec(&read).expect("an outline and an import error serialize to JSON")
    }

    /// The file the replica has with the contents of `file`, which may be read already.
    fn held(&self, file: Attachment) -> Arc<Attachment> {
        let id = file.id();
        let read = self.read.iter().find(|read| read.id() == id);
        let held = read.or_else(|| self.view.as_ref()?.attachment(id));
        held.cloned().unwrap_or_else(|| Arc::new(file))
    }

    /// Keeps a file that was read until a view has it.
    fn keep_read(&mut self, file: Arc<Attachment>) {
        if let Some(view) = &self.view {
            if view.attachment(file.id()).is_some() {
                return;
            }
        }
        self.read.retain(|read| read.id() != file.id());
        self.read.truncate(KEPT_READS - 1);
        self.read.push_front(file);
    }

    /// Compares imports with a file as `request` asks, calling `report` at each new percent of the
    /// file it reads, the reply for [`ModelCache::land`].
    ///
    /// # Errors
    /// Returns [`ServeError`] when the request is not one [`ModelCache::remote`] sends.
    ///
    /// # Panics
    /// Never, since the reply serializes.
    pub fn compare(
        &mut self,
        request: &[u8],
        reg: &ModuleRegistry,
        report: fn(u8),
    ) -> Result<Vec<u8>, ServeError> {
        let (changes, rest) = split_headed(request)?;
        let (replacements, file) = split_headed(rest)?;
        let replacements: Vec<Replacement> = serde_json::from_slice(replacements)?;
        let view = self.change_view(changes, reg)?;
        let file = self.held(Attachment::new(file.to_vec()));
        // The comparison names why a file can't be read.
        let _ = import::read_ahead(&file, &ReadWatch::reporting(report));
        let compared: Vec<_> = replacements
            .iter()
            .map(|replacement| import::compare(&view, replacement, &file))
            .collect();
        self.keep_read(file);
        Ok(serde_json::to_vec(&compared).expect("revisions and import errors serialize to JSON"))
    }

    /// Brings the view of the replica to that of the page through `changes`.
    fn change_view(
        &mut self,
        changes: &[u8],
        reg: &ModuleRegistry,
    ) -> Result<Arc<ProjectView>, ServeError> {
        let mut changes = ViewChanges::from_bytes(changes, reg)?;
        self.read.retain(|read| !changes.share_attachment(read));
        let view = Arc::new(changes.apply(self.view.take().map(Arc::unwrap_or_clone), reg));
        self.view = Some(Arc::clone(&view));
        self.cache.retain(&view);
        Ok(view)
    }

    /// Applies the changes of `request` and builds what it asks for, the reply for [`ModelCache::land`].
    ///
    /// # Errors
    /// Returns [`ServeError`] when the request is not one [`ModelCache::remote`] sends.
    pub fn serve(&mut self, request: &[u8], reg: &ModuleRegistry) -> Result<Vec<u8>, ServeError> {
        let (changes, key) = split_headed(request)?;
        let (key, halts): ((DataId, Build), Vec<(PartStep, Halt)>) = serde_json::from_slice(key)?;
        *self.cache.halts() = halts.into_iter().collect();
        let view = self.change_view(changes, reg)?;
        let chain = self
            .report
            .map_or_else(Chain::default, |report| Chain::reporting(Arc::new(report)));
        let _ = self
            .cache
            .entry(&view, key.0, key.1, &ParameterOverrides::new(), &chain);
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
        let Some((index, _)) =
            crate::valid(&self.cache.kinds, &entries, key, view, &mut HashMap::new())
        else {
            return;
        };
        let entry = &entries[&key][index];
        let sources: Vec<(DataId, Build)> = entry.sources.iter().map(|(key, _)| *key).collect();
        let validator = entry.validator.clone();
        let reads = entry.reads.to_vec();
        let outer = entry.outer.clone();
        let looped = entry.spent;
        let value = entry.value.clone();
        drop(entries);
        for source in &sources {
            self.collect(*source, view, writer, landed);
        }
        let left_out = left_out(&value);
        let mut model = None;
        let value = match value {
            Ok(shown) => {
                let Some(kind) = self.cache.kinds.of_data(view, key.0) else {
                    return;
                };
                // An older build found again let go of its mesh.
                model_mesh::rich_mesh::mesh_with(shown.model());
                let written = kind.write(&shown, writer);
                model = Some(writer.model(shown.model()));
                Ok(written)
            }
            Err(error) => Err(error),
        };
        landed.push(Landed {
            key,
            validator,
            reads,
            outer,
            looped,
            model,
            sources,
            left_out,
            value,
        });
    }
}
