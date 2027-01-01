//! Builds that run away from the thread asking for them, while the model built last stands in.

use crate::building::Building;
use crate::inputs::Chain;
use crate::reads::Read;
use crate::PartStep;
use crate::{Build, Built, Found, Kinds, ModelCache, Shown};
use assembly_module::build::SourceError;
use assembly_module::flexible::PlacedWith;
use assembly_module::session::DraftItem;
use assembly_module::AssemblyModule;
use modeling_module::inputs::Halt;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::session_data::Splice;
use modeling_module::transfer::Held;
use modeling_module::ModelingModule;
use project::{
    AccessRecorder, CacheValidator, DataId, ProjectSource, ProjectView, TrackedProjectView,
    WritesState,
};
use std::collections::HashSet;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use web_time::{Duration, Instant};

/// How long the first caller asking for a new state waits for its build before taking the stand-in.
const WAIT: Duration = Duration::from_millis(16);

/// How long the first build of a data runs where asked before an empty model stands in, when it may run away.
const FIRST_WAIT: Duration = Duration::from_millis(100);

/// How long [`ModelCache::built_soon`] and [`ModelCache::shown_soon`] wait for a background build before saying it still builds.
pub const SOON_WAIT: Duration = Duration::from_secs(1);

/// How long the build of a draft somebody else has open may run on once it is in the way: of the
/// user's own builds in a replica, or of the state of the draft after it.
const OTHERS_WAIT: Duration = Duration::from_secs(1);

/// Runs builds away from the thread asking for them.
pub trait Background: Send + Sync + std::fmt::Debug {
    /// Runs `build` on another thread.
    fn spawn(&self, build: Box<dyn FnOnce() + Send>);
    /// Runs `walk`, which nobody waits for yet, on another thread behind those of [`Self::spawn`].
    fn spawn_behind(&self, walk: Box<dyn FnOnce() + Send>) {
        self.spawn(walk);
    }
    /// Readies `model` further on the thread that built it, once the cache triangulated it and before anyone can take it.
    fn prepare(&self, _model: &BuiltModel) {}
    /// Says a build landed, on the thread that built it.
    fn landed(&self);

    /// Frees the builds the cache let go of, best away from the thread asking for it.
    fn discard(&self, dropped: Box<dyn Send>) {
        drop(dropped);
    }

    /// Readies a thread a build started to build the sources of an assembly at once, on that thread.
    fn started(&self) {}

    /// Whether the first build of a data runs away too, with an empty model
    /// standing in once it takes longer than a tenth of a second.
    fn first_away(&self) -> bool {
        false
    }
}

/// A build that panicked, which never runs again while what it read holds.
#[derive(Debug)]
pub struct Failed {
    view: Arc<ProjectView>,
    validator: CacheValidator,
    /// Whether [`ModelCache::take_failure`] reported it.
    noticed: bool,
}

impl Failed {
    pub(crate) fn record(
        kinds: &Kinds,
        key: (DataId, Build),
        tracked: &TrackedProjectView,
        recorder: &AccessRecorder,
    ) -> Self {
        if !key.1.is_others() {
            Self::read_sources(kinds, key, tracked);
        }
        Self {
            view: Arc::clone(tracked.untracked()),
            validator: recorder.freeze(),
            noticed: false,
        }
    }

    /// A failed assembly has no completed source entries to check. Keep its reachable inputs
    /// instead, even when it stopped before reading them all.
    fn read_sources(kinds: &Kinds, key: (DataId, Build), tracked: &TrackedProjectView) {
        let view = tracked.untracked();
        let Some(assembly) = view.open_data_by_id::<AssemblyModule>(key.0) else {
            return;
        };
        let mut pending = view.references(key.0);
        if key.1.shown() {
            if let Some(DraftItem::Instance(instance)) = assembly.session_data.shown().draft {
                pending.push(instance.source);
            }
        }
        if let Some(edited) = key.1.showing() {
            Read::Session(edited).repeat(tracked, kinds);
        }
        let mut seen = HashSet::from([key.0]);
        while let Some(source) = pending.pop() {
            if !seen.insert(source) {
                continue;
            }
            Read::Data(source).repeat(tracked, kinds);
            Read::Outer(source).repeat(tracked, kinds);
            if let Some(part) = view.open_data_by_id::<ModelingModule>(source) {
                for file in ModelingModule::files(part.persistent) {
                    Read::Attachment(file).repeat(tracked, kinds);
                }
            }
            pending.extend(view.references(source));
        }
    }

    /// Keep a failure until the data, a source or the shown session changes. A draft somebody
    /// else has open waits for that draft to change, so edits don't build it over and over.
    pub(crate) fn on(kinds: &Kinds, view: &Arc<ProjectView>, key: (DataId, Build)) -> Self {
        let (tracked, recorder) = TrackedProjectView::new(Arc::clone(view));
        // The overrides of the instance a part is edited in come from its assembly.
        if let Build::InPlace { host, .. } = key.1 {
            Read::Data(host).repeat(&tracked, kinds);
        }
        if !key.1.is_others() {
            Read::Data(key.0).repeat(&tracked, kinds);
        }
        if key.1.reads_session() {
            Read::Session(key.0).repeat(&tracked, kinds);
        }
        Self::record(kinds, key, &tracked, &recorder)
    }

    /// Whether it happened while looking at a read only copy.
    pub(crate) fn on_copy(&self) -> bool {
        self.view.is_read_only_copy()
    }

    /// Whether the build fails on `view` too. What looking at a read only copy stopped says nothing
    /// about the project or another copy.
    pub(crate) fn holds(&self, kinds: &Kinds, key: (DataId, Build), view: &ProjectView) -> bool {
        self.view.is_same_source_as(view)
            && crate::holds_alone(kinds, &self.view, &self.validator, key, view)
    }
}

/// How far a build running in the background got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// When the build started.
    pub since: Instant,
    /// The step it walks, `None` outside a walk.
    pub step: Option<PartStep>,
    /// How many parts of a replica's answer the page took in, of how many, `None` before the
    /// first and for an answer of one part.
    pub taken: Option<(usize, usize)>,
}

/// A build running in the background.
#[derive(Debug)]
pub struct Running {
    pub(crate) view: Arc<ProjectView>,
    /// The newest view asked for while it runs, built next unless the build holds on it.
    next: Option<Arc<ProjectView>>,
    /// The newest view each read only copy asked for while it runs, which [`ModelCache::stop`]
    /// stops it for too.
    copies: Vec<Arc<ProjectView>>,
    /// The request a replica builds it under, `None` on a thread.
    request: Option<u64>,
    /// When the build of `view` started.
    since: Instant,
    walking: Arc<Mutex<Option<PartStep>>>,
    /// What came of a replica's answer, with the models the request named as held here.
    pub(crate) taken: crate::remote::Taken,
    /// Whether the replica sent all of its answer and went on.
    pub(crate) answered: bool,
    /// Its number among the builds [`ModelCache`] started on threads.
    run: u64,
    /// The replica builds it for what no tab shows any more, so nothing takes the result.
    released: bool,
    /// Its thread ends the build at the next step, since nothing takes the result.
    ended: bool,
}

impl Running {
    fn new(view: &Arc<ProjectView>, request: Option<u64>, run: u64) -> Self {
        Self {
            view: Arc::clone(view),
            next: None,
            copies: Vec::new(),
            request,
            since: Instant::now(),
            walking: Arc::default(),
            taken: crate::remote::Taken::default(),
            answered: false,
            run,
            released: false,
            ended: false,
        }
    }

    pub(crate) fn sent(view: &Arc<ProjectView>, request: u64, held: Held) -> Self {
        Self {
            taken: crate::remote::Taken::beside(held),
            ..Self::new(view, Some(request), 0)
        }
    }

    /// Notes `view` for after the build, unless it is the one built to its end.
    pub(crate) fn ask(&mut self, view: &Arc<ProjectView>) {
        if !self.ended && Arc::ptr_eq(&self.view, view) {
            self.released = false;
            return;
        }
        if view.is_read_only_copy() {
            self.copies.retain(|asked| !asked.is_same_source_as(view));
            self.copies.push(Arc::clone(view));
        }
        self.next = Some(Arc::clone(view));
    }

    /// The view asked for last.
    pub(crate) fn newest(&self) -> &Arc<ProjectView> {
        self.next.as_ref().unwrap_or(&self.view)
    }

    /// Every view of a read only copy that asked for it.
    fn asked_by_copies(&self) -> impl Iterator<Item = &Arc<ProjectView>> {
        std::iter::once(&self.view)
            .filter(|view| view.is_read_only_copy())
            .chain(&self.copies)
    }

    /// Whether the read only copy `view` asked for it.
    fn asked_by_copy(&self, view: &ProjectView) -> bool {
        self.asked_by_copies()
            .any(|copy| copy.is_same_source_as(view))
    }

    pub(crate) const fn request(&self) -> Option<u64> {
        self.request
    }

    /// Whether it runs so long that it makes way.
    pub(crate) fn is_long(&self) -> bool {
        self.since.elapsed() >= OTHERS_WAIT
    }

    pub(crate) const fn released(&self) -> bool {
        self.released
    }

    /// Whether someone waits for its result or for the view built after it.
    pub(crate) const fn wanted(&self) -> bool {
        !(self.released || self.ended) || self.next.is_some()
    }

    /// Leaves out the view of a released build for the one asked for after it, `false` for none.
    pub(crate) fn skip_released(&mut self) -> bool {
        if !self.released {
            return true;
        }
        let Some(next) = self.next.take() else {
            return false;
        };
        self.view = next;
        self.released = false;
        self.restart();
        true
    }

    pub(crate) fn resend(&mut self, request: u64, held: Held) {
        self.request = Some(request);
        self.taken = crate::remote::Taken::beside(held);
        self.answered = false;
        self.restart();
    }

    fn restart(&mut self) {
        self.since = Instant::now();
        self.ended = false;
        self.note(None);
    }

    pub(crate) fn note(&self, step: Option<PartStep>) {
        *self.walking.lock().unwrap_or_else(PoisonError::into_inner) = step;
    }

    pub(crate) fn walking(&self) -> Option<PartStep> {
        *self.walking.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn into_views(self) -> (Arc<ProjectView>, Option<Arc<ProjectView>>) {
        (self.view, self.next)
    }
}

impl ModelCache {
    /// Builds and shows in the background through `background`, while the
    /// model built last stands in.
    #[must_use]
    pub fn in_background(kinds: Kinds, background: Arc<dyn Background>) -> Self {
        Self {
            background: Some(background),
            ..Self::new(kinds)
        }
    }

    /// Like [`Self::shown`], but while the build runs in the background, the
    /// model built last as the session shows it, else as built to its end.
    /// Only the first build of `data` blocks.
    #[must_use]
    pub fn shown_ready(self: &Arc<Self>, view: &Arc<ProjectView>, data: DataId) -> Option<Shown> {
        self.ready_shown(view, data, None).map(|(found, _)| found)
    }

    /// Like [`Self::shown_ready`], with the overrides of the instance at `placed` for a part
    /// edited in place, but `None` while the model on `view` is not built: none stands in.
    #[must_use]
    pub fn shown_built(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
        placed: Option<crate::Placed>,
    ) -> Option<Shown> {
        let build = placed.and_then(|placed| crate::placed_build(view, data, placed, false));
        let (shown, reads) = self.ready_shown(view, data, build)?;
        reads.is_some().then_some(shown)
    }

    /// Like [`Self::built`], but while the build runs in the background, the
    /// entry built last for `data`. Only the first build of `data` blocks.
    #[must_use]
    pub fn built_ready(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Option<Arc<BuiltModel>> {
        self.committed_ready(view, data)
            .map(|shown| Arc::clone(shown.model()))
    }

    /// Like [`Self::built_ready`], with what the build made besides the model.
    #[must_use]
    pub fn committed_ready(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Option<Shown> {
        let key = (data, Build::Built);
        let stand_in = || self.last_used(view, key);
        let (found, _) = self.ready(view, key, stand_in);
        found.value.ok()
    }

    /// Like [`Self::built_ready`], but up to the rollback bar of the session of the part `data`.
    /// An open draft is left out.
    #[must_use]
    pub fn rolled_back_ready(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Option<Arc<BuiltModel>> {
        let build = crate::rolled_back_build(view, data);
        let (shown, _) = self.ready_shown(view, data, Some(build))?;
        Some(Arc::clone(shown.model()))
    }

    /// The part `data` built to its end with its open draft spliced in and its own values, as
    /// placed behind it edited in place, `None` without a draft. While the build runs in the
    /// background, the one built last stands in, `None` before the first lands.
    #[must_use]
    pub fn drafted_ready(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Option<Arc<BuiltModel>> {
        let key = (data, crate::drafted_build(view, data));
        if key.1 != Build::Drafted {
            return None;
        }
        let (found, _) = self.ready(view, key, || self.last_used(view, key));
        found.value.ok().map(|shown| Arc::clone(shown.model()))
    }

    /// Whether no build runs in the background.
    #[must_use]
    pub fn idle(&self) -> bool {
        !self.running().values().any(Running::wanted)
    }

    /// Whether a build of `data` runs in the background, leaving out those of drafts others have open.
    #[must_use]
    pub fn building(&self, data: DataId) -> bool {
        self.running()
            .iter()
            .any(|((running, build), run)| *running == data && run.wanted() && !build.is_others())
    }

    /// Whether the model of `data` as `view` shows it is built, so [`Self::shown_ready`] gives it
    /// and no stand-in, starting no build. Stays `false` once its build was stopped or failed.
    #[must_use]
    pub fn shown_landed(&self, view: &Arc<ProjectView>, data: DataId) -> bool {
        let build = crate::shown_build(&self.kinds, view, data);
        build.is_none_or(|build| self.has_landed(view, (data, build)))
    }

    /// Like [`Self::shown_landed`], for the part `data` edited in place at `placed`.
    #[must_use]
    pub fn placed_landed(
        &self,
        view: &Arc<ProjectView>,
        data: DataId,
        placed: crate::Placed,
    ) -> bool {
        self.foreground(view, data, Some(placed))
            .is_none_or(|build| self.has_landed(view, (data, build)))
    }

    /// The model the viewport draws, with the instance's overrides when they apply.
    fn foreground(
        &self,
        view: &ProjectView,
        data: DataId,
        placed: Option<crate::Placed>,
    ) -> Option<Build> {
        placed
            .and_then(|at| crate::placed_build(view, data, at, false))
            .or_else(|| crate::shown_build(&self.kinds, view, data))
    }

    fn has_landed(&self, view: &Arc<ProjectView>, key: (DataId, Build)) -> bool {
        let generation = self.generation();
        let answered = self
            .answers()
            .get(&key)
            .filter(|answer| answer.generation == generation && Arc::ptr_eq(&answer.view, view))
            .and_then(|answer| Some(answer.shown.as_ref()?.1.is_some()));
        answered.unwrap_or_else(|| self.cached(view, key).is_some())
    }

    /// Whether `model` is the kept build of `data` as `view` shows it.
    #[must_use]
    pub fn is_shown(&self, model: &Arc<BuiltModel>, view: &ProjectView, data: DataId) -> bool {
        let Some(build) = crate::shown_build(&self.kinds, view, data) else {
            return false;
        };
        let valid = crate::valid(
            &self.kinds,
            &self.lock(),
            (data, build),
            view,
            &mut std::collections::HashMap::new(),
        );
        valid.is_some_and(|(_, built)| built.is_ok_and(|shown| Arc::ptr_eq(shown.model(), model)))
    }

    /// Whether the first model of `data` still builds in the background, an empty model standing in.
    #[must_use]
    pub fn first_building(&self, data: DataId) -> bool {
        self.building(data)
            && [Build::Built, Build::Shown]
                .into_iter()
                .all(|build| !self.lock().contains_key(&(data, build)))
    }

    /// How far the background build of `data` as `view` shows it got,
    /// `None` while none runs. A replica's build names the step the replica
    /// walks, also for another request it serves first.
    #[must_use]
    pub fn progress(&self, view: &ProjectView, data: DataId) -> Option<Progress> {
        self.progress_at(view, data, None)
    }

    /// Like [`Self::progress`], for the foreground model while editing in place.
    #[must_use]
    pub fn progress_at(
        &self,
        view: &ProjectView,
        data: DataId,
        placed: Option<crate::Placed>,
    ) -> Option<Progress> {
        let key = (data, self.foreground(view, data, placed)?);
        let running = self.running();
        // History shows no notice of a live build, which its Stop leaves alone.
        let shows = |run: &Running| !view.is_read_only_copy() || run.asked_by_copy(view);
        let run = (running.get(&key)).filter(|run| run.wanted() && shows(run))?;
        let since = run.since;
        let served = run.request().map(|_| {
            crate::remote::served_entry(&running)
                .filter(|(served, _)| !served.1.beside())
                .and_then(|(_, served)| served.walking())
        });
        let walking = run.walking();
        let taken = run.taken.progress();
        let view = Arc::clone(&run.view);
        drop(running);
        // The threads it started and the builds it waits for walk for it too.
        let step = served.unwrap_or_else(|| {
            self.building
                .named_step(key, &view)
                .map(|(step, _)| step)
                .or(walking)
        });
        Some(Progress { since, step, taken })
    }

    /// Stops what the tab shows. A History point can wait behind a live build on
    /// the replica. Only the point may fail, whichever request the replica serves.
    pub fn stop_shown(self: &Arc<Self>, view: &ProjectView, data: DataId) {
        if !view.is_read_only_copy() {
            self.stop(data);
            return;
        }
        let stopped: Vec<_> = self
            .running()
            .extract_if(|(id, build), run| {
                *id == data && !build.is_others() && run.wanted() && run.asked_by_copy(view)
            })
            .collect();
        for (key, run) in &stopped {
            if !key.1.beside() {
                self.stop_for_copies(*key, run);
            }
        }
        self.drop_runs(stopped);
    }

    /// Release all detached requests before restarting a replica, so none is resent.
    fn drop_runs(&self, stopped: Vec<((DataId, Build), Running)>) {
        if stopped.is_empty() {
            return;
        }
        let mut restart = false;
        for (key, run) in stopped {
            if run.request().is_some() {
                restart |= !run.answered;
            } else {
                self.let_go(key, &run.view);
            }
        }
        if restart {
            self.restart_remote();
        }
        self.notify_landed();
        if let Some(background) = &self.background {
            background.landed();
        }
    }

    /// Stops the background builds of `data`, or for a replica the build it
    /// serves while `data` waits. A fresh build replaces each one that walked
    /// a step, leaving that step out for as long as its values stay the same,
    /// the others fail until their data changes. The build before a draft is
    /// dropped instead, leaving out no step, and one of a read only copy fails
    /// without leaving out any, since looking at the copy must not change what
    /// the project builds to. A build on a thread keeps running unseen until
    /// its kernel call returns.
    pub fn stop(self: &Arc<Self>, data: DataId) {
        if let Some(link) = self.remote.as_ref().filter(|link| !link.abandoned()) {
            self.stop_remote(link, data);
            return;
        }
        let Some(background) = self.background.clone() else {
            return;
        };
        let stopped: Vec<_> = self
            .running()
            .extract_if(|(running, build), _| *running == data && !build.is_others())
            .collect();
        if stopped.is_empty() {
            return;
        }
        // A walk a stopped build holds keeps every later walk from keeping its steps.
        self.walks().retain(|_, walk| walk.is_free());
        for (key, run) in stopped {
            let named = self.building.named_step(key, &run.view);
            let step = named.map(|(step, _)| step).or_else(|| run.walking());
            self.building
                .let_go(key, &run.view, named.and_then(|(_, owner)| owner));
            self.drop_notes_let_go();
            if key.1.before_draft() {
                continue;
            }
            if run.newest().is_read_only_copy() {
                self.stop_for_copies(key, &run);
            } else if let Some(step) = step {
                self.halts().insert(step, Halt::Stopped);
                self.request(run.newest(), key, Arc::clone(&background));
            } else {
                self.note_failed(key, Failed::on(&self.kinds, &run.view, key));
            }
        }
        self.notify_landed();
        background.landed();
    }

    /// Notes `run` of `key` as failed for every read only copy that asked for it, as each would
    /// start it again on its own.
    pub(crate) fn stop_for_copies(&self, key: (DataId, Build), run: &Running) {
        for view in run.asked_by_copies() {
            self.note_failed(key, Failed::on(&self.kinds, view, key));
        }
    }

    /// Notes `failed` in place of the last failure of `key` in the same project or copy.
    pub(crate) fn note_failed(&self, key: (DataId, Build), failed: Failed) {
        let mut noted = self.failed();
        let of_key = noted.entry(key).or_default();
        of_key.retain(|other| !other.view.is_same_source_as(&failed.view));
        of_key.push(failed);
        drop(noted);
    }

    /// Whether the build of `key` failed and does so on `view` too.
    pub(crate) fn fails(&self, view: &ProjectView, key: (DataId, Build)) -> bool {
        let holds = |failed: &Failed| failed.holds(&self.kinds, key, view);
        self.failed()
            .get(&key)
            .is_some_and(|noted| noted.iter().any(holds))
    }

    /// Drops the builds of `data` as its session shows it and before its draft, for a draft closed
    /// unaccepted, without leaving out any step. A build on a thread keeps
    /// running unseen until its kernel call returns, a replica is replaced.
    pub fn drop_shown(self: &Arc<Self>, data: DataId) {
        let previews = self
            .running()
            .extract_if(|(id, build), _| {
                *id == data
                    && (build.before_draft()
                        || matches!(build, Build::Shown | Build::InPlace { .. }))
            })
            .collect();
        self.drop_runs(previews);
    }

    /// Lets go of the build of `key` at `view` on a thread, which then keeps nothing it builds.
    fn let_go(&self, key: (DataId, Build), view: &Arc<ProjectView>) {
        self.building.let_go(key, view, None);
        self.drop_notes_let_go();
        self.walks().retain(|_, walk| walk.is_free());
    }

    /// Ends the builds of drafts somebody else had open that `view` shows no more. A replica's
    /// builds on unless it is in the way, see [`Self::make_way`].
    pub(crate) fn end_others(&self, view: &ProjectView) {
        if !self.running().keys().any(|key| key.1.is_others()) {
            return;
        }
        self.make_way(view);
        if view.is_read_only_copy() {
            return;
        }
        let mut ended = Vec::new();
        for (key, run) in self.running().iter_mut() {
            let gone = |id| crate::OthersDraft::of(view, key.0, id).is_none();
            if run.request.is_none() && matches!(key.1, Build::Others(id) if gone(id)) {
                run.next = None;
                run.ended = true;
                ended.push((*key, Arc::clone(&run.view)));
            }
        }
        for (key, at) in ended {
            self.end_walk(key, &at);
        }
    }

    /// Lets the thread building `key` at `view` end at its next step and go on with what waits for it.
    fn end_walk(&self, key: (DataId, Build), view: &Arc<ProjectView>) {
        self.building.let_go(key, view, None);
        self.drop_notes_let_go();
    }

    /// Ends the running builds that are `gone` as nothing shows them any more, and starts none
    /// waiting for one. A replica builds what it was asked to its end.
    pub(crate) fn end_unshown(&self, gone: impl Fn(&(DataId, Build)) -> bool) {
        let mut running = self.running();
        for (_, run) in running.iter_mut().filter(|(key, _)| gone(key)) {
            run.next = None;
            run.copies.clear();
            run.released = true;
        }
        let ended: Vec<_> = running
            .extract_if(|key, run| gone(key) && run.request().is_none())
            .collect();
        drop(running);
        for (key, run) in &ended {
            self.let_go(*key, &run.view);
        }
        if !ended.is_empty() {
            self.notify_landed();
        }
    }

    /// Ends the builds running for read only copies and starts none waiting for one. A replica
    /// builds what it was asked to its end, since a new one would build everything again.
    pub(crate) fn end_copies(self: &Arc<Self>) {
        let mut running = self.running();
        for run in running.values_mut() {
            run.next.take_if(|next| next.is_read_only_copy());
            run.copies.clear();
            run.released |= run.view.is_read_only_copy();
        }
        let ended: Vec<_> = running
            .extract_if(|_, run| run.released && run.request().is_none())
            .collect();
        drop(running);
        let Some(background) = self.background.as_ref().filter(|_| !ended.is_empty()) else {
            return;
        };
        for (key, run) in ended {
            self.let_go(key, &run.view);
            if let Some(next) = &run.next {
                self.request(next, key, Arc::clone(background));
            }
        }
        self.notify_landed();
        background.landed();
    }

    /// The shown model of `data`, or its `build` in its place, with every read it depends on,
    /// `None` for the reads of a stand-in for a build still running.
    pub(crate) fn ready_shown(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
        build: Option<Build>,
    ) -> crate::ShownReads {
        let shown = crate::shown_build(&self.kinds, view, data)?;
        let key = (data, build.unwrap_or(shown));
        let generation = self.generation();
        if let Some(answer) = self
            .answers()
            .get(&key)
            .filter(|answer| answer.generation == generation && Arc::ptr_eq(&answer.view, view))
        {
            return answer.shown.clone();
        }
        let shown = self.ready_shown_now(view, key, shown);
        self.answers().insert(
            key,
            crate::Answer {
                view: Arc::clone(view),
                generation,
                shown: shown.clone(),
            },
        );
        shown
    }

    /// [`Self::ready_shown`] of `key`, checking the kept builds again. Its data shows as `shown`.
    fn ready_shown_now(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        key: (DataId, Build),
        shown: Build,
    ) -> crate::ShownReads {
        let data = key.0;
        // A host's own builds still show the instance edited in front of it, so none stands in.
        let other = match key.1 {
            Build::Shown | Build::Drafted | Build::DraftedOverridden(_) | Build::Around { .. } => {
                Some(Build::Built)
            }
            Build::Hosting { .. } | Build::Others(_) | Build::Between => None,
            // The part's own values stand in until the instance's land.
            Build::InPlace { .. } => Some(shown),
            Build::Built | Build::BeforeDraft | Build::RolledBack | Build::Overridden(_) => {
                Some(Build::Shown)
            }
        };
        let stand_in = || {
            let value = self
                .last_used(view, key)
                .or_else(|| self.last_used(view, (data, other?)));
            value.map(|value| value.map(|shown| self.as_drafted(view, data, shown)))
        };
        let (found, settled) = self.ready(view, key, stand_in);
        let shown = found.value.ok()?;
        Some((shown, settled.then_some(found.reads)))
    }

    /// The part built up to its open draft, tracking its reads through
    /// `view` like [`Self::shown_tracked`]. `None` without a draft, and while
    /// the shown build or this one runs in the background.
    #[must_use]
    pub fn before_draft_tracked(
        self: &Arc<Self>,
        view: &TrackedProjectView,
        data: DataId,
    ) -> Option<Arc<BuiltModel>> {
        self.before_draft_placed_tracked(view, data, None)
    }

    /// Like [`Self::before_draft_tracked`], with the overrides of the instance at `placed` for
    /// a part edited in place.
    #[must_use]
    pub fn before_draft_placed_tracked(
        self: &Arc<Self>,
        view: &TrackedProjectView,
        data: DataId,
        placed: Option<crate::Placed>,
    ) -> Option<Arc<BuiltModel>> {
        Read::Data(data).repeat(view, &self.kinds);
        Read::Session(data).repeat(view, &self.kinds);
        if let Some(placed) = placed {
            Read::Data(placed.host).repeat(view, &self.kinds);
        }
        let key = before_draft_key(view.untracked(), data, placed)?;
        let shown = match key.1 {
            Build::InPlace { host, instance, .. } => Build::InPlace {
                host,
                instance,
                before_draft: false,
            },
            _ => Build::Shown,
        };
        // Starting after the shown build lets this one resume the walk that build keeps.
        let found = if self.running().contains_key(&(data, shown)) {
            self.cached(view.untracked(), key)
        } else {
            let (found, settled) =
                self.ready(view.untracked(), key, || Some(Err(SourceError::Missing)));
            settled.then_some(found)
        };
        let Some(found) = found else {
            view.mark_unsettled();
            return None;
        };
        for read in found.reads.iter() {
            read.repeat(view, &self.kinds);
        }
        self.track_left_out(view);
        found.value.ok().map(|shown| Arc::clone(shown.model()))
    }

    /// The part `data` up to the draft `id` somebody else has open in it, or what that draft changes
    /// of the assembly `data`, making its reads through `view` like [`Self::shown_tracked`]. Never waits for a build: the one built last stands
    /// in, `None` before the first lands and while `data` lacks what the draft goes to.
    #[must_use]
    pub fn others_tracked(
        self: &Arc<Self>,
        view: &TrackedProjectView,
        data: DataId,
        id: uuid::Uuid,
    ) -> Option<Arc<BuiltModel>> {
        Read::Data(data).repeat(view, &self.kinds);
        let key = (data, Build::Others(id));
        let now = view.untracked();
        crate::OthersDraft::of(now, data, id)?;
        // A page whose replica never ran builds its own models itself, but no picture of others.
        if self
            .remote
            .as_ref()
            .is_some_and(crate::remote::Link::abandoned)
        {
            return None;
        }
        let found = self.cached(now, key).or_else(|| {
            (!self.builds_away())
                .then(|| self.entry(now, data, key.1, PlacedWith::NOTHING, &Chain::default()))
        });
        let Some(found) = found else {
            if self.fails(now, key) {
                return None;
            }
            match self.background.clone() {
                Some(background) => {
                    self.request(now, key, background);
                }
                None => self.send(now, key),
            }
            view.mark_unsettled();
            let last = self.last_used(now, key)?.ok()?;
            return Some(Arc::clone(last.model()));
        };
        for read in found.reads.iter() {
            read.repeat(view, &self.kinds);
        }
        self.track_left_out(view);
        found.value.ok().map(|shown| Arc::clone(shown.model()))
    }

    /// The part built up to its open draft once that build landed, starting none, with the
    /// overrides of the instance at `placed` for a part edited in place.
    #[must_use]
    pub fn before_draft_placed_ready(
        &self,
        view: &ProjectView,
        data: DataId,
        placed: Option<crate::Placed>,
    ) -> Option<Arc<BuiltModel>> {
        let found = self.cached(view, before_draft_key(view, data, placed)?)?;
        found.value.ok().map(|shown| Arc::clone(shown.model()))
    }

    /// `shown` without the preview of a draft `view` no longer has.
    fn as_drafted(&self, view: &ProjectView, data: DataId, shown: Shown) -> Shown {
        let Some(part) = view.open_data_by_id::<ModelingModule>(data) else {
            return shown;
        };
        let model = shown.model();
        if part.session_data.draft.is_some() || model.preview.is_none() {
            return shown;
        }
        let mut closed = self.closed();
        if let Some((copied, copy)) = closed.get(&data) {
            if copied.same(&shown) {
                return copy.clone();
            }
        }
        let copy = Shown::new(Arc::new(BuiltModel {
            preview: None,
            ..(**model).clone()
        }));
        closed.insert(data, (shown, copy.clone()));
        copy
    }

    /// The valid entry at `key`, else `stand_in` while a background build
    /// makes it. `false` when standing in.
    fn ready(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        key: (DataId, Build),
        stand_in: impl FnOnce() -> Option<Built>,
    ) -> (Found, bool) {
        if let Some(found) = self.cached(view, key) {
            return (found, true);
        }
        let build_here = || {
            (
                self.entry(view, key.0, key.1, PlacedWith::NOTHING, &Chain::default()),
                true,
            )
        };
        if !self.builds_away() {
            return build_here();
        }
        let (stand_in, wait) = match stand_in() {
            Some(stand_in) => (stand_in, WAIT),
            None if self.first_away() => (empty(&self.kinds, view, key.0), FIRST_WAIT),
            None => return build_here(),
        };
        if !self.fails(view, key) {
            match self.background.clone() {
                Some(background) => {
                    if self.request(view, key, background) {
                        if let Some(found) = self.wait(view, key, wait) {
                            return (found, true);
                        }
                    }
                }
                None => self.send(view, key),
            }
        }
        let found = Found {
            value: stand_in,
            looped: false,
            reads: Arc::from([]),
        };
        (found, false)
    }

    /// Starts building `key` on `view`, or notes `view` for after the
    /// running build. `true` when it started one.
    pub(crate) fn request(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        key: (DataId, Build),
        background: Arc<dyn Background>,
    ) -> bool {
        let mut running = self.running();
        if let Some(run) = running.get_mut(&key) {
            run.ask(view);
            let changed = |id| {
                crate::OthersDraft::of(&run.view, key.0, id)
                    != crate::OthersDraft::of(view, key.0, id)
            };
            if matches!(key.1, Build::Others(id) if run.is_long() && changed(id)) {
                run.ended = true;
                let at = Arc::clone(&run.view);
                drop(running);
                self.end_walk(key, &at);
            }
            return false;
        }
        let run = Running::new(
            view,
            None,
            self.runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        );
        let (number, walking) = (run.run, Arc::clone(&run.walking));
        running.insert(key, run);
        drop(running);
        let (cache, view) = (Arc::clone(self), Arc::clone(view));
        let spawner = Arc::clone(&background);
        spawner.spawn(Box::new(move || {
            cache.run(view, key, &*background, number, &walking);
        }));
        true
    }

    /// Builds `key` on `view`, then on the newest view asked for meanwhile,
    /// until no one waits for another or [`Self::stop`] stopped build `number`.
    fn run(
        &self,
        mut view: Arc<ProjectView>,
        key: (DataId, Build),
        background: &dyn Background,
        number: u64,
        walking: &Arc<Mutex<Option<PartStep>>>,
    ) {
        loop {
            let walking = Arc::clone(walking);
            let chain = Chain::reporting(Arc::new(move |step| {
                *walking.lock().unwrap_or_else(PoisonError::into_inner) = step;
            }));
            // `entry` notes the failure, the thread only lives on to land it.
            let _ = std::panic::catch_unwind(AssertUnwindSafe(|| {
                Building::keeping_only(|| {
                    let _claim = self.building.claim_after_others(key, &view);
                    // It may have been let go of before the claim, which ends it from here on.
                    let current = self.running().get(&key).map(|run| (run.run, run.ended));
                    if current == Some((number, false)) {
                        self.entry(&view, key.0, key.1, PlacedWith::NOTHING, &chain);
                    }
                });
            }));
            let mut running = self.running();
            let Some(run) = running.get_mut(&key).filter(|run| run.run == number) else {
                return;
            };
            let next = run
                .next
                .take()
                .filter(|next| self.cached(next, key).is_none());
            if let Some(next) = &next {
                run.view = Arc::clone(next);
                run.restart();
            } else {
                running.remove(&key);
            }
            drop(running);
            self.notify_landed();
            background.landed();
            match next {
                Some(next) => view = next,
                None => return,
            }
        }
    }

    /// Whether the build of `data` as `view` shows it failed, `true` only
    /// the first time it is asked after each failure.
    #[must_use]
    pub fn take_failure(&self, view: &Arc<ProjectView>, data: DataId) -> bool {
        self.take_failure_at(view, data, None)
    }

    /// Like [`Self::take_failure`], for the foreground model while editing in place.
    #[must_use]
    pub fn take_failure_at(
        &self,
        view: &ProjectView,
        data: DataId,
        placed: Option<crate::Placed>,
    ) -> bool {
        let Some(build) = self.foreground(view, data, placed) else {
            return false;
        };
        let key = (data, build);
        let holds = |failed: &&mut Failed| failed.holds(&self.kinds, key, view);
        self.failed()
            .get_mut(&key)
            .and_then(|noted| noted.iter_mut().find(holds))
            .is_some_and(|failed| !std::mem::replace(&mut failed.noticed, true))
    }

    /// The entry at `key` once it holds on `view`, waiting up to `wait` for the build making it.
    pub(crate) fn wait(
        &self,
        view: &ProjectView,
        key: (DataId, Build),
        wait: Duration,
    ) -> Option<Found> {
        let deadline = Instant::now() + wait;
        let mut running = self.running();
        loop {
            if let Some(found) = self.cached(view, key) {
                return Some(found);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || !running.contains_key(&key) {
                return None;
            }
            running = self
                .landed
                .wait_timeout(running, left)
                .expect("no build panics while holding the lock")
                .0;
        }
    }

    /// Wakes the threads waiting for a build, one having landed or ended.
    pub(crate) fn notify_landed(&self) {
        self.changed();
        self.landed.notify_all();
    }

    /// Whether builds run away from the threads asking for them.
    pub(crate) fn builds_away(&self) -> bool {
        self.background.is_some() || self.remote.as_ref().is_some_and(|link| !link.abandoned())
    }

    /// Whether the first build of a data runs away too.
    fn first_away(&self) -> bool {
        match &self.remote {
            Some(link) if !link.abandoned() => link.first_away(),
            _ => self.background.as_ref().is_some_and(|b| b.first_away()),
        }
    }

    /// The value of the entry at `key` the project of `view` used last, or the one built last for
    /// the copy it is of, else the one used last.
    pub(crate) fn last_used(&self, view: &ProjectView, key: (DataId, Build)) -> Option<Built> {
        let entries = self.lock();
        let kept = entries.get(&key)?;
        let own = if view.is_read_only_copy() {
            kept.iter()
                .position(|entry| entry.view.is_same_source_as(view))
        } else {
            crate::own_last(kept)
        };
        let value = kept.get(own.unwrap_or_default())?.value.clone();
        drop(entries);
        Some(value)
    }

    pub(crate) fn running(
        &self,
    ) -> MutexGuard<'_, std::collections::HashMap<(DataId, Build), Running>> {
        self.running
            .lock()
            .expect("no build panics while holding the lock")
    }

    pub(crate) fn closed(
        &self,
    ) -> MutexGuard<'_, std::collections::HashMap<DataId, (Shown, Shown)>> {
        self.closed
            .lock()
            .expect("no build panics while holding the lock")
    }

    pub(crate) fn failed(
        &self,
    ) -> MutexGuard<'_, std::collections::HashMap<(DataId, Build), Vec<Failed>>> {
        self.failed
            .lock()
            .expect("no build panics while holding the lock")
    }
}

/// A model of `data` with nothing built yet, which stands in for its first build.
fn empty(kinds: &Kinds, view: &ProjectView, data: DataId) -> Built {
    kinds
        .of_data(view, data)
        .map(super::kind::Kind::empty)
        .ok_or(SourceError::Missing)
}

/// The entry the part built up to its open draft is kept at, with the overrides of the
/// instance at `placed`.
fn before_draft_key(
    view: &ProjectView,
    data: DataId,
    placed: Option<crate::Placed>,
) -> Option<(DataId, Build)> {
    let before = crate::before_draft(view, data)?;
    if let Some(build) = placed.and_then(|placed| crate::placed_build(view, data, placed, true)) {
        return Some((data, build));
    }
    // A new step at the end of a part with nothing hidden comes after its built entry.
    let build =
        if before.splice == (Splice::Insert { before: None }) && before.hidden_parts.is_empty() {
            Build::Built
        } else {
            Build::BeforeDraft
        };
    Some((data, build))
}
