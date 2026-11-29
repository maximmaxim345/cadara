//! Builds that run away from the thread asking for them, while the model built last stands in.

use crate::inputs::Chain;
use crate::remote::Link;
use crate::{Build, Built, Found, ModelCache, Shown};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::ModelingModule;
use project::{CacheValidator, DataId, ProjectView};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

/// How long the first caller asking for a new state waits for its build before taking the stand-in.
const WAIT: Duration = Duration::from_millis(16);

/// Runs builds away from the thread asking for them.
pub trait Background: Send + Sync + std::fmt::Debug {
    /// Runs `build` on another thread.
    fn spawn(&self, build: Box<dyn FnOnce() + Send>);
    /// Readies `model` for showing, on the thread that built it, before anyone can take it.
    fn prepare(&self, model: &BuiltModel);
    /// Says a build landed, on the thread that built it.
    fn landed(&self);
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
    pub(crate) fn new(view: &Arc<ProjectView>, validator: CacheValidator) -> Self {
        Self {
            view: Arc::clone(view),
            validator,
            noticed: false,
        }
    }

    pub(crate) fn holds(&self, key: (DataId, Build), view: &ProjectView) -> bool {
        crate::holds_alone(&self.view, &self.validator, key, view)
    }
}

/// A build running in the background.
#[derive(Debug)]
pub struct Running {
    pub(crate) view: Arc<ProjectView>,
    /// The newest view asked for while it runs, built next unless the build holds on it.
    pub(crate) next: Option<Arc<ProjectView>>,
    /// The request a replica builds it under, `None` on a thread.
    request: Option<u64>,
}

impl Running {
    pub(crate) fn sent(view: &Arc<ProjectView>, request: u64) -> Self {
        Self {
            view: Arc::clone(view),
            next: None,
            request: Some(request),
        }
    }

    pub(crate) const fn request(&self) -> Option<u64> {
        self.request
    }

    pub(crate) const fn resend(&mut self, request: u64) {
        self.request = Some(request);
    }

    pub(crate) fn into_views(self) -> (Arc<ProjectView>, Option<Arc<ProjectView>>) {
        (self.view, self.next)
    }
}

impl ModelCache {
    /// Builds and shows in the background through `background`, while the
    /// model built last stands in.
    #[must_use]
    pub fn in_background(background: Arc<dyn Background>) -> Self {
        Self {
            background: Some(background),
            ..Self::default()
        }
    }

    /// Like [`Self::shown`], but while the build runs in the background, the
    /// model built last as the session shows it, else as built to its end.
    /// Only the first build of `data` blocks.
    #[must_use]
    pub fn shown_ready(self: &Arc<Self>, view: &Arc<ProjectView>, data: DataId) -> Option<Shown> {
        self.ready_shown(view, data).map(|(found, _)| found)
    }

    /// Like [`Self::built`], but while the build runs in the background, the
    /// entry built last for `data`. Only the first build of `data` blocks.
    #[must_use]
    pub fn built_ready(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Option<Arc<BuiltModel>> {
        let key = (data, Build::Built);
        let stand_in = || self.last_used(key);
        let (found, _) = self.ready(view, key, stand_in);
        found.value.ok().map(|shown| Arc::clone(shown.model()))
    }

    /// Whether no build runs in the background.
    #[must_use]
    pub fn idle(&self) -> bool {
        self.running().is_empty()
    }

    /// Whether a build of `data` runs in the background.
    #[must_use]
    pub fn building(&self, data: DataId) -> bool {
        self.running().keys().any(|(running, _)| *running == data)
    }

    /// The shown model of `data` with every read it depends on, `None` for
    /// the reads of a stand-in for a build still running.
    pub(crate) fn ready_shown(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Option<(Shown, Option<Arc<[crate::reads::Read]>>)> {
        let key = (data, crate::shown_build(view, data)?);
        let other = match key.1 {
            Build::Built => Build::Shown,
            Build::Shown => Build::Built,
        };
        let stand_in = || {
            let value = self
                .last_used(key)
                .or_else(|| self.last_used((data, other)));
            value.map(|value| value.map(|shown| self.as_drafted(view, data, shown)))
        };
        let (found, settled) = self.ready(view, key, stand_in);
        let shown = found.value.ok()?;
        Some((shown, settled.then_some(found.reads)))
    }

    /// `shown` without the preview of a draft `view` no longer has.
    fn as_drafted(&self, view: &ProjectView, data: DataId, shown: Shown) -> Shown {
        let Shown::Part(model) = &shown else {
            return shown;
        };
        let drafted = view
            .open_data_by_id::<ModelingModule>(data)
            .is_some_and(|part| part.session_data.draft.is_some());
        if drafted || model.preview.is_none() {
            return shown;
        }
        let mut closed = self.closed();
        if let Some((copied, copy)) = closed.get(&data) {
            if copied.same(&shown) {
                return copy.clone();
            }
        }
        let copy = Shown::Part(Arc::new(BuiltModel {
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
        let build_here = || (self.entry(view, key.0, key.1, &Chain::default()), true);
        if self.background.is_none() && self.remote.as_ref().is_none_or(Link::abandoned) {
            return build_here();
        }
        let Some(stand_in) = stand_in() else {
            return build_here();
        };
        let failed = self
            .failed()
            .get(&key)
            .is_some_and(|failed| failed.holds(key, view));
        if !failed {
            match self.background.clone() {
                Some(background) => {
                    if self.request(view, key, background) {
                        if let Some(found) = self.wait(view, key) {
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
    fn request(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        key: (DataId, Build),
        background: Arc<dyn Background>,
    ) -> bool {
        let mut running = self.running();
        if let Some(run) = running.get_mut(&key) {
            if !Arc::ptr_eq(&run.view, view) {
                run.next = Some(Arc::clone(view));
            }
            return false;
        }
        running.insert(
            key,
            Running {
                view: Arc::clone(view),
                next: None,
                request: None,
            },
        );
        drop(running);
        let (cache, view) = (Arc::clone(self), Arc::clone(view));
        let spawner = Arc::clone(&background);
        spawner.spawn(Box::new(move || cache.run(view, key, &*background)));
        true
    }

    /// Builds `key` on `view`, then on the newest view asked for meanwhile, until no one waits for another.
    fn run(&self, mut view: Arc<ProjectView>, key: (DataId, Build), background: &dyn Background) {
        loop {
            // `entry` notes the failure, the thread only lives on to land it.
            let _ = std::panic::catch_unwind(AssertUnwindSafe(|| {
                self.entry(&view, key.0, key.1, &Chain::default())
            }));
            let mut running = self.running();
            let next = running
                .get_mut(&key)
                .and_then(|run| run.next.take())
                .filter(|next| self.cached(next, key).is_none());
            if let Some(next) = &next {
                if let Some(run) = running.get_mut(&key) {
                    run.view = Arc::clone(next);
                }
            } else {
                running.remove(&key);
            }
            drop(running);
            self.landed.notify_all();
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
        let Some(build) = crate::shown_build(view, data) else {
            return false;
        };
        self.failed()
            .get_mut(&(data, build))
            .filter(|failed| failed.holds((data, build), view) && !failed.noticed)
            .is_some_and(|failed| {
                failed.noticed = true;
                true
            })
    }

    /// The entry at `key` once it holds on `view`, waiting up to [`WAIT`] for the build making it.
    fn wait(&self, view: &ProjectView, key: (DataId, Build)) -> Option<Found> {
        let deadline = Instant::now() + WAIT;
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

    /// The value of the entry at `key` used last.
    fn last_used(&self, key: (DataId, Build)) -> Option<Built> {
        Some(self.lock().get(&key)?.first()?.value.clone())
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
    ) -> MutexGuard<'_, std::collections::HashMap<(DataId, Build), Failed>> {
        self.failed
            .lock()
            .expect("no build panics while holding the lock")
    }
}
