//! The builds running right now, so a second build of the same data and
//! view waits for the first and takes its entry instead of building it again.

use crate::Build;
use project::{DataId, ProjectView};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

thread_local! {
    /// The number of the claim this thread holds, so the builds inside it never wait.
    static CLAIMING: Cell<Option<u64>> = const { Cell::new(None) };
}

/// A claim, with its number among every claim made.
type Running = ((DataId, Build), Arc<ProjectView>, u64);

#[derive(Debug, Default)]
pub struct Building {
    running: Mutex<Vec<Running>>,
    done: Condvar,
    claims: AtomicU64,
}

impl Building {
    /// Marks `key` at `view` as built by this thread until the claim drops,
    /// `None` after waiting for another thread that built it. Inside a claim of
    /// this thread it never waits, so a waiting thread holds nothing another waits for.
    pub fn claim(&self, key: (DataId, Build), view: &Arc<ProjectView>) -> Option<Claim<'_>> {
        if CLAIMING.get().is_some() {
            return Some(Claim {
                building: self,
                running: None,
            });
        }
        let same = |running: &[Running]| {
            running
                .iter()
                .any(|(k, v, _)| *k == key && Arc::ptr_eq(v, view))
        };
        let mut running = self.lock();
        if same(&running) {
            while same(&running) {
                running = self
                    .done
                    .wait(running)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            return None;
        }
        let claim = (
            key,
            Arc::clone(view),
            self.claims.fetch_add(1, Ordering::Relaxed),
        );
        running.push(claim.clone());
        drop(running);
        CLAIMING.set(Some(claim.2));
        Some(Claim {
            building: self,
            running: Some(claim),
        })
    }

    /// Lets go of the claims on `key` at `view`, whose builds then keep nothing they build.
    pub fn abandon(&self, key: (DataId, Build), view: &Arc<ProjectView>) {
        self.lock()
            .retain(|(k, v, _)| !(*k == key && Arc::ptr_eq(v, view)));
        self.done.notify_all();
    }

    /// Whether the claim numbered `number` is still held, not dropped or abandoned.
    pub fn holds(&self, number: u64) -> bool {
        self.lock().iter().any(|(_, _, held)| *held == number)
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Claim<'a> {
    building: &'a Building,
    /// `None` for a build inside another claim of the same thread.
    running: Option<Running>,
}

impl Claim<'_> {
    /// Whether [`Building::abandon`] let go of this claim.
    pub fn abandoned(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|(_, _, number)| !self.building.holds(*number))
    }

    /// The number of the claim this build runs in, the outer one for a build inside another.
    pub fn number(&self) -> Option<u64> {
        self.running
            .as_ref()
            .map(|(_, _, number)| *number)
            .or_else(|| CLAIMING.get())
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if let Some((_, _, number)) = self.running.take() {
            CLAIMING.set(None);
            self.building.lock().retain(|(_, _, held)| *held != number);
            self.building.done.notify_all();
        }
    }
}
