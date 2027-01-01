//! The walks a caller makes ahead of its first edit, so that one costs its own steps only.
//!
//! They always start from nothing and build only the design the caller was allowed to read. They
//! ask the window's cache for nothing, so neither that they run nor how far they got tells what it
//! holds.

use crate::notes::Notes;
use crate::shelf::Counts;
use crate::{Background, Kinds, ModelCache, PartStep};
use modeling_module::inputs::Halt;
use modeling_module::persistent_data::WalkCache;
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Of how many parts the walk is kept, runs or waits to be made. That of a part with 60 detailed steps
/// takes about 20 MB.
const KEPT: usize = 4;

/// The walks of one caller, which end with it.
#[derive(Debug)]
pub struct Ahead(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    kinds: Kinds,
    /// The design the caller was allowed to read, as it was then.
    state: Arc<ProjectView>,
    halts: HashMap<PartStep, Halt>,
    notes: Option<Arc<dyn Notes>>,
    background: Option<Arc<dyn Background>>,
    counts: Arc<Counts>,
    walks: Mutex<Walks>,
}

#[derive(Debug, Default)]
struct Walks {
    /// The part asked for last comes last.
    parts: Vec<Walk>,
    /// The parts whose walk began, which begins once only.
    begun: HashSet<DataId>,
}

#[derive(Debug)]
struct Walk {
    part: DataId,
    kept: Arc<WalkCache>,
    /// What builds it, `None` once that ended.
    builds: Option<Arc<ModelCache>>,
    runs: bool,
}

impl Walk {
    const fn is_running(&self) -> bool {
        self.runs && self.builds.is_some()
    }

    /// Ends it before its next step.
    fn stop(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(cache) = &self.builds {
            cache.stop_builds();
            // Its step says nothing about why the app closes, should it do so now.
            if let Some(notes) = &cache.notes {
                notes.building(&[]);
            }
        }
    }
}

impl Walks {
    fn at(&self, part: DataId) -> Option<usize> {
        self.parts.iter().position(|walk| walk.part == part)
    }

    /// Notes that the walk of `part` begins, returning what builds it.
    fn begin(&mut self, part: DataId) -> Option<Arc<ModelCache>> {
        let at = self.at(part)?;
        let walk = &mut self.parts[at];
        if std::mem::replace(&mut walk.runs, true) {
            return None;
        }
        self.begun.insert(part);
        walk.builds.clone()
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.0.keep(|_| false);
    }
}

impl Ahead {
    /// Walks of `state` that leave out the steps in `halts`, made behind the builds of `window`.
    pub(crate) fn new(
        window: &ModelCache,
        state: Arc<ProjectView>,
        halts: HashMap<PartStep, Halt>,
    ) -> Self {
        Self(Arc::new(Inner {
            kinds: window.kinds.clone(),
            state,
            halts,
            notes: window.notes.clone(),
            background: window.background.clone(),
            counts: Arc::clone(&window.counts),
            walks: Mutex::default(),
        }))
    }

    /// Has the part `data` walked, after the one that is walked now.
    pub(crate) fn look(&self, data: DataId) {
        let ahead = &self.0;
        if ahead
            .state
            .open_data_by_id::<ModelingModule>(data)
            .is_none()
        {
            return;
        }
        let mut walks = ahead.walks();
        if let Some(at) = walks.at(data) {
            walks.parts[at..].rotate_left(1);
        } else if !walks.begun.contains(&data) {
            let cache = ahead.cache();
            walks.parts.push(Walk {
                part: data,
                kept: cache.walk_of(data),
                builds: Some(cache),
                runs: false,
            });
            // One that runs would have cost its steps for nothing. The new one never does yet.
            let idle = walks.parts.iter().position(|walk| !walk.is_running());
            let one_more = idle.filter(|_| walks.parts.len() > KEPT);
            let dropped = one_more.map(|at| walks.parts.remove(at));
            drop(walks);
            ahead.let_go_of(dropped.into_iter().collect());
            Inner::go_on(ahead);
        }
    }

    /// The walk of the part `data` for a caller that needs it now, once it began, so that one waits
    /// for the steps it shares. `None` for a part nobody looked at or whose walk is gone.
    pub(crate) fn walk(&self, data: DataId, given_up: impl Fn() -> bool) -> Option<Arc<WalkCache>> {
        let ahead = &self.0;
        let mut walks = ahead.walks();
        let kept = Arc::clone(&walks.parts[walks.at(data)?].kept);
        let begins = walks.begin(data);
        drop(walks);
        if let Some(cache) = begins {
            Inner::run(ahead, data, cache, true);
        }
        while !kept.has_begun() && ahead.runs(data) && !given_up() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        Some(kept)
    }

    /// Lets go of the walks of parts `view` no longer holds.
    pub(crate) fn retain(&self, view: &ProjectView) {
        let holds = |part| view.open_data_by_id::<ModelingModule>(part).is_some();
        self.0.keep(holds);
    }
}

impl Inner {
    fn walks(&self) -> MutexGuard<'_, Walks> {
        self.walks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn runs(&self, part: DataId) -> bool {
        let walks = self.walks();
        walks
            .at(part)
            .is_some_and(|at| walks.parts[at].builds.is_some())
    }

    /// An empty cache for one walk.
    fn cache(&self) -> Arc<ModelCache> {
        let mut cache = ModelCache::new(self.kinds.clone());
        cache.notes = self.notes.as_ref().and_then(|notes| notes.beside());
        cache.halts().clone_from(&self.halts);
        Arc::new(cache)
    }

    fn keep(&self, holds: impl Fn(DataId) -> bool) {
        let mut walks = self.walks();
        let dropped = walks.parts.extract_if(.., |walk| !holds(walk.part));
        let dropped = dropped.collect();
        drop(walks);
        self.let_go_of(dropped);
    }

    fn let_go_of(&self, dropped: Vec<Walk>) {
        dropped.iter().for_each(Walk::stop);
        if let Some(background) = self.background.as_ref().filter(|_| !dropped.is_empty()) {
            background.discard(Box::new(dropped));
        }
    }

    /// Begins the next walk unless one runs.
    fn go_on(this: &Arc<Self>) {
        let mut walks = this.walks();
        if walks.parts.iter().any(Walk::is_running) {
            return;
        }
        let next = walks.parts.iter().find(|walk| !walk.runs);
        let Some(part) = next.map(|walk| walk.part) else {
            return;
        };
        let cache = walks.begin(part);
        drop(walks);
        if let Some(cache) = cache {
            Self::run(this, part, cache, false);
        }
    }

    /// Walks `part` on `cache` and then the next one, behind other builds unless it is `needed`.
    fn run(this: &Arc<Self>, part: DataId, cache: Arc<ModelCache>, needed: bool) {
        let ahead = Arc::clone(this);
        let walk = move || {
            // A panic ends this walk like the build of the model, which says so.
            let _ = catch_unwind(AssertUnwindSafe(|| {
                let _no_mesh = cache.between();
                let _ = cache.built(&ahead.state, part);
            }));
            let steps = cache.work().steps;
            ahead.counts.ahead.fetch_add(steps, Ordering::Relaxed);
            let mut walks = ahead.walks();
            if let Some(at) = walks.at(part) {
                walks.parts[at].builds = None;
            }
            drop(walks);
            drop(cache);
            Self::go_on(&ahead);
        };
        match &this.background {
            Some(background) if needed => background.spawn(Box::new(walk)),
            Some(background) => background.spawn_behind(Box::new(walk)),
            // Where builds run where they are asked for, so does this, but outside of their claims.
            None => drop(std::thread::spawn(walk).join()),
        }
    }
}
