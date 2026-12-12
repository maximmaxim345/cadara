//! The builds running right now, so a second build of the same data and
//! view waits for the first and takes its entry instead of building it again.

use crate::Build;
use project::{DataId, ProjectView};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

thread_local! {
    /// The number of the claim this thread holds, so the builds inside it never wait.
    static CLAIMING: Cell<Option<u64>> = const { Cell::new(None) };
}

/// A build running, with its number among every claim made and, for a
/// build inside another, the number of the outermost claim of its thread.
#[derive(Debug)]
struct Running {
    key: (DataId, Build),
    view: Arc<ProjectView>,
    number: u64,
    inside: Option<u64>,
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
}

#[derive(Debug, Default)]
struct State {
    running: Vec<Running>,
    /// Each thread waiting inside a claim, by its outermost claim.
    waiting: HashMap<u64, Wait>,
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

    /// Whether the thread `wait` waits for still builds what it waits for.
    fn live(&self, wait: &Wait) -> bool {
        self.holds(wait.owner)
            && self.running.iter().any(|r| {
                r.owner() == wait.owner && r.key == wait.key && Arc::ptr_eq(&r.view, &wait.view)
            })
    }

    fn holds(&self, number: u64) -> bool {
        self.running
            .iter()
            .any(|r| r.inside.is_none() && r.number == number)
    }
}

#[derive(Debug, Default)]
pub struct Building {
    state: Mutex<State>,
    done: Condvar,
    claims: AtomicU64,
}

impl Building {
    /// Marks `key` at `view` as built by this thread until the claim drops,
    /// `None` after waiting for another thread that built it. Inside a claim of
    /// this thread it waits only for a thread that never waits for this one.
    pub fn claim(&self, key: (DataId, Build), view: &Arc<ProjectView>) -> Option<Claim<'_>> {
        let own = CLAIMING.get();
        let mut state = self.lock();
        if let Some(owner) = state.owner_of(key, view, own) {
            let deadlock = own.is_some_and(|own| state.waits_for(owner, own));
            if !deadlock {
                while let Some(owner) = state.owner_of(key, view, own) {
                    if let Some(own) = own {
                        let wait = Wait {
                            owner,
                            key,
                            view: Arc::clone(view),
                        };
                        state.waiting.insert(own, wait);
                    }
                    state = self
                        .done
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                if let Some(own) = own {
                    state.waiting.remove(&own);
                }
                return None;
            }
        }
        let number = self.claims.fetch_add(1, Ordering::Relaxed);
        state.running.push(Running {
            key,
            view: Arc::clone(view),
            number,
            inside: own,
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

    /// Lets go of the claims on `key` at `view`, whose builds then keep nothing they build.
    pub fn abandon(&self, key: (DataId, Build), view: &Arc<ProjectView>) {
        self.lock()
            .running
            .retain(|r| !(r.inside.is_none() && r.key == key && Arc::ptr_eq(&r.view, view)));
        self.done.notify_all();
    }

    /// The builds the thread building `key` at `view` waits for, the one it
    /// waits for itself first, then the one that thread waits for, and so on.
    pub fn awaited(&self, key: (DataId, Build), view: &Arc<ProjectView>) -> Vec<(DataId, Build)> {
        let state = self.lock();
        let Some(mut owner) = state
            .running
            .iter()
            .find(|r| r.inside.is_none() && r.key == key && Arc::ptr_eq(&r.view, view))
            .map(|r| r.number)
        else {
            return Vec::new();
        };
        let mut awaited = Vec::new();
        while let Some(wait) = state.waiting.get(&owner).filter(|wait| state.live(wait)) {
            if awaited.contains(&wait.key) {
                break;
            }
            awaited.push(wait.key);
            owner = wait.owner;
        }
        awaited
    }

    /// Whether the claim numbered `number` is still held, not dropped or abandoned.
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
    /// Whether [`Building::abandon`] let go of this claim.
    pub fn abandoned(&self) -> bool {
        !self.inside && !self.building.holds(self.number)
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
        self.building
            .lock()
            .running
            .retain(|r| r.number != self.number);
        self.building.done.notify_all();
    }
}
