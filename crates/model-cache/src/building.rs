//! The builds running right now, so a second build of the same data and
//! view waits for the first and takes its entry instead of building it again.

use crate::{Build, PartStep};
use project::{DataId, ProjectView};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use web_time::Instant;

thread_local! {
    /// The number of the claim this thread holds, so the builds inside it never wait.
    static CLAIMING: Cell<Option<u64>> = const { Cell::new(None) };
    /// The outermost claim of the build that started this thread, which its claims build for.
    static STARTED_BY: Cell<Option<u64>> = const { Cell::new(None) };
    /// Whether this thread only keeps the entries it builds, no caller taking what it returns.
    static KEEPS_ONLY: Cell<bool> = const { Cell::new(false) };
}

/// A build running, with its number among every claim made and, for a
/// build inside another, the number of the outermost claim of its thread.
#[derive(Debug)]
struct Running {
    key: (DataId, Build),
    view: Arc<ProjectView>,
    number: u64,
    inside: Option<u64>,
    /// For an outermost claim on a thread another build started, that build's outermost claim.
    parent: Option<u64>,
    /// For an outermost claim, whether its thread only keeps the entries it builds.
    keeps_only: bool,
    /// The step this claim walks, independent of other placements of the same part.
    walking: Option<(PartStep, Instant)>,
}

impl Running {
    /// The outermost claim of the thread building it.
    fn owner(&self) -> u64 {
        self.inside.unwrap_or(self.number)
    }
}

/// A thread waiting for another thread's build of `key` at `view`.
#[derive(Debug)]
struct Wait {
    /// The outermost claim of the thread it waits for.
    owner: u64,
    key: (DataId, Build),
    view: Arc<ProjectView>,
    /// The outermost claim of the waiting thread, or the one that started that thread, `None` for neither.
    by: Option<u64>,
}

#[derive(Debug, Default)]
struct State {
    running: Vec<Running>,
    /// Each waiting thread, by its outermost claim, else by the number its wait took.
    waiting: HashMap<u64, Wait>,
    /// The outermost claims a stop let go of whose threads still run, which nothing takes.
    stopped: HashSet<u64>,
}

impl State {
    /// The outermost claim of the thread building `key` at `view`, other
    /// than `own`. A build inside a claim that was let go of counts as done.
    fn owner_of(
        &self,
        key: (DataId, Build),
        view: &Arc<ProjectView>,
        own: Option<u64>,
    ) -> Option<u64> {
        self.running
            .iter()
            .filter(|r| r.key == key && Arc::ptr_eq(&r.view, view))
            .map(Running::owner)
            .find(|owner| Some(*owner) != own && self.holds(*owner))
    }

    /// Whether the thread `wait` waits for still builds what it waits for.
    fn live(&self, wait: &Wait) -> bool {
        self.holds(wait.owner)
            && self.running.iter().any(|r| {
                r.owner() == wait.owner && r.key == wait.key && Arc::ptr_eq(&r.view, &wait.view)
            })
    }

    /// Whether waiting for the thread of claim `owner` would end up waiting for the thread of `own`.
    fn waits_for(&self, mut owner: u64, own: u64) -> bool {
        for _ in 0..=self.waiting.len() {
            if owner == own {
                return true;
            }
            match self.waiting.get(&owner).filter(|wait| self.live(wait)) {
                Some(wait) => owner = wait.owner,
                None => return false,
            }
        }
        true
    }

    /// Whether the outermost claim `number` is held, and the build that started its thread too.
    fn holds(&self, number: u64) -> bool {
        self.running
            .iter()
            .find(|r| r.inside.is_none() && r.number == number)
            .is_some_and(|r| r.parent.is_none_or(|parent| self.holds(parent)))
    }

    /// The outermost claims on `key` at `view`, those building it inside
    /// another build a thread waits for, and, in turn, those of the threads
    /// they started and of the builds they wait for.
    fn involved(&self, key: (DataId, Build), view: &Arc<ProjectView>) -> Vec<u64> {
        let mut owners: Vec<u64> = self
            .running
            .iter()
            .filter(|r| r.inside.is_none() && r.key == key && Arc::ptr_eq(&r.view, view))
            .filter(|r| self.holds(r.number))
            .map(|r| r.number)
            .collect();
        for wait in self.waiting.values() {
            if wait.key == key
                && Arc::ptr_eq(&wait.view, view)
                && self.live(wait)
                && !owners.contains(&wait.owner)
            {
                owners.push(wait.owner);
            }
        }
        let mut next = 0;
        while let Some(&owner) = owners.get(next) {
            let started = self
                .running
                .iter()
                .filter(|r| r.inside.is_none() && r.parent == Some(owner))
                .map(|r| r.number);
            let awaited = self
                .waiting
                .values()
                .filter(|wait| wait.by == Some(owner) && self.live(wait))
                .map(|wait| wait.owner);
            for found in started.chain(awaited) {
                if !owners.contains(&found) {
                    owners.push(found);
                }
            }
            next += 1;
        }
        owners
    }

    /// What a stop of the claims on `key` at `view` does: the outermost
    /// claims on it, those it ends, those started for them that keep building
    /// for another build waiting for them, and all it involves.
    fn stopping(&self, key: (DataId, Build), view: &Arc<ProjectView>) -> Stopping {
        let roots: Vec<u64> = self
            .running
            .iter()
            .filter(|r| r.inside.is_none() && r.key == key && Arc::ptr_eq(&r.view, view))
            .map(|r| r.number)
            .collect();
        let mut kept: Vec<u64> = Vec::new();
        loop {
            let ended: Vec<u64> = self
                .running
                .iter()
                .filter(|r| r.inside.is_none() && self.under(r.number, &roots, &kept))
                .map(|r| r.number)
                .collect();
            let mut needed: Vec<u64> = self
                .waiting
                .values()
                .filter(|wait| wait.by.is_none_or(|by| !ended.contains(&by)) && self.live(wait))
                .map(|wait| wait.owner)
                .filter(|owner| ended.contains(owner) && !roots.contains(owner))
                .filter(|owner| !kept.contains(owner))
                .collect();
            needed.sort_unstable();
            needed.dedup();
            if needed.is_empty() {
                return Stopping {
                    involved: self.involved(key, view),
                    roots,
                    ended,
                    kept,
                };
            }
            kept.extend(needed);
        }
    }

    /// Whether the thread of the outermost claim `number`, or the build that
    /// started it, was let go of by a stop.
    fn stopped(&self, number: u64) -> bool {
        self.stopped.contains(&number)
            || self
                .running
                .iter()
                .find(|r| r.inside.is_none() && r.number == number)
                .and_then(|r| r.parent)
                .is_some_and(|parent| self.stopped(parent))
    }

    /// Whether the outermost claim `number` was started for a claim among
    /// `roots`, through no claim among `kept`.
    fn under(&self, number: u64, roots: &[u64], kept: &[u64]) -> bool {
        if kept.contains(&number) {
            return false;
        }
        roots.contains(&number)
            || self
                .running
                .iter()
                .find(|r| r.inside.is_none() && r.number == number)
                .and_then(|r| r.parent)
                .is_some_and(|parent| self.under(parent, roots, kept))
    }
}

/// What [`State::stopping`] finds.
struct Stopping {
    roots: Vec<u64>,
    ended: Vec<u64>,
    kept: Vec<u64>,
    involved: Vec<u64>,
}

#[derive(Debug, Default)]
pub struct Building {
    state: Mutex<State>,
    done: Condvar,
    claims: AtomicU64,
    /// Whether nobody takes what this cache builds anymore.
    ended: AtomicBool,
}

impl Building {
    /// Marks `key` at `view` as built by this thread until the claim drops,
    /// `None` after waiting for another thread that built it. Inside a claim of
    /// this thread it waits only for a thread that never waits for this one.
    pub fn claim(&self, key: (DataId, Build), view: &Arc<ProjectView>) -> Option<Claim<'_>> {
        let own = CLAIMING.get();
        let number = self.claims.fetch_add(1, Ordering::Relaxed);
        let mut state = self.lock();
        if let Some(owner) = state.owner_of(key, view, own) {
            let deadlock = own.is_some_and(|own| state.waits_for(owner, own));
            if !deadlock {
                let waiter = own.unwrap_or(number);
                while let Some(owner) = state.owner_of(key, view, own) {
                    let wait = Wait {
                        owner,
                        key,
                        view: Arc::clone(view),
                        by: own.or_else(|| STARTED_BY.get()),
                    };
                    state.waiting.insert(waiter, wait);
                    state = self
                        .done
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                state.waiting.remove(&waiter);
                return None;
            }
        }
        state.running.push(Running {
            key,
            view: Arc::clone(view),
            number,
            inside: own,
            walking: None,
            parent: own.is_none().then(|| STARTED_BY.get()).flatten(),
            keeps_only: own.is_none() && KEEPS_ONLY.get(),
        });
        drop(state);
        if own.is_none() {
            CLAIMING.set(Some(number));
        }
        Some(Claim {
            building: self,
            number,
            inside: own.is_some(),
        })
    }

    /// Like [`Self::claim`], also after waiting for other threads that built it.
    pub fn claim_after_others(&self, key: (DataId, Build), view: &Arc<ProjectView>) -> Claim<'_> {
        loop {
            if let Some(claim) = self.claim(key, view) {
                return claim;
            }
        }
    }

    /// The outermost claim of this thread, which builds it starts on other threads build for.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn outermost() -> Option<u64> {
        CLAIMING.get()
    }

    /// Runs `build` with the claims it makes building for the outermost claim `parent`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn started_by<T>(parent: Option<u64>, build: impl FnOnce() -> T) -> T {
        let before = STARTED_BY.replace(parent);
        let value = build();
        STARTED_BY.set(before);
        value
    }

    /// Runs `build` with the claims it makes only keeping their entries, so
    /// a stop that lets go of them ends their thread too.
    pub fn keeping_only<T>(build: impl FnOnce() -> T) -> T {
        let before = KEEPS_ONLY.replace(true);
        let value = build();
        KEEPS_ONLY.set(before);
        value
    }

    /// Lets go of the claims on `key` at `view`, whose builds then keep
    /// nothing they build, with the builds started for them, and of the
    /// outermost claim `also`. A build started for them that another build
    /// waits for keeps building for that one.
    pub fn let_go(&self, key: (DataId, Build), view: &Arc<ProjectView>, also: Option<u64>) {
        let mut state = self.lock();
        let stopping = state.stopping(key, view);
        // A build whose caller takes what it returns, such as a thumbnail's, builds on to its end.
        let untaken: Vec<u64> = state
            .running
            .iter()
            .filter(|r| r.inside.is_none() && stopping.roots.contains(&r.number))
            .filter(|r| r.keeps_only || r.parent.is_some())
            .map(|r| r.number)
            .collect();
        for running in &mut state.running {
            if running.inside.is_none() && stopping.kept.contains(&running.number) {
                running.parent = None;
            }
        }
        state.running.retain(|r| {
            !(r.inside.is_none() && (stopping.roots.contains(&r.number) || Some(r.number) == also))
        });
        state.stopped.extend(untaken);
        // A thread started for them that Stop ends for its step stops with them.
        state
            .stopped
            .extend(also.filter(|also| stopping.kept.contains(also)));
        drop(state);
        self.done.notify_all();
    }

    /// Notes the step of this claim until it finishes or the claim drops.
    pub fn walking(&self, number: u64, step: Option<PartStep>) {
        let mut state = self.lock();
        if let Some(run) = state.running.iter_mut().find(|r| r.number == number) {
            if run.walking.map(|(current, _)| current) != step {
                run.walking = step.map(|step| (step, Instant::now()));
            }
        }
        drop(state);
    }

    /// The longest running step among claims Stop ends, falling back to those
    /// it waits for. Only a waited-on step needs its owner stopped separately.
    pub fn named_step(
        &self,
        key: (DataId, Build),
        view: &Arc<ProjectView>,
    ) -> Option<(PartStep, Option<u64>)> {
        let state = self.lock();
        let stopping = state.stopping(key, view);
        let named = state
            .running
            .iter()
            .filter(|r| stopping.involved.contains(&r.owner()))
            .filter_map(|r| {
                let (step, since) = r.walking?;
                let waited = !stopping.ended.contains(&r.owner());
                Some((waited, since, step, r.owner()))
            })
            .min_by_key(|&(waited, since, _, _)| (waited, since))
            .map(|(waited, _, step, owner)| (step, waited.then_some(owner)));
        drop(state);
        named
    }

    /// Whether a stop let go of the build this thread builds for, or of all.
    pub fn stopped(&self) -> bool {
        self.ended()
            || CLAIMING
                .get()
                .or_else(|| STARTED_BY.get())
                .is_some_and(|number| self.lock().stopped(number))
    }

    /// Lets go of every build, those that start later too.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn end(&self) {
        self.ended.store(true, Ordering::Relaxed);
    }

    /// Whether [`Self::end`] was called.
    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }

    /// Whether the claim numbered `number` is still held, not dropped or let go of.
    pub fn holds(&self, number: u64) -> bool {
        self.lock().holds(number)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Claim<'a> {
    building: &'a Building,
    number: u64,
    /// Whether the build runs inside another claim of the same thread.
    inside: bool,
}

impl Claim<'_> {
    /// This claim's own number, even inside another claim.
    pub const fn id(&self) -> u64 {
        self.number
    }

    /// Whether [`Building::let_go`] let go of the claim this build runs in.
    pub fn abandoned(&self) -> bool {
        self.number()
            .is_some_and(|number| !self.building.holds(number))
    }

    /// The number of the claim this build runs in, the outer one for a build inside another.
    pub fn number(&self) -> Option<u64> {
        if self.inside {
            CLAIMING.get()
        } else {
            Some(self.number)
        }
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if !self.inside {
            CLAIMING.set(None);
        }
        let mut state = self.building.lock();
        state.running.retain(|r| r.number != self.number);
        state.stopped.remove(&self.number);
        drop(state);
        self.building.done.notify_all();
    }
}
