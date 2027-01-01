//! Builds models and computes background outputs of the viewport away from
//! the drawing thread (natively on threads, on the web in a Web Worker),
//! wakes the app when one lands, and natively notes the steps being built
//! for the start after a crash.

use crate::Message;
use iced::futures::{Stream, StreamExt};
#[cfg(target_arch = "wasm32")]
use model_cache::ModelCache;
#[cfg(target_arch = "wasm32")]
use std::sync::Arc;
use workspace_kit::background::landings;

#[cfg(not(target_arch = "wasm32"))]
pub use noted::Builds;

/// Makes the model caches of the projects the app opens.
#[cfg(target_arch = "wasm32")]
#[derive(Debug)]
pub struct Builds;

#[cfg(target_arch = "wasm32")]
impl Builds {
    #[allow(clippy::missing_const_for_fn)]
    pub fn new(_root: &std::path::Path) -> Self {
        Self
    }

    /// The model cache of a project the app opens.
    #[allow(clippy::unused_self)]
    pub fn model_cache(&self) -> Arc<ModelCache> {
        crate::worker::model_cache().unwrap_or_else(|| Arc::new(ModelCache::new(modules::kinds())))
    }

    #[allow(clippy::unused_self, clippy::missing_const_for_fn)]
    pub fn close(&self) {}
}

#[cfg(not(target_arch = "wasm32"))]
mod noted {
    use model_cache::{ModelCache, PartStep};
    use project::DataId;
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::Instant;
    use storage::building::BuildNote;
    use uuid::Uuid;
    use workspace_kit::background::Threads;

    /// Makes the model caches of the projects the app opens, which note the steps they build.
    #[derive(Debug)]
    pub struct Builds {
        window: Arc<Window>,
    }

    /// The note of this window, with what each of its caches builds.
    #[derive(Debug)]
    struct Window {
        note: BuildNote,
        building: Mutex<Building>,
        caches: AtomicU64,
    }

    /// The steps the caches of a window build, each since when.
    type Building = BTreeMap<Cache, Vec<(PartStep, Instant)>>;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Cache {
        number: u64,
        /// Whether it builds for an assistant only, which no notice in the window shows.
        unseen: bool,
    }

    impl Window {
        fn notes(self: &Arc<Self>, unseen: bool) -> Arc<CacheNotes> {
            let number = self.caches.fetch_add(1, Ordering::Relaxed);
            Arc::new(CacheNotes {
                window: Arc::clone(self),
                cache: Cache { number, unseen },
            })
        }

        fn building(&self) -> MutexGuard<'_, Building> {
            self.building.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    impl Builds {
        pub fn new(root: &Path) -> Self {
            Self {
                window: Arc::new(Window {
                    note: BuildNote::new(root),
                    building: Mutex::default(),
                    caches: AtomicU64::default(),
                }),
            }
        }

        /// The model cache of a project the app opens, which leaves out the steps another run
        /// of the app closed on.
        pub fn model_cache(&self) -> Arc<ModelCache> {
            self.cache(false)
        }

        /// Like [`Self::model_cache`], for a call of an assistant.
        pub fn assistant_cache(&self) -> Arc<ModelCache> {
            self.cache(true)
        }

        fn cache(&self, unseen: bool) -> Arc<ModelCache> {
            Arc::new(
                ModelCache::in_background(modules::kinds(), Arc::new(Threads)).with_notes(
                    self.window.notes(unseen),
                    self.window.note.left_over::<PartStep>(),
                ),
            )
        }

        /// Ends the note as the window closes. Only a step long enough in the kernel for its
        /// notice to offer Stop stays noted, any other was no reason to close the app, nor was one
        /// only an assistant builds.
        pub fn close(&self) {
            let long: Vec<PartStep> = self
                .window
                .building()
                .iter()
                .filter(|(cache, _)| !cache.unseen)
                .flat_map(|(_, steps)| steps)
                .filter(|(_, since)| since.elapsed() >= crate::build_notice::STOP_AFTER)
                .map(|(step, _)| *step)
                .collect();
            self.window.note.close(&long);
        }
    }

    /// What one cache notes in the note of its window.
    #[derive(Debug)]
    struct CacheNotes {
        window: Arc<Window>,
        cache: Cache,
    }

    impl model_cache::Notes for CacheNotes {
        fn building(&self, steps: &[(PartStep, Instant)]) {
            let mut building = self.window.building();
            if steps.is_empty() {
                building.remove(&self.cache);
            } else {
                building.insert(self.cache, steps.to_vec());
            }
            let all: Vec<PartStep> = building.values().flatten().map(|(step, _)| *step).collect();
            self.window.note.write(&all);
            // Held until here, so no other build's older list is written over this one.
            drop(building);
        }

        fn build_again(&self, part: DataId, step: Uuid) {
            self.window
                .note
                .forget(|noted: &PartStep| noted.part == part && noted.step.step == step);
        }

        fn beside(&self) -> Option<Arc<dyn model_cache::Notes>> {
            Some(self.window.notes(true))
        }
    }
}

/// Wakes the app whenever a build or background output lands, which redraws what showed a stand-in.
pub fn subscription() -> iced::Subscription<Message> {
    iced::Subscription::run(landing_messages)
}

fn landing_messages() -> impl Stream<Item = Message> {
    landings().map(|()| Message::ModelLanded)
}
