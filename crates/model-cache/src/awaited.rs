//! The models a job waits for while the project goes on.

use crate::{Build, ModelCache, Soon};
use project::{DataId, ProjectView};
use std::collections::HashSet;
use std::sync::Arc;

/// The models one job builds of one view, so it ends also when the project no longer holds them.
#[derive(Debug, Default)]
pub struct Awaited(HashSet<DataId>);

impl Awaited {
    /// Like [`ModelCache::built_now`], but [`Soon::Failed`] once the build it waited for ended
    /// and its model is gone again: the project moved on, and another build would go the same way.
    ///
    /// # Panics
    /// Panics when a thread panicked while it held a lock of the cache.
    pub fn built_now(
        &mut self,
        cache: &Arc<ModelCache>,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Soon {
        let key = (data, Build::Built);
        // Whether it still runs comes first, so a model landing in between is found.
        let ended = self.0.contains(&data) && !cache.running().contains_key(&key);
        if ended && cache.cached(view, key).is_none() {
            return Soon::Failed;
        }
        let soon = cache.built_now(view, data);
        if matches!(soon, Soon::Building) {
            self.0.insert(data);
        }
        soon
    }
}
