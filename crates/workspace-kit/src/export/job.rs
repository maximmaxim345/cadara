//! An export that runs while the window keeps drawing: how far it is, how it stops and how it lands.

use super::dialog::Saved;
use super::ExportError;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// How long an export runs before the dialog says so, so a quick one never flashes.
const SHOWN_AFTER: Duration = Duration::from_millis(300);

/// How long the end of the app or a workspace waits for an export to finish its files.
const ENDS_WITHIN: Duration = Duration::from_secs(2);

/// The exports whose work runs, a stopped one until it noticed.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// How many exports have files beside their places.
#[cfg(not(target_arch = "wasm32"))]
static UNFINISHED: AtomicUsize = AtomicUsize::new(0);

/// Whether an export runs, which lands with a wake of the app.
#[must_use]
pub fn running() -> bool {
    RUNNING.load(Ordering::SeqCst) > 0
}

/// Waits until no export has unfinished files on the disk, at most two seconds.
#[cfg(not(target_arch = "wasm32"))]
pub fn finish_files() {
    let start = std::time::Instant::now();
    while UNFINISHED.load(Ordering::SeqCst) > 0 && start.elapsed() < ENDS_WITHIN {
        std::thread::sleep(Duration::from_millis(1));
    }
}

const RUNS: u8 = 0;
const STOPPED: u8 = 1;
const PLACES_FILES: u8 = 2;

/// How far an export is, which its work writes and the dialog reads and stops.
#[derive(Debug)]
pub struct Progress {
    /// Tells the unfinished files of two exports into one folder apart.
    number: usize,
    stage: AtomicU8,
    /// Bodies meshed or STEP files written so far.
    made: AtomicUsize,
}

impl Default for Progress {
    fn default() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Self {
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            stage: AtomicU8::new(RUNS),
            made: AtomicUsize::new(0),
        }
    }
}

impl Progress {
    /// Has the export make no file, `false` once its files take their places, which it ends.
    pub fn stop(&self) -> bool {
        let stage = self
            .stage
            .compare_exchange(RUNS, STOPPED, Ordering::SeqCst, Ordering::SeqCst);
        stage != Err(PLACES_FILES)
    }

    pub(super) fn made_one(&self) {
        self.made.fetch_add(1, Ordering::Relaxed);
    }

    /// Fails with [`ExportError::Stopped`] once the export is stopped.
    pub(super) fn go_on(&self) -> Result<(), ExportError> {
        if self.stage.load(Ordering::SeqCst) == STOPPED {
            return Err(ExportError::Stopped);
        }
        Ok(())
    }

    /// Lets the files take their places, from when on nothing stops the export.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn place_files(&self) -> Result<(), ExportError> {
        self.stage
            .compare_exchange(RUNS, PLACES_FILES, Ordering::SeqCst, Ordering::SeqCst)
            .map(|_| ())
            .map_err(|_| ExportError::Stopped)
    }

    /// Where the export writes file `at` before it takes its place in `folder`.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn staged(&self, folder: &Path, at: usize) -> PathBuf {
        folder.join(format!(
            ".cadara-export-{}-{}-{at}",
            std::process::id(),
            self.number
        ))
    }
}

/// Files written beside their places. Dropping it removes the ones that took none.
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct Staged<'a> {
    progress: &'a Progress,
    files: Vec<PathBuf>,
}

#[cfg(not(target_arch = "wasm32"))]
impl<'a> Staged<'a> {
    pub fn new(progress: &'a Progress) -> Self {
        UNFINISHED.fetch_add(1, Ordering::SeqCst);
        Self {
            progress,
            files: Vec::new(),
        }
    }

    /// The next file, in the `folder` of its place.
    pub fn create(&mut self, folder: &Path) -> std::io::Result<std::fs::File> {
        let path = self.progress.staged(folder, self.files.len());
        let file = std::fs::File::create(&path)?;
        self.files.push(path);
        Ok(file)
    }

    /// Writes `bytes` to the `file` created last, giving back where it lies until it takes its
    /// place.
    pub fn write(&self, file: &mut std::fs::File, bytes: &[u8]) -> Result<PathBuf, ExportError> {
        write_until_stopped(file, bytes, self.progress)?;
        // A full quota on a network drive shows only here, before the old file is gone.
        file.sync_all()?;
        Ok(self
            .files
            .last()
            .expect("the file was just created")
            .clone())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Staged<'_> {
    fn drop(&mut self) {
        for file in &self.files {
            // One that took its place has nothing to remove.
            let _ = std::fs::remove_file(file);
        }
        UNFINISHED.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Writes `bytes` in pieces, so a stopped export ends soon also on a slow disk.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn write_until_stopped(
    file: &mut std::fs::File,
    bytes: &[u8],
    progress: &Progress,
) -> Result<(), ExportError> {
    use std::io::Write;
    for piece in bytes.chunks(1 << 20) {
        progress.go_on()?;
        file.write_all(piece)?;
    }
    progress.go_on()
}

/// What the shell says of an export that made its files.
pub(super) fn made_line(made: &str) -> String {
    let verb = if cfg!(target_arch = "wasm32") {
        "Downloading"
    } else {
        "Exported"
    };
    format!("{verb} {made}")
}

pub(super) fn failed_line(error: &ExportError) -> String {
    format!("Export failed. {error}")
}

/// Sends how an export ended. Dropping it wakes the app, which reads a crash when nothing was sent.
struct Landing(Option<mpsc::Sender<Result<Saved, ExportError>>>);

impl Landing {
    fn send(&self, result: Result<Saved, ExportError>) {
        if let Some(send) = &self.0 {
            // Nobody waits for the end of a stopped export.
            let _ = send.send(result);
        }
    }
}

impl Drop for Landing {
    fn drop(&mut self) {
        self.0 = None;
        RUNNING.fetch_sub(1, Ordering::SeqCst);
        crate::background::wake();
    }
}

/// An export the dialog shows. Dropping it stops the export.
#[derive(Debug)]
pub(super) struct Job {
    progress: Arc<Progress>,
    landing: mpsc::Receiver<Result<Saved, ExportError>>,
    /// The files it makes, as the dialog names them.
    files: String,
    /// How many of what it makes one after another.
    steps: (usize, &'static str),
    since: iced::time::Instant,
    /// Whether it started without an open dialog, which then shows no error.
    pub alone: bool,
    /// What runs it away from the page, which ends with this.
    #[cfg(target_arch = "wasm32")]
    away: Option<Box<dyn std::any::Any>>,
}

/// Runs the request of an export in another instance of the program and hands on the file it made,
/// at once when none runs. Dropping what this returns ends that instance.
#[cfg(target_arch = "wasm32")]
pub type Away = fn(
    Vec<u8>,
    Box<dyn FnOnce(Result<js_sys::Uint8Array, ExportError>)>,
) -> Option<Box<dyn std::any::Any>>;

/// How the exports of the web leave the page, which makes the files itself without one.
#[cfg(target_arch = "wasm32")]
pub static AWAY: std::sync::OnceLock<Away> = std::sync::OnceLock::new();

impl Job {
    /// Runs `work`, which makes `files` in `steps`, on a thread.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn start(
        files: String,
        steps: (usize, &'static str),
        work: impl FnOnce(&Progress) -> Result<Saved, ExportError> + Send + 'static,
    ) -> Self {
        let (job, landing) = Self::new(files, steps);
        let progress = Arc::clone(&job.progress);
        crate::background::spawn_kernel_work(move || {
            landing.send(work(&progress));
        });
        job
    }

    /// Has `request` run away from the page and `offer` take the bytes of `file` it makes.
    #[cfg(target_arch = "wasm32")]
    pub fn start(
        file: String,
        request: Result<Vec<u8>, ExportError>,
        offer: impl FnOnce(&js_sys::Uint8Array) -> Result<Saved, ExportError> + 'static,
    ) -> Self {
        let (mut job, landing) = Self::new(file, (1, "body"));
        match request {
            Ok(request) => {
                let landed: Box<dyn FnOnce(Result<js_sys::Uint8Array, ExportError>)> =
                    Box::new(move |bytes| {
                        landing.send(bytes.and_then(|bytes| offer(&bytes)));
                    });
                if let Some(away) = AWAY.get() {
                    job.away = away(request, landed);
                } else {
                    landed(super::remote::serve(&request).map(|file| file.as_slice().into()));
                }
            }
            Err(e) => landing.send(Err(e)),
        }
        job
    }

    /// An export that ended as `result` says before a thread or worker took it.
    pub fn ended(result: Result<Saved, ExportError>) -> Self {
        let (job, landing) = Self::new(String::new(), (0, "body"));
        landing.send(result);
        job
    }

    fn new(files: String, steps: (usize, &'static str)) -> (Self, Landing) {
        let (send, landing) = mpsc::channel();
        RUNNING.fetch_add(1, Ordering::SeqCst);
        let job = Self {
            progress: Arc::new(Progress::default()),
            landing,
            files,
            steps,
            since: iced::time::Instant::now(),
            alone: false,
            #[cfg(target_arch = "wasm32")]
            away: None,
        };
        (job, Landing(Some(send)))
    }

    /// How the export ended, once it did.
    pub fn landed(&self) -> Option<Result<Saved, ExportError>> {
        match self.landing.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(ExportError::Crashed)),
        }
    }

    pub fn stop(&self) -> bool {
        self.progress.stop()
    }

    /// Stops the export and says so, or how it ended when it is too late to stop it.
    pub fn end(self) -> String {
        let ended = self.landed().or_else(|| {
            if self.stop() {
                return Some(Err(ExportError::Stopped));
            }
            // The files take their places, which seldom takes longer than a moment.
            match self.landing.recv_timeout(ENDS_WITHIN) {
                Ok(result) => Some(result),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => Some(Err(ExportError::Crashed)),
            }
        });
        let files = &self.files;
        match ended {
            Some(Ok(Saved::Made(made))) => made_line(&made),
            None => format!("The export of {files} is still being written."),
            Some(Err(e)) if !matches!(e, ExportError::Stopped) => failed_line(&e),
            Some(_) => format!("The export of {files} stopped."),
        }
    }

    /// What it does and for how long, once it runs long enough to say so.
    pub fn line(&self) -> Option<String> {
        let running = self.since.elapsed();
        if running < SHOWN_AFTER {
            return None;
        }
        let (steps, what) = self.steps;
        let step = if steps > 1 {
            let step = (self.progress.made.load(Ordering::Relaxed) + 1).min(steps);
            format!(", {what} {step} of {steps}")
        } else {
            String::new()
        };
        Some(format!(
            "Exporting {}{step}, {} s",
            self.files,
            running.as_secs()
        ))
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.progress.stop();
    }
}
