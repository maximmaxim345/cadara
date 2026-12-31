//! Builds in a replica of the project held by another instance of the
//! program, such as a Web Worker, while the model built last stands in.
//!
//! Each request carries what changed in the project view since the view sent
//! last, so the replica holds the very view the request was made on. The
//! replica returns every entry it built with the record of what it read,
//! which the page then checks against its own views like a build of its own.
//! Each request also names the models of earlier answers the page's entries
//! hold, and keeps them until its answer landed. The answer names those by
//! id, so a drag sends placements only. A model the page let go or a new
//! replica never sent crosses whole, and the page takes its own when another
//! answer brought the same model since.
//!
//! A part crossing whole ends a message, so the page never reads the shapes
//! of many parts in one go, and it keeps none of them before the last came.

use crate::background::{Failed, Running, SOON_WAIT};
use crate::copies::Size;
use crate::inputs::{Chain, OuterRead};
use crate::lines;
use crate::reads::Read;
use crate::PartStep;
use crate::{Build, Built, Entry, Kinds, ModelCache, Shown};
use assembly_module::build::SourceError;
use assembly_module::flexible::PlacedWith;
use model_mesh::mesh_cache::MeshCache;
use modeling_module::inputs::Halt;
use modeling_module::operation::import::{self, Outline, Replacement, Revision};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::step_error::{ImportError, WalkError};
use modeling_module::transfer::{Crossed, Held, ModelIndex, ReadError, Reader, Writer};
use occara::step::ReadWatch;
use project::{
    Attachment, AttachmentId, CacheValidator, DataId, ModuleRegistry, ProjectView,
    ReadChangesError, ViewChanges,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;
use uuid::Uuid;

/// What a request asks after the view changes: the build, the halts and the ids the page holds.
type Asked = ((DataId, Build), Vec<(PartStep, Halt)>, Vec<Uuid>);

/// Carries build requests to a [`Replica`], whose replies the host hands to [`ModelCache::land`].
pub trait Remote: Send + Sync + std::fmt::Debug {
    /// Sends `request` to the replica, which answers it under the same `id`.
    fn send(&self, id: u64, request: Vec<u8>);

    /// Sends `request` for the lines of a view to the replica, whose [`Replica::lines`] takes it. The
    /// host hands the answer to [`ModelCache::land_lines`] under the same `id`.
    fn draw(&self, id: u64, request: Vec<u8>);

    /// Tells the replica that nobody wants the lines asked for as `id` any more.
    fn forget(&self, id: u64);

    /// Sends `file` to the replica for [`Replica::read`], which answers it under the same `id`.
    fn read(&self, id: u64, file: &[u8], to_store: bool);

    /// Drops the file of [`Self::read`] request `id`, unless the replica started on it.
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
    /// The models read from its answers.
    crossed: Mutex<Crossed>,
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
    /// Whether the project does not hold the file yet, so the replica deflates it for the store.
    to_store: bool,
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

    pub(crate) fn remote(&self) -> &Arc<dyn Remote> {
        &self.remote
    }

    pub(crate) fn next_request(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// `question` behind what changed in `view` since the view sent last.
    pub(crate) fn message(&self, view: &Arc<ProjectView>, question: &[u8]) -> Vec<u8> {
        let mut message = self.changes_to(view);
        message.extend_from_slice(question);
        message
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

    fn crossed(&self) -> MutexGuard<'_, Crossed> {
        self.crossed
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
            self.remote.read(id, &read.file, read.to_store);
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

/// One message of a replica's answer to a build request, with the shapes of its model.
#[derive(Debug, Serialize, Deserialize)]
struct Answer {
    /// How many messages the answer has.
    messages: usize,
    /// How many parts cross whole, each ending a message.
    parts: usize,
    /// Entries with what [`crate::Kind::write`] of the data's kind wrote.
    landed: Vec<(Landed, Result<serde_json::Value, SourceError>)>,
    /// The parts of this message an assembly of the answer shows, whose meshes the page then needs.
    placed: Vec<ModelIndex>,
}

/// One entry a replica built, without its value.
#[derive(Debug, Serialize, Deserialize)]
struct Landed {
    key: (DataId, Build),
    validator: CacheValidator,
    reads: Vec<Read>,
    outer: Option<OuterRead>,
    looped: bool,
    /// The builds of the parts and assemblies it placed, whose entries come before it in the answer.
    sources: Vec<(DataId, Build)>,
    /// Its model among those of the messages, `None` when the build failed.
    model: Option<ModelIndex>,
    /// The steps its walk left out, which what it read does not say.
    left_out: Vec<(Uuid, Halt)>,
}

/// What the page took in of a replica's answer, which it keeps no entry of before the last message.
#[derive(Debug, Default)]
pub struct Taken {
    /// Keeps the models the request named alive.
    _held: Held,
    reader: Reader,
    /// The builds of the answer the page has already, which an assembly takes instead of another
    /// copy, unless the replica left other steps out of one.
    own: HashMap<(DataId, Build), Built>,
    landed: Vec<(Landed, Built)>,
    /// How many messages came, of how many.
    count: usize,
    messages: usize,
    parts: usize,
}

impl Taken {
    pub(crate) fn beside(held: Held) -> Self {
        Self {
            _held: held,
            ..Self::default()
        }
    }

    /// How many of the parts crossing whole came, of how many.
    pub(crate) fn progress(&self) -> Option<(usize, usize)> {
        (self.count > 0 && self.parts > 1).then_some((self.count.min(self.parts), self.parts))
    }

    /// Takes in the next message of an answer built on `view` for `cache`, and reads the meshes of
    /// the parts it brings into `meshes`, so the frame that first shows them all need not.
    fn add(
        &mut self,
        cache: &ModelCache,
        view: &ProjectView,
        message: &[u8],
        crossed: &mut Crossed,
        meshes: &MeshCache,
    ) -> Result<(), ReadError> {
        let own = &mut self.own;
        let answer = self
            .reader
            .take_sharing(message, crossed, |answer: &Answer| {
                let landed = answer.landed.iter().map(|(landed, _)| landed);
                landed
                    .filter_map(|landed| {
                        let built = cache.kept(landed, view, own)?;
                        own.insert(landed.key, built.clone());
                        Some((landed.model?, Arc::clone(built.ok()?.model())))
                    })
                    .collect()
            })?;
        self.count += 1;
        self.messages = answer.messages;
        self.parts = answer.parts;
        for (landed, value) in answer.landed {
            let value = match (self.own.get(&landed.key), value) {
                (Some(own), _) => own.clone(),
                (None, Ok(written)) => Ok(cache
                    .kinds
                    .of_data(view, landed.key.0)
                    .and_then(|kind| kind.read_written(written, &self.reader))
                    .ok_or(ReadError::Index)?),
                (None, Err(error)) => Err(error),
            };
            self.landed.push((landed, value));
        }
        for index in answer.placed {
            let _ = meshes.source(self.reader.model(index).ok_or(ReadError::Index)?);
        }
        Ok(())
    }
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

fn model_of(soon: Soon<Shown>) -> Soon {
    match soon {
        Soon::Built(built) => Soon::Built(built.map(|shown| Arc::clone(shown.model()))),
        Soon::Building => Soon::Building,
        Soon::Failed => Soon::Failed,
    }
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
                crossed: Mutex::default(),
                next_id: AtomicU64::new(0),
                abandoned: AtomicBool::new(false),
                reads: Mutex::default(),
            }),
            ..Self::new(kinds)
        }
    }

    /// Asks the replica to build `key` on `view`, or notes `view` for after the request running.
    /// It serves one request after the other, so a draft somebody else has open waits here until
    /// no request is left, for the frame after the last one landed to ask again.
    pub(crate) fn send(&self, view: &Arc<ProjectView>, key: (DataId, Build)) {
        let mut running = self.running();
        if key.1.is_others() && !running.is_empty() && !running.contains_key(&key) {
            return;
        }
        if let Some(run) = running.get_mut(&key) {
            run.ask(view);
            return;
        }
        let (request, held) = self.dispatch(view, key);
        running.insert(key, Running::sent(view, request, held));
    }

    /// The steps builds leave out, for a replica to leave out as well.
    pub(crate) fn listed_halts(&self) -> Vec<(PartStep, Halt)> {
        self.halts().iter().map(|(s, h)| (*s, *h)).collect()
    }

    /// Takes the draft of somebody else the replica has built for long from it when a build of the
    /// user waits behind it or `view` shows it no more, and doesn't ask for it again until it
    /// changes. A new replica starts without the walks of the last one, so a quick one lands.
    pub(crate) fn make_way(&self, view: &ProjectView) {
        let Some(link) = self.remote.as_ref().filter(|link| !link.abandoned()) else {
            return;
        };
        let mut running = self.running();
        let Some((&key, served)) = served_entry(&running) else {
            return;
        };
        let Build::Others(id) = key.1 else {
            return;
        };
        let waits = running.len() > 1;
        let gone = !view.is_read_only_copy() && crate::OthersDraft::of(view, key.0, id).is_none();
        // The replica reads a file before it.
        if link
            .first_read()
            .is_some_and(|read| Some(read) < served.request())
        {
            return;
        }
        if !served.is_long() || !(waits || gone) {
            return;
        }
        self.note_failed(key, Failed::on(&self.kinds, &served.view, key));
        running.remove(&key);
        drop(running);
        link.remote.restart();
        self.resend_waiting();
        self.notify_landed();
    }

    /// Sends a request, and returns its id and the models it named as held here.
    fn dispatch(&self, view: &Arc<ProjectView>, key: (DataId, Build)) -> (u64, Held) {
        let link = self
            .remote
            .as_ref()
            .expect("only a remote cache sends requests");
        let held = self.held(link);
        let question = serde_json::to_vec(&(key, self.listed_halts(), held.ids()))
            .expect("ids and halts serialize to JSON");
        let request = link.message(view, &question);
        let id = link.next_request();
        link.remote.send(id, request);
        (id, held)
    }

    /// The models of its answers the entries hold, which leaves out those only other requests keep.
    fn held(&self, link: &Link) -> Held {
        let entries = self.lock();
        let mut shown = Vec::new();
        for entry in entries.values().flatten() {
            let sources = entry.sources.iter().map(|(_, built)| built);
            let built = sources.chain([&entry.value]).flatten();
            shown.extend(built.map(|built| Arc::clone(built.model())));
        }
        drop(entries);
        link.crossed().held(&shown)
    }

    /// Has the replica read `file` ahead of the steps importing it, so its next build finds it read.
    /// The replica also deflates a file `to_store`, one the project does not hold yet.
    /// The request to ask [`Self::read_state`] for, `None` without a replica.
    pub fn read_file(&self, file: Arc<Attachment>, to_store: bool) -> Option<u64> {
        self.start_file(file, None, to_store)
    }

    /// Has the replica compare the imports of `replacements` on `view` with `file`, reading the file
    /// when it wasn't the one read last. The request like that of [`Self::read_file`].
    pub fn compare_file(
        &self,
        view: Arc<ProjectView>,
        replacements: Vec<Replacement>,
        file: Arc<Attachment>,
    ) -> Option<u64> {
        self.start_file(file, Some((view, replacements)), false)
    }

    fn start_file(
        &self,
        file: Arc<Attachment>,
        compared: Option<(Arc<ProjectView>, Vec<Replacement>)>,
        to_store: bool,
    ) -> Option<u64> {
        let link = self.remote.as_ref().filter(|link| !link.abandoned())?;
        let id = link.next_id.fetch_add(1, Ordering::Relaxed);
        let read = FileRead {
            file,
            compared,
            to_store,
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
        let Some(ended) = ended.filter(|read| matches!(read.state, ReadState::Running(_))) else {
            return;
        };
        let compared = ended.compared.is_some();
        // What follows a comparison builds on the changes sent with it, so it can't be dropped alone.
        if served || compared {
            link.remote.restart();
            self.resend_waiting();
        } else {
            link.remote.drop_read(id);
        }
    }

    /// Keeps `read`, what the replica read from the attachment `id`, so a new replica need not
    /// read it again.
    pub fn keep_read(&self, id: AttachmentId, read: Vec<u8>) {
        let Some(link) = &self.remote else {
            return;
        };
        let sent = link.sent();
        if let Some(file) = sent.as_ref().and_then(|view| view.attachment(id)) {
            file.keep_read(read);
        }
        drop(sent);
    }

    /// The state `reply` brings the file of request `id` to, `None` when none is worked on for it.
    fn landed_file(&self, id: u64, reply: Option<&[u8]>) -> Option<ReadState> {
        let reads = self.remote.as_ref()?.reads();
        let read = reads
            .get(&id)
            .filter(|read| matches!(read.state, ReadState::Running(_)))?;
        let compared = read.compared.is_some();
        let file = Arc::clone(&read.file);
        drop(reads);
        let landed = reply.and_then(|reply| {
            if compared {
                serde_json::from_slice(reply).map(ReadState::Compared).ok()
            } else {
                let (read, deflated) = split_headed(reply).ok()?;
                let read = serde_json::from_slice(read).map(ReadState::Read).ok()?;
                if !deflated.is_empty() {
                    file.keep_deflated(deflated.to_vec());
                }
                Some(read)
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

    /// Notes that the replica sent all of its answer to request `id` and serves the next one.
    pub fn answered(&self, id: u64) {
        let mut running = self.running();
        if let Some(run) = running.values_mut().find(|run| run.request() == Some(id)) {
            run.answered = true;
        }
    }

    /// Takes the replica's reply to request `id`, `None` when the replica
    /// failed on it. A build is answered by several replies, each taken in on
    /// its own, and shows once the last one is. A failed replica must be
    /// replaced by a new one before this is called, which then receives every
    /// request still waiting. A reply that can't be read replaces the replica
    /// here. `false` when no request waits for `id`.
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
        let Some((key, mut run)) = key.and_then(|key| running.remove_entry(&key)) else {
            return false;
        };
        drop(running);
        let mut taken = std::mem::take(&mut run.taken);
        let added = reply.zip(self.remote.as_ref()).map(|(reply, link)| {
            let meshes = self.attached::<MeshCache>();
            taken.add(self, &run.view, reply, &mut link.crossed(), &meshes)
        });
        if matches!(added, Some(Ok(()))) && taken.count < taken.messages {
            run.taken = taken;
            self.running().insert(key, run);
            return true;
        }
        let (walking, released) = (run.walking(), run.released());
        let (view, mut next) = run.into_views();
        // A copy opened since may show the state a released build made.
        let unwanted = released && !next.as_ref().is_some_and(|next| next.is_read_only_copy());
        let landed = reply.is_some()
            && (unwanted || matches!(added, Some(Ok(()))) && self.insert_taken(&view, key, taken));
        if !landed {
            let own = !released && !key.1.is_others();
            if let Some(step) = walking.filter(|_| reply.is_none() && own) {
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
                    self.note_failed(key, Failed::on(&self.kinds, &view, key));
                }
                self.resend_waiting();
            }
        }
        // The next frame asks for a draft of somebody else again, behind what the user waits for.
        next.take_if(|_| key.1.is_others());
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

    /// Tells the cache that its replica died and a new one took its place.
    ///
    /// The request it served failed with it, unless it was also working out lines, which may be
    /// what ended it. Then they are cut off and the requests sent again, also a build whose answer
    /// the page had not taken in yet.
    pub fn replica_died(&self) {
        let drawing = self.cut_off_lines();
        match self.served_request().filter(|_| !drawing) {
            Some(id) => {
                self.land(id, None);
            }
            None => self.resend_waiting(),
        }
    }

    /// The request the replica serves.
    #[must_use]
    pub fn served_request(&self) -> Option<u64> {
        let build = served(&self.running()).and_then(Running::request);
        let read = self.remote.as_ref().and_then(Link::first_read);
        build.into_iter().chain(read).min()
    }

    /// Drops the answer still coming in for `data`, else
    /// ends the replica while a request for `data` waits, and sends every
    /// request again to a new one, without the step the one it served
    /// walked, or without that request when it walked none or a read only
    /// copy asked for it last. A build only closed copies asked for goes too,
    /// and what waits behind it counts as served.
    pub(crate) fn stop_remote(&self, link: &Link, data: DataId) {
        let mut running = self.running();
        let answered: Vec<_> = running
            .extract_if(|(running, build), run| {
                *running == data && run.answered && run.wanted() && !build.is_others()
            })
            .collect();
        if !answered.is_empty() {
            drop(running);
            for (key, run) in answered {
                if key.1.beside() {
                    continue;
                }
                if run.newest().is_read_only_copy() {
                    self.stop_for_copies(key, &run);
                } else {
                    // Only the answered view was built. A newer edit may already
                    // be waiting while the page takes in the last parts.
                    self.note_failed(key, Failed::on(&self.kinds, &run.view, key));
                    let (_, next) = run.into_views();
                    if let Some(next) = next
                        .filter(|view| !self.fails(view, key) && self.cached(view, key).is_none())
                    {
                        self.send(&next, key);
                    }
                }
            }
            self.notify_landed();
            return;
        }
        let waits = |(key, run): (&(DataId, Build), &Running)| {
            key.0 == data && run.wanted() && !key.1.is_others()
        };
        if !running.iter().any(waits) {
            return;
        }
        running.retain(|_, run| run.skip_released());
        let Some((&key, served)) = served_entry(&running) else {
            return;
        };
        let reads_first = link.first_read() < served.request() && link.first_read().is_some();
        if key.1.beside() {
            if key.1.is_others() {
                self.note_failed(key, Failed::on(&self.kinds, &served.view, key));
            }
            running.remove(&key);
        } else if served.newest().is_read_only_copy() {
            self.stop_for_copies(key, served);
            running.remove(&key);
        } else if let Some(step) = served.walking() {
            self.halts().insert(step, Halt::Stopped);
        } else if let Some(run) = running.remove(&key) {
            self.note_failed(key, Failed::on(&self.kinds, &run.view, key));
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
        model_of(self.soon(view, (data, Build::Built), SOON_WAIT))
    }

    /// Like [`Self::built_soon`], without waiting for a background build, for a page that draws
    /// again once it lands.
    pub fn built_now(self: &Arc<Self>, view: &Arc<ProjectView>, data: DataId) -> Soon {
        model_of(self.soon(view, (data, Build::Built), Duration::ZERO))
    }

    /// Like [`Self::built_soon`], but up to the rollback bar of the session of the part `data`.
    /// An open draft is left out.
    pub fn rolled_back_soon(self: &Arc<Self>, view: &Arc<ProjectView>, data: DataId) -> Soon {
        let key = (data, crate::rolled_back_build(view, data));
        model_of(self.soon(view, key, SOON_WAIT))
    }

    /// Like [`Self::rolled_back_soon`], without waiting for a background build, for a page that
    /// draws again once it lands.
    pub fn rolled_back_now(self: &Arc<Self>, view: &Arc<ProjectView>, data: DataId) -> Soon {
        let key = (data, crate::rolled_back_build(view, data));
        model_of(self.soon(view, key, Duration::ZERO))
    }

    /// Like [`Self::built_soon`], as the session of `view` shows `data`.
    /// `None` when `data` is of no kind of the cache.
    pub fn shown_soon(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Option<Soon<Shown>> {
        let build = crate::shown_build(&self.kinds, view, data)?;
        Some(self.soon(view, (data, build), SOON_WAIT))
    }

    /// Like [`Self::shown_soon`], without waiting for a background build, for a page that draws
    /// again once it lands.
    pub fn shown_now(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Option<Soon<Shown>> {
        let build = crate::shown_build(&self.kinds, view, data)?;
        Some(self.soon(view, (data, build), Duration::ZERO))
    }

    pub(crate) fn soon(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        key: (DataId, Build),
        wait: Duration,
    ) -> Soon<Shown> {
        if let Some(found) = self.cached(view, key) {
            return Soon::Built(found.value);
        }
        if !self.builds_away() {
            return Soon::Built(
                self.entry(view, key.0, key.1, PlacedWith::NOTHING, &Chain::default())
                    .value,
            );
        }
        if self.fails(view, key) {
            return Soon::Failed;
        }
        match self.background.clone() {
            Some(background) => {
                self.request(view, key, background);
                if let Some(found) = self.wait(view, key, wait) {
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
        self.cut_off_lines();
        self.notify_landed();
    }

    pub(crate) fn asked_lines(&self) -> MutexGuard<'_, HashMap<u64, Weak<lines::Answer>>> {
        self.asked_lines
            .lock()
            .expect("nothing panics while holding the lock")
    }

    /// Sends every request still waiting to a new replica, without the drafts of others, which
    /// are asked for again behind them.
    fn resend_waiting(&self) {
        self.cut_off_lines();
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
        running.retain(|key, run| !key.1.is_others() && run.skip_released());
        let waiting: Vec<_> = running
            .iter()
            .filter(|(_, run)| run.request().is_some())
            .map(|(key, run)| (*key, Arc::clone(&run.view)))
            .collect();
        for (key, view) in waiting {
            let (request, held) = self.dispatch(&view, key);
            if let Some(run) = running.get_mut(&key) {
                run.resend(request, held);
            }
        }
    }

    /// What the page has already for `landed` on `view`, given its sources are among `own`.
    fn kept(
        &self,
        landed: &Landed,
        view: &ProjectView,
        own: &HashMap<(DataId, Build), Built>,
    ) -> Option<Built> {
        if !landed.sources.iter().all(|source| own.contains_key(source)) {
            return None;
        }
        let entries = self.lock();
        let (_, built) =
            crate::valid(&self.kinds, &entries, landed.key, view, &mut HashMap::new())?;
        drop(entries);
        (left_out(&built) == landed.left_out).then_some(built)
    }

    /// Keeps the entries `taken` in, built for `requested` on `view`, `false` when it isn't among them.
    fn insert_taken(
        &self,
        view: &Arc<ProjectView>,
        requested: (DataId, Build),
        taken: Taken,
    ) -> bool {
        let Taken { own, landed, .. } = taken;
        let mut resolved: HashMap<(DataId, Build), Built> = HashMap::new();
        let mut entries = self.lock();
        for (landed, value) in landed {
            if let Some(own) = own.get(&landed.key) {
                resolved.insert(landed.key, own.clone());
                continue;
            }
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
                size: Arc::new(Size::of(&value, true)),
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
        resolved.contains_key(&requested)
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

/// The request a replica serves: it serves them in order, so the one sent first of those it
/// didn't answer.
pub fn served_entry(
    running: &HashMap<(DataId, Build), Running>,
) -> Option<(&(DataId, Build), &Running)> {
    running
        .iter()
        .filter(|(_, run)| run.request().is_some() && !run.answered)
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
    /// The models it sent.
    crossed: Crossed,
    /// Hears the step each walk starts, and `None` once it ended.
    report: Option<fn(Option<PartStep>)>,
    /// The files read last, each until a view brings the import of it.
    read: VecDeque<Arc<Attachment>>,
}

impl Replica {
    /// A replica building the data of `kinds`, holding no view yet, sending the mesh of a part
    /// asked for itself with its model.
    #[must_use]
    pub fn new(kinds: Kinds) -> Self {
        Self {
            view: None,
            cache: ModelCache {
                for_page: true,
                ..ModelCache::new(kinds)
            },
            crossed: Crossed::default(),
            report: None,
            read: VecDeque::new(),
        }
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
    pub fn read(&mut self, file: Vec<u8>, to_store: bool, report: fn(u8)) -> Vec<u8> {
        let file = self.held(Attachment::new(file));
        let read = import::read_ahead(&file, &ReadWatch::reporting(report))
            .expect("nothing stops the read of a replica");
        let written =
            serde_json::to_vec(&read).expect("an outline and an import error serialize to JSON");
        let mut reply = headed(&written);
        // The page stores the file, which would stop its drawing while it deflates.
        if to_store && read.is_ok() {
            reply.extend_from_slice(&file.take_deflated());
        }
        self.keep_read(file);
        reply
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

    /// What this replica read from the large files of its view, each given out once, for
    /// [`ModelCache::keep_read`] on the page.
    #[must_use]
    pub fn unkept_reads(&self) -> Vec<(AttachmentId, import::Unkept)> {
        let files = self.view.iter().flat_map(|view| view.attachments());
        files
            .filter_map(|(id, file)| Some((id, import::unkept(file)?)))
            .collect()
    }

    /// Applies the changes of `request` and builds what it asks for, handing `answer` each reply
    /// for [`ModelCache::land`] in turn.
    ///
    /// # Errors
    /// Returns [`ServeError`] when the request is not one [`ModelCache::remote`] sends.
    pub fn serve(
        &mut self,
        request: &[u8],
        reg: &ModuleRegistry,
        answer: &mut dyn FnMut(Vec<u8>),
    ) -> Result<(), ServeError> {
        let (view, question) = self.open(request, reg)?;
        let (key, halts, held): Asked = serde_json::from_slice(question)?;
        self.leave_out(halts);
        let _ = self.build(&view, key);
        let mut landed = Vec::new();
        self.collect(key, &view, &mut landed);
        // A part only placed has no use for a mesh of its own, since assemblies place the kernel's.
        let asked = landed.iter().find(|(landed, _)| landed.key == key);
        if let Some((_, Ok(shown))) = asked {
            model_mesh::rich_mesh::mesh_with(shown.model());
        }
        let mut writer = Writer::beside(std::mem::take(&mut self.crossed), held);
        let answered = self.answer(landed, &view, &mut writer, answer);
        self.crossed = writer.into_crossed();
        answered
    }

    /// Applies the changes of `request`, giving the view it was made on and what it asks.
    pub(crate) fn open<'a>(
        &mut self,
        request: &'a [u8],
        reg: &ModuleRegistry,
    ) -> Result<(Arc<ProjectView>, &'a [u8]), ServeError> {
        let (changes, question) = split_headed(request)?;
        Ok((self.change_view(changes, reg)?, question))
    }

    /// Leaves out the steps in `halts` from now on, and no others.
    pub(crate) fn leave_out(&self, halts: Vec<(PartStep, Halt)>) {
        *self.cache.halts() = halts.into_iter().collect();
    }

    /// The build `key` on `view`, `None` when it fails.
    pub(crate) fn build(&self, view: &Arc<ProjectView>, key: (DataId, Build)) -> Option<Shown> {
        let chain = self
            .report
            .map_or_else(Chain::default, |report| Chain::reporting(Arc::new(report)));
        self.cache
            .entry(view, key.0, key.1, PlacedWith::NOTHING, &chain)
            .value
            .ok()
    }

    /// Writes `landed`, ending a message after each part the page lacks. What it has and the
    /// assemblies go along with the next message, so a drag is answered by one.
    fn answer(
        &self,
        landed: Vec<(Landed, Built)>,
        view: &ProjectView,
        writer: &mut Writer,
        answer: &mut dyn FnMut(Vec<u8>),
    ) -> Result<(), ServeError> {
        let mut lacking = HashSet::new();
        let ends: Vec<bool> = landed
            .iter()
            .map(|(_, value)| {
                value.as_ref().is_ok_and(|shown| {
                    let model = shown.model();
                    model.occurrences.is_empty()
                        && !writer.has(model)
                        && lacking.insert(Arc::as_ptr(model))
                })
            })
            .collect();
        let parts = lacking.len();
        let messages = parts + usize::from(ends.last() != Some(&true));
        let shown_parts = shown_parts(&landed);
        let mut bodies = single_bodies(&landed);
        let mut message = Vec::new();
        let mut placed = Vec::new();
        let mut send = |writer: &mut Writer, landed, placed| -> Result<(), ServeError> {
            answer(writer.message(&Answer {
                messages,
                parts,
                landed,
                placed,
            })?);
            Ok(())
        };
        for ((mut landed, value), ends) in landed.into_iter().zip(ends) {
            let value = value.map(|shown| {
                let model = shown.model();
                // Written with their part, they share its shapes. One first placed while the page holds
                // the part brings a copy of its shape.
                let singles = model.bodies.iter();
                let singles = singles.filter_map(|b| bodies.remove(&b.shape.identity_hash()));
                for model in std::iter::once(Arc::clone(model)).chain(singles.flatten()) {
                    let lacks = !writer.has(&model);
                    let index = writer.model(&model);
                    if lacks && shown_parts.contains(&Arc::as_ptr(&model)) {
                        placed.push(index);
                    }
                }
                landed.model = Some(writer.model(model));
                let kind = self.cache.kinds.of_data(view, landed.key.0);
                kind.expect("only data of a known kind has an entry")
                    .write(&shown, writer)
            });
            message.push((landed, value));
            if ends {
                send(
                    writer,
                    std::mem::take(&mut message),
                    std::mem::take(&mut placed),
                )?;
            }
        }
        if messages > parts {
            send(writer, message, placed)?;
        }
        Ok(())
    }

    /// Adds the entry at `key` holding on `view` to `landed` after the entries of its sources.
    fn collect(&self, key: (DataId, Build), view: &ProjectView, landed: &mut Vec<(Landed, Built)>) {
        if landed.iter().any(|(landed, _)| landed.key == key) {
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
            self.collect(*source, view, landed);
        }
        let left_out = left_out(&value);
        let landed_here = Landed {
            key,
            validator,
            reads,
            outer,
            looped,
            sources,
            model: None,
            left_out,
        };
        landed.push((landed_here, value));
    }
}

/// The parts and single bodies the assemblies of `landed` show.
fn shown_parts(landed: &[(Landed, Built)]) -> HashSet<*const BuiltModel> {
    let models = landed.iter().flat_map(|(_, value)| value).map(Shown::model);
    models
        .flat_map(|model| &model.occurrences)
        .filter(|placed| placed.shown && placed.source.occurrences.is_empty())
        .map(|placed| Arc::as_ptr(&placed.source))
        .collect()
}

/// The models of one body the assemblies of `landed` place, which are no entries themselves, by
/// the identity of their shape.
fn single_bodies(landed: &[(Landed, Built)]) -> HashMap<u64, Vec<Arc<BuiltModel>>> {
    let models = || {
        landed
            .iter()
            .filter_map(|(_, value)| value.as_ref().ok())
            .map(Shown::model)
    };
    let mut seen: HashSet<*const BuiltModel> = models().map(Arc::as_ptr).collect();
    let mut singles: HashMap<_, Vec<_>> = HashMap::new();
    for source in models().flat_map(|model| model.occurrences.iter().map(|o| &o.source)) {
        if source.occurrences.is_empty() && seen.insert(Arc::as_ptr(source)) {
            singles
                .entry(source.shape.identity_hash())
                .or_default()
                .push(Arc::clone(source));
        }
    }
    singles
}
