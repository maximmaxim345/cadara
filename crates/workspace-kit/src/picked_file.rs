//! Files the user picks. Natively a thread reads, checks, hashes and deflates them, so the view
//! keeps drawing. In the browser the picker hands over the bytes.

use project::Attachment;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// How long a read runs before a notice tells of it.
pub const SHOW_AFTER: Duration = Duration::from_millis(300);

/// The files read or compared right now.
static WORKING: AtomicUsize = AtomicUsize::new(0);

/// Whether any file is read or compared.
pub fn working() -> bool {
    WORKING.load(Ordering::Relaxed) > 0
}

/// Counts in [`working`] while it lives.
pub(crate) struct Work;

impl Work {
    pub(crate) fn start() -> Self {
        WORKING.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        WORKING.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A file once read, with what its check found in it.
pub struct PickedFile<T> {
    pub contents: Arc<Attachment>,
    pub found: T,
}

/// The file once read, or why it can't be used.
pub type Outcome<T> = Result<PickedFile<T>, String>;

#[cfg(not(target_arch = "wasm32"))]
pub use native::Reading;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod native {
    use super::{Outcome, PickedFile, Work};
    use crate::background::spawner;
    use occara::step::ReadWatch;
    use project::Attachment;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    /// What a thread leaves for the drawing thread.
    pub struct Slot<T>(Mutex<Option<T>>);

    impl<T> Default for Slot<T> {
        fn default() -> Self {
            Self(Mutex::new(None))
        }
    }

    impl<T> Slot<T> {
        pub fn put(&self, value: T) {
            *self
                .0
                .lock()
                .expect("no thread panics while holding the lock") = Some(value);
        }

        pub fn take(&self) -> Option<T> {
            self.0
                .lock()
                .expect("no thread panics while holding the lock")
                .take()
        }
    }

    /// A thread reading a file, stopped once this is dropped.
    pub struct Reading<T> {
        shared: Arc<Shared<T>>,
        _work: Work,
    }

    struct Shared<T> {
        watch: ReadWatch,
        outcome: Slot<Result<T, String>>,
    }

    impl<T: Send + 'static> Reading<T> {
        /// Reads `file` and lets `unpack` turn its bytes into what is asked for, or say why it
        /// can't, `None` once the watch stopped it.
        #[must_use]
        pub fn bytes(
            file: PathBuf,
            unpack: impl FnOnce(Vec<u8>, &ReadWatch) -> Option<Result<T, String>> + Send + 'static,
        ) -> Self {
            Self::spawn(move |watch| match std::fs::read(&file) {
                Ok(bytes) => unpack(bytes, watch),
                Err(e) => {
                    log::error!("reading {} failed: {e}", file.display());
                    Some(Err(storage::files::LoadError::from(e).to_string()))
                }
            })
        }

        fn spawn(
            read: impl FnOnce(&ReadWatch) -> Option<Result<T, String>> + Send + 'static,
        ) -> Self {
            let shared = Arc::new(Shared {
                watch: ReadWatch::default(),
                outcome: Slot::default(),
            });
            let reads = Arc::clone(&shared);
            spawner().spawn(Box::new(move || {
                if let Some(outcome) = read(&reads.watch) {
                    reads.outcome.put(outcome);
                }
            }));
            Self {
                shared,
                _work: Work::start(),
            }
        }
    }

    impl<T: Send + 'static> Reading<PickedFile<T>> {
        /// Reads `file` and lets `check` say what it holds or why it can't be used, `None` once
        /// the watch stopped it. A file that can be used is also deflated for the store.
        #[must_use]
        pub fn start(
            file: PathBuf,
            check: impl FnOnce(&Arc<Attachment>, &ReadWatch) -> Option<Result<T, String>>
                + Send
                + 'static,
        ) -> Self {
            Self::bytes(file, move |bytes, watch| {
                let contents = Arc::new(Attachment::new(bytes));
                let outcome = Self::checked(contents, watch, check)?;
                if let Ok(picked) = &outcome {
                    if watch.stopped() {
                        return None;
                    }
                    // The thread that saves the project draws too.
                    let deflated = project::format::deflate(&picked.contents);
                    picked.contents.keep_deflated(deflated);
                }
                Some(outcome)
            })
        }

        /// Lets `check` read a file the project holds.
        #[must_use]
        pub fn again(
            contents: Arc<Attachment>,
            check: impl FnOnce(&Arc<Attachment>, &ReadWatch) -> Option<Result<T, String>>
                + Send
                + 'static,
        ) -> Self {
            Self::spawn(move |watch| Self::checked(contents, watch, check))
        }

        fn checked(
            contents: Arc<Attachment>,
            watch: &ReadWatch,
            check: impl FnOnce(&Arc<Attachment>, &ReadWatch) -> Option<Result<T, String>>,
        ) -> Option<Outcome<T>> {
            // The drawing thread asks for the id when it adds the file.
            let _ = contents.id();
            Some(check(&contents, watch)?.map(|found| PickedFile { contents, found }))
        }
    }

    impl<T> Reading<T> {
        /// How far the check got with the file.
        #[must_use]
        pub fn percent(&self) -> u8 {
            self.shared.watch.percent()
        }

        #[must_use]
        pub fn take_outcome(&self) -> Option<Result<T, String>> {
            self.shared.outcome.take()
        }
    }

    impl<T> Drop for Reading<T> {
        fn drop(&mut self) {
            self.shared.watch.stop();
        }
    }
}
