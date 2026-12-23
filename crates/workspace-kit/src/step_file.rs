//! STEP files read away from the drawing thread, natively on a thread and on the web in the worker
//! of their project, and compared there with the imports they replace.

use model_cache::ModelCache;
use modeling_module::operation::import::{Outline, Replacement, Revision};
use project::{Attachment, ProjectView};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// The files read or compared right now.
static WORKING: AtomicUsize = AtomicUsize::new(0);

/// Whether any file is read or compared.
pub fn working() -> bool {
    WORKING.load(Ordering::Relaxed) > 0
}

/// Counts in [`working`] while it lives.
struct Work;

impl Work {
    fn start() -> Self {
        WORKING.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        WORKING.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A file once read.
pub struct StepFile {
    pub contents: Arc<Attachment>,
    pub outline: Outline,
}

/// The file once read, or why it can't be imported.
pub type ReadOutcome = Result<StepFile, String>;

/// What a file changes of each import it was compared with, or why it can't be told.
pub type CompareOutcome = Vec<Result<Revision, String>>;

/// Asks for a STEP or STL file.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn pick() -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .add_filter(
            "STEP and STL",
            &["step", "stp", "stl", "STEP", "STP", "STL"],
        )
        .pick_file()
}

/// Name and bytes of the STEP or STL file the user picks, `None` when they cancel or reading it fails.
#[cfg(target_arch = "wasm32")]
#[expect(
    clippy::future_not_send,
    reason = "JS values are bound to the browser thread"
)]
pub async fn pick() -> Option<(String, Vec<u8>)> {
    crate::ui::upload::pick(Some(".step,.stp,.stl")).await
}

pub use away::{Comparing, Reading};

#[cfg(not(target_arch = "wasm32"))]
mod away {
    use super::{
        CompareOutcome, ModelCache, ProjectView, ReadOutcome, Replacement, StepFile, Work,
    };
    use crate::background::spawner;
    use modeling_module::operation::import;
    use occara::step::ReadWatch;
    use project::Attachment;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    /// What a thread leaves for the drawing thread.
    struct Slot<T>(Mutex<Option<T>>);

    impl<T> Default for Slot<T> {
        fn default() -> Self {
            Self(Mutex::new(None))
        }
    }

    impl<T> Slot<T> {
        fn put(&self, value: T) {
            *self
                .0
                .lock()
                .expect("no thread panics while holding the lock") = Some(value);
        }

        fn take(&self) -> Option<T> {
            self.0
                .lock()
                .expect("no thread panics while holding the lock")
                .take()
        }
    }

    /// A thread reading a file, stopped once this is dropped.
    pub struct Reading(Arc<Shared>, #[allow(dead_code)] Work);

    #[derive(Default)]
    struct Shared {
        watch: ReadWatch,
        outcome: Slot<ReadOutcome>,
    }

    impl Reading {
        #[must_use]
        pub fn start(file: PathBuf) -> Self {
            Self::spawn(move |watch| match std::fs::read(&file) {
                Ok(bytes) => {
                    let contents = Arc::new(Attachment::new(bytes));
                    let outcome = read(Arc::clone(&contents), watch)?;
                    if outcome.is_ok() {
                        // The thread that saves the project draws too.
                        contents.keep_deflated(project::format::deflate(&contents));
                    }
                    Some(outcome)
                }
                Err(e) => Some(Err(e.to_string())),
            })
        }

        /// Reads a file the project holds.
        #[must_use]
        pub fn again(_cache: Arc<ModelCache>, contents: Arc<Attachment>) -> Self {
            Self::spawn(move |watch| read(contents, watch))
        }

        fn spawn(read: impl FnOnce(&ReadWatch) -> Option<ReadOutcome> + Send + 'static) -> Self {
            let shared = Arc::<Shared>::default();
            let reads = Arc::clone(&shared);
            spawner().spawn(Box::new(move || {
                if let Some(outcome) = read(&reads.watch) {
                    reads.outcome.put(outcome);
                }
            }));
            Self(shared, Work::start())
        }

        #[must_use]
        pub fn percent(&self) -> u8 {
            self.0.watch.percent()
        }

        #[must_use]
        pub fn take_outcome(&self) -> Option<ReadOutcome> {
            self.0.outcome.take()
        }
    }

    impl Drop for Reading {
        fn drop(&mut self) {
            self.0.watch.stop();
        }
    }

    /// `None` once `watch` stopped it.
    fn read(contents: Arc<Attachment>, watch: &ReadWatch) -> Option<ReadOutcome> {
        // The drawing thread asks for the id when it adds the file.
        let _ = contents.id();
        let read = import::read_ahead(&contents, watch)?;
        Some(
            read.map(|outline| StepFile { contents, outline })
                .map_err(|e| e.to_string()),
        )
    }

    /// A thread comparing a file with the imports it replaces.
    pub struct Comparing(Arc<Slot<CompareOutcome>>, #[allow(dead_code)] Work);

    impl Comparing {
        #[must_use]
        pub fn start(
            _cache: &Arc<ModelCache>,
            view: Arc<ProjectView>,
            replacements: Vec<Replacement>,
            file: Arc<Attachment>,
        ) -> Self {
            let slot = Arc::<Slot<CompareOutcome>>::default();
            let results = Arc::clone(&slot);
            spawner().spawn(Box::new(move || {
                let compared = replacements.iter().map(|replacement| {
                    import::compare(&view, replacement, &file).map_err(|e| e.to_string())
                });
                results.put(compared.collect());
            }));
            Self(slot, Work::start())
        }

        #[must_use]
        pub fn take_outcome(&self) -> Option<CompareOutcome> {
            self.0.take()
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod away {
    use super::{
        CompareOutcome, ModelCache, ProjectView, ReadOutcome, Replacement, StepFile, Work,
    };
    use model_cache::ReadState;
    use modeling_module::operation::import;
    use occara::step::ReadWatch;
    use project::Attachment;
    use std::sync::Arc;

    const FAILED: &str =
        "The browser could not read it. It may be too large for the memory a page gets.";

    /// A file the worker of a project works on.
    struct Request {
        cache: Arc<ModelCache>,
        /// `None` without a worker, where the page works on the file itself.
        id: Option<u64>,
        _work: Work,
    }

    impl Request {
        fn new(cache: Arc<ModelCache>, id: Option<u64>) -> Self {
            Self {
                cache,
                id,
                _work: Work::start(),
            }
        }

        fn state(&self) -> ReadState {
            self.id
                .and_then(|id| self.cache.read_state(id))
                .unwrap_or(ReadState::Abandoned)
        }
    }

    impl Drop for Request {
        fn drop(&mut self) {
            if let Some(id) = self.id {
                self.cache.end_read(id);
            }
        }
    }

    /// A file the worker of a project reads, stopped once this is dropped.
    pub struct Reading {
        request: Request,
        contents: Arc<Attachment>,
    }

    impl Reading {
        #[must_use]
        pub fn start(cache: Arc<ModelCache>, bytes: Vec<u8>) -> Self {
            Self::read(cache, Arc::new(Attachment::new(bytes)), true)
        }

        /// Reads a file the project holds.
        #[must_use]
        pub fn again(cache: Arc<ModelCache>, contents: Arc<Attachment>) -> Self {
            Self::read(cache, contents, false)
        }

        fn read(cache: Arc<ModelCache>, contents: Arc<Attachment>, to_store: bool) -> Self {
            let id = cache.read_file(Arc::clone(&contents), to_store);
            Self {
                request: Request::new(cache, id),
                contents,
            }
        }

        #[must_use]
        pub fn percent(&self) -> u8 {
            match self.request.state() {
                ReadState::Running(percent) => percent,
                _ => 100,
            }
        }

        #[must_use]
        pub fn take_outcome(&self) -> Option<ReadOutcome> {
            let read = match self.request.state() {
                ReadState::Running(_) => return None,
                ReadState::Read(read) => read,
                ReadState::Failed | ReadState::Compared(_) => return Some(Err(FAILED.into())),
                ReadState::Abandoned => import::read_ahead(&self.contents, &ReadWatch::new())
                    .expect("nothing stops this read"),
            };
            Some(
                read.map(|outline| StepFile {
                    contents: Arc::clone(&self.contents),
                    outline,
                })
                .map_err(|e| e.to_string()),
            )
        }
    }

    /// The worker of a project comparing a file with the imports it replaces, stopped once this is
    /// dropped.
    pub struct Comparing {
        request: Request,
        view: Arc<ProjectView>,
        replacements: Vec<Replacement>,
        file: Arc<Attachment>,
    }

    impl Comparing {
        #[must_use]
        pub fn start(
            cache: &Arc<ModelCache>,
            view: Arc<ProjectView>,
            replacements: Vec<Replacement>,
            file: Arc<Attachment>,
        ) -> Self {
            let id = cache.compare_file(Arc::clone(&view), replacements.clone(), Arc::clone(&file));
            Self {
                request: Request::new(Arc::clone(cache), id),
                view,
                replacements,
                file,
            }
        }

        #[must_use]
        pub fn take_outcome(&self) -> Option<CompareOutcome> {
            let compared = match self.request.state() {
                ReadState::Running(_) => return None,
                ReadState::Compared(compared) => compared,
                ReadState::Failed | ReadState::Read(_) => {
                    return Some(vec![Err(FAILED.into()); self.replacements.len()]);
                }
                ReadState::Abandoned => self
                    .replacements
                    .iter()
                    .map(|replacement| import::compare(&self.view, replacement, &self.file))
                    .collect(),
            };
            let told = compared.into_iter();
            Some(
                told.map(|compared| compared.map_err(|e| e.to_string()))
                    .collect(),
            )
        }
    }
}
