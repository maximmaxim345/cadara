//! Builds in a replica of the project held by another instance of the
//! program, such as a Web Worker, while the model built last stands in.
//!
//! Each request carries what changed in the project view since the view sent
//! last, so the replica holds the very view the request was made on. The
//! replica returns every entry it built with the record of what it read,
//! which the page then checks against its own views like a build of its own.

use crate::background::{Failed, Running, SOON_WAIT};
use crate::copies::Size;
use crate::inputs::{Chain, OuterRead};
use crate::lines::Answer;
use crate::reads::Read;
use crate::PartStep;
use crate::{Build, Built, Entry, Kinds, ModelCache, Shown};
use assembly_module::build::SourceError;
use modeling_module::expression::ParameterOverrides;
use modeling_module::inputs::Halt;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::step_error::WalkError;
use modeling_module::transfer::{ModelIndex, ReadError, Reader, Writer};
use project::{CacheValidator, DataId, ModuleRegistry, ProjectView, ReadChangesError, ViewChanges};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;
use uuid::Uuid;

/// Carries build requests to a [`Replica`], whose replies the host hands to [`ModelCache::land`].
pub trait Remote: Send + Sync + std::fmt::Debug {
    /// Sends `request` to the replica, which answers it under the same `id`.
    fn send(&self, id: u64, request: Vec<u8>);

    /// Sends `request` for the lines of a view to the replica, whose [`Replica::lines`] takes it. The
    /// host hands the answer to [`ModelCache::land_lines`] under the same `id`.
    fn draw(&self, id: u64, request: Vec<u8>);

    /// Tells the replica that nobody wants the lines asked for as `id` any more.
    fn forget(&self, id: u64);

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
        let mut sent = self.sent();
        let changes = view.changes_since(sent.as_deref()).to_bytes();
        *sent = Some(Arc::clone(view));
        drop(sent);
        let mut message = Vec::with_capacity(8 + changes.len() + question.len());
        message.extend_from_slice(&(changes.len() as u64).to_le_bytes());
        message.extend_from_slice(&changes);
        message.extend_from_slice(question);
        message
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
                next_id: AtomicU64::new(0),
                abandoned: AtomicBool::new(false),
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
        let request = self.dispatch(view, key);
        running.insert(key, crate::background::Running::sent(view, request));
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

    fn dispatch(&self, view: &Arc<ProjectView>, key: (DataId, Build)) -> u64 {
        let link = self
            .remote
            .as_ref()
            .expect("only a remote cache sends requests");
        let question = serde_json::to_vec(&(key, self.listed_halts()))
            .expect("ids and halts serialize to JSON");
        let request = link.message(view, &question);
        let id = link.next_request();
        link.remote.send(id, request);
        id
    }

    /// Takes the replica's reply to request `id`, `None` when the replica
    /// failed on it. A failed replica must be replaced by a new one before
    /// this is called, which then receives every request still waiting. A
    /// reply that can't be read replaces the replica here.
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
        let (walking, released) = (run.walking(), run.released());
        let (view, mut next) = run.into_views();
        // A copy opened since may show the state a released build made.
        let unwanted = released && !next.as_ref().is_some_and(|next| next.is_read_only_copy());
        let taken =
            reply.is_some_and(|reply| unwanted || self.insert_reply(&view, key, reply).is_ok());
        if !taken {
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
    /// The build it served failed with it, unless it was also working out lines, which may be what
    /// ended it. Then they are cut off and the builds sent again.
    pub fn replica_died(&self) {
        let drawing = self.cut_off_lines();
        let served = served(&self.running()).and_then(Running::request);
        match served.filter(|_| !drawing) {
            Some(id) => {
                self.land(id, None);
            }
            None => self.resend_waiting(),
        }
    }

    /// Ends the replica while a request for `data` waits, and sends every
    /// request again to a new one, without the step the one it served
    /// walked, or without that request when it walked none or a read only
    /// copy asked for it last. A build only closed copies asked for goes too,
    /// and what waits behind it counts as served.
    pub(crate) fn stop_remote(&self, link: &Link, data: DataId) {
        let mut running = self.running();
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
        link.remote.restart();
        self.resend_waiting();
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
        }
        self.running().retain(|_, run| run.request().is_none());
        self.cut_off_lines();
        self.notify_landed();
    }

    pub(crate) fn asked_lines(&self) -> MutexGuard<'_, HashMap<u64, Weak<Answer>>> {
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
        }
        let mut running = self.running();
        running.retain(|key, run| !key.1.is_others() && run.skip_released());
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

/// A replica of a project that builds what a [`ModelCache::remote`] asks for.
#[derive(Debug)]
pub struct Replica {
    view: Option<Arc<ProjectView>>,
    cache: ModelCache,
    /// Hears the step each walk starts, and `None` once it ended.
    report: Option<fn(Option<PartStep>)>,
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

    /// Applies the changes of `request` and builds what it asks for, the reply for [`ModelCache::land`].
    ///
    /// # Errors
    /// Returns [`ServeError`] when the request is not one [`ModelCache::remote`] sends.
    pub fn serve(&mut self, request: &[u8], reg: &ModuleRegistry) -> Result<Vec<u8>, ServeError> {
        let (view, question) = self.read(request, reg)?;
        let (key, halts): ((DataId, Build), Vec<(PartStep, Halt)>) =
            serde_json::from_slice(question)?;
        self.leave_out(halts);
        let _ = self.build(&view, key);
        let mut writer = Writer::new();
        let mut landed = Vec::new();
        self.collect(key, &view, &mut writer, &mut landed);
        Ok(writer.finish(&landed)?)
    }

    /// Applies the changes of `request`, giving the view it was made on and what it asks.
    pub(crate) fn read<'a>(
        &mut self,
        request: &'a [u8],
        reg: &ModuleRegistry,
    ) -> Result<(Arc<ProjectView>, &'a [u8]), ServeError> {
        let (length, rest) = request.split_first_chunk::<8>().ok_or(ServeError::Short)?;
        let length = usize::try_from(u64::from_le_bytes(*length)).map_err(|_| ServeError::Short)?;
        let (changes, question) = rest.split_at_checked(length).ok_or(ServeError::Short)?;
        let changes = ViewChanges::from_bytes(changes, reg)?;
        let view = Arc::new(changes.apply(self.view.take().map(Arc::unwrap_or_clone), reg));
        self.view = Some(Arc::clone(&view));
        self.cache.retain(&view);
        Ok((view, question))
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
            .entry(view, key.0, key.1, &ParameterOverrides::new(), &chain)
            .value
            .ok()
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
