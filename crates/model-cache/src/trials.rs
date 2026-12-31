//! Builds of states nobody committed, which a check walks before an edit is made or beside a model
//! that is built. They go on from the walks the cache holds, so they cost only their own steps.

use crate::shelf::{Counts, Walks};
use crate::ModelCache;
use modeling_module::persistent_data::{WalkCache, Walking};
use project::DataId;
use std::cell::RefCell;
use std::sync::{Arc, Mutex, PoisonError};

thread_local! {
    /// What [`ModelCache::trying`] runs on this thread.
    static TRYING: RefCell<Option<Trials>> = const { RefCell::new(None) };
}

/// The walks trials of one part share and go on from. The default ones go on from none.
#[derive(Clone, Default)]
pub struct Trials {
    /// The last trial, never the walk of a model: a trial that leaves it would cost that its steps.
    walks: Arc<WalkCache>,
    /// Where the walk of the part's model is kept, looked up for each trial as a check can build it.
    held: Option<(DataId, Arc<Mutex<Walks>>)>,
    begun: Vec<Arc<WalkCache>>,
    counts: Option<Arc<Counts>>,
}

impl Trials {
    /// Those of the part [`ModelCache::trying`] runs a check of on this thread, else new ones.
    #[must_use]
    pub fn current() -> Self {
        TRYING.with_borrow(|trying| trying.clone().unwrap_or_default())
    }

    /// The place of a walk that builds the part as it is or up to one of its steps. Nobody may
    /// triangulate the result.
    #[must_use]
    pub fn walk(&self) -> Walking<'_> {
        let held = self.held.as_ref().and_then(|(data, walks)| {
            let walks = walks.lock().unwrap_or_else(PoisonError::into_inner);
            walks.get(data).cloned()
        });
        let held = held.into_iter().chain(self.begun.clone()).collect();
        let walking = self.walks.walk().borrowing(held).bare();
        match &self.counts {
            Some(counts) => walking.counting(&counts.steps),
            None => walking,
        }
    }
}

impl ModelCache {
    /// The walks trials of the part `data` go on from.
    #[must_use]
    pub fn trials(&self, data: DataId) -> Trials {
        let walks = self.trial_walks().entry(data).or_default().clone();
        let begun = self.on.as_ref().map(|shelf| {
            shelf.look(data);
            shelf.begun_walks(data, || self.building.ended())
        });
        Trials {
            walks,
            held: Some((data, Arc::clone(&self.kept.walks))),
            begun: begun.unwrap_or_default(),
            counts: Some(Arc::clone(&self.counts)),
        }
    }

    /// Runs `check` of an edit of the part `data`, whose trials then go on from the walks held here.
    pub fn trying<T>(&self, data: DataId, check: impl FnOnce() -> T) -> T {
        let _before = Restore(TRYING.replace(Some(self.trials(data))));
        check()
    }
}

/// Puts back the trials that ran before, also when a check panics.
struct Restore(Option<Trials>);

impl Drop for Restore {
    fn drop(&mut self) {
        TRYING.set(self.0.take());
    }
}
