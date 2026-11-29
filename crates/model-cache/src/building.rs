//! The builds running right now, so a second build of the same data and
//! view waits for the first and takes its entry instead of building it again.

use crate::Build;
use project::{DataId, ProjectView};
use std::cell::Cell;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

thread_local! {
    /// Whether this thread holds a claim, so the builds inside it never wait.
    static CLAIMING: Cell<bool> = const { Cell::new(false) };
}

type Running = ((DataId, Build), Arc<ProjectView>);

#[derive(Debug, Default)]
pub struct Building {
    running: Mutex<Vec<Running>>,
    done: Condvar,
}

impl Building {
    /// Marks `key` at `view` as built by this thread until the claim drops,
    /// `None` after waiting for another thread that built it. Inside a claim of
    /// this thread it never waits, so a waiting thread holds nothing another waits for.
    pub fn claim(&self, key: (DataId, Build), view: &Arc<ProjectView>) -> Option<Claim<'_>> {
        if CLAIMING.get() {
            return Some(Claim {
                building: self,
                running: None,
            });
        }
        let same = |running: &[Running]| {
            running
                .iter()
                .any(|(k, v)| *k == key && Arc::ptr_eq(v, view))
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
        running.push((key, Arc::clone(view)));
        drop(running);
        CLAIMING.set(true);
        Some(Claim {
            building: self,
            running: Some((key, Arc::clone(view))),
        })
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

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if let Some((key, view)) = self.running.take() {
            CLAIMING.set(false);
            self.building
                .lock()
                .retain(|(k, v)| !(*k == key && Arc::ptr_eq(v, &view)));
            self.building.done.notify_all();
        }
    }
}
