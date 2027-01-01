//! An export that runs while the window keeps drawing: how far it is, how it stops and how it lands.

use super::dialog::Saved;
use super::ExportError;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How long an export runs before it says so and leaves its dialog, so a quick one never flashes.
const SHOWN_AFTER: Duration = Duration::from_millis(500);

/// How long the end of the app waits for an export to finish its files.
#[cfg(not(target_arch = "wasm32"))]
const ENDS_WITHIN: Duration = Duration::from_secs(2);

/// The exports whose work runs, a stopped one until it noticed.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// How many exports write files or put them in their places.
#[cfg(not(target_arch = "wasm32"))]
static UNFINISHED: AtomicUsize = AtomicUsize::new(0);

/// Keep the shutdown wait active from before creation until cleanup of an
/// export's temporary files. This includes exports outside the dialog.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub struct Unfinished(());

/// Register an export before creating its first temporary file.
#[cfg(not(target_arch = "wasm32"))]
pub fn unfinished() -> Unfinished {
    UNFINISHED.fetch_add(1, Ordering::SeqCst);
    Unfinished(())
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Unfinished {
    fn drop(&mut self) {
        UNFINISHED.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The files beside their places, of all exports.
#[cfg(not(target_arch = "wasm32"))]
static BESIDE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Whether an export runs, which lands with a wake of the app.
#[must_use]
pub fn running() -> bool {
    RUNNING.load(Ordering::SeqCst) > 0
}

/// Waits until no export works on its files, at most two seconds, and removes the ones a stopped
/// export left beside their places, since the body it still meshes can take minutes.
#[cfg(not(target_arch = "wasm32"))]
pub fn finish_files() {
    let start = std::time::Instant::now();
    while UNFINISHED.load(Ordering::SeqCst) > 0 && start.elapsed() < ENDS_WITHIN {
        std::thread::sleep(Duration::from_millis(1));
    }
    for file in lock_beside().drain(..) {
        // One that took its place has nothing to remove.
        let _ = std::fs::remove_file(file);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn lock_beside() -> MutexGuard<'static, Vec<PathBuf>> {
    BESIDE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The files an export makes, as its dialog and notices name them.
#[derive(Debug, Clone)]
pub struct Making {
    /// How many files go into the folder `name`, else `name` is the one file.
    several: Option<usize>,
    name: String,
}

impl Making {
    pub(super) const fn one(file: String) -> Self {
        Self {
            several: None,
            name: file,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) const fn several(files: usize, folder: String) -> Self {
        Self {
            several: Some(files),
            name: folder,
        }
    }

    /// That the export of them runs, like "Lamp.stl is still being exported."
    #[must_use]
    pub fn still_exported(&self) -> String {
        let Self { several, name } = self;
        several.map_or_else(
            || format!("{name} is still being exported."),
            |files| format!("{files} files are still being exported to {name}."),
        )
    }

    /// That another export waits for them.
    pub(super) fn busy(&self) -> String {
        let they_are = self.several.map_or("it is", |_| "they are");
        format!(
            "{} Export again once {they_are} done.",
            self.still_exported()
        )
    }

    /// That they take their places, which nothing stops and the end of the app can cut off.
    #[must_use]
    pub fn being_written(&self) -> String {
        let Self { several, name } = self;
        several.map_or_else(
            || {
                format!(
                    "{name} is being written right now. Closing Hinagata before it is done can \
                     leave it incomplete."
                )
            },
            |files| {
                format!(
                    "{files} files are being written to {name} right now. Closing Hinagata before \
                     they are done can leave some of them missing or incomplete."
                )
            },
        )
    }
}

/// `Lamp.stl` or `3 files to Prints`.
impl std::fmt::Display for Making {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(files) = self.several {
            write!(f, "{files} files to ")?;
        }
        f.write_str(&self.name)
    }
}

/// The export that runs, until its [`Job`] goes. Only one runs at a time, since each can take as
/// much memory as the model.
static CURRENT: Mutex<Option<(Arc<Progress>, Making)>> = Mutex::new(None);

/// The files the export that runs makes, which no other starts beside. One that ended with a
/// question for its dialog holds up no other.
pub(super) fn current() -> Option<Making> {
    let current = lock_current().clone();
    current.and_then(|(progress, files)| (!progress.asks.load(Ordering::SeqCst)).then_some(files))
}

fn lock_current() -> MutexGuard<'static, Option<(Arc<Progress>, Making)>> {
    CURRENT.lock().unwrap_or_else(PoisonError::into_inner)
}

const RUNS: u8 = 0;
const STOPPED: u8 = 1;
const PLACES_FILES: u8 = 2;
const HANDED: u8 = 3;

/// How far an export is, which its work writes and the dialog reads and stops.
#[derive(Debug)]
pub struct Progress {
    /// Tells the unfinished files of two exports into one folder apart.
    #[cfg(not(target_arch = "wasm32"))]
    number: usize,
    stage: AtomicU8,
    /// Nothing is left that the dialog may have to ask, like whether to replace files.
    asked: AtomicBool,
    /// It ended with files the dialog has to ask about.
    asks: AtomicBool,
    /// Bodies meshed or STEP files written so far.
    made: AtomicUsize,
}

impl Default for Progress {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            stage: AtomicU8::new(RUNS),
            asked: AtomicBool::new(false),
            asks: AtomicBool::new(false),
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
        !matches!(stage, Err(PLACES_FILES | HANDED))
    }

    /// Lets the export go on without its dialog, which has nothing left to ask.
    pub(super) fn asked(&self) {
        self.asked.store(true, Ordering::SeqCst);
    }

    /// Ends the export with a question of its dialog, so another may run before that is answered.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn asks(&self) {
        self.asks.store(true, Ordering::SeqCst);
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

    /// A program has the finished file, so nothing is lost with the export any more.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn handed(&self) {
        self.stage.store(HANDED, Ordering::SeqCst);
    }

    /// Where the export writes file `at` before it takes its place in `folder`.
    ///
    /// Programs in two sandboxes may have the same process id, so the name has one of its own that
    /// nobody else can know, and no file or link of theirs is there.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn staged(&self, folder: &Path, at: usize) -> PathBuf {
        folder.join(format!(".cadara-export-{}-{}-{at}", *PROGRAM, self.number))
    }
}

/// Names this run of the program in the names of its files.
#[cfg(not(target_arch = "wasm32"))]
static PROGRAM: std::sync::LazyLock<uuid::fmt::Simple> =
    std::sync::LazyLock::new(|| uuid::Uuid::new_v4().simple());

/// Has the bytes of `file` on the disk.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn sync(file: &std::fs::File) -> std::io::Result<()> {
    let synced = file.sync_all();
    #[cfg(target_os = "macos")]
    if synced.is_err() {
        // `sync_all` has the drive empty its cache, which only local file systems know.
        // SAFETY: `file` is open during the call.
        if unsafe { libc::fsync(std::os::fd::AsRawFd::as_raw_fd(file)) } == 0 {
            return Ok(());
        }
    }
    synced
}

/// Files written beside their places. Dropping it removes the ones that took none.
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct Staged<'a> {
    progress: &'a Progress,
    files: Vec<PathBuf>,
    _unfinished: Unfinished,
}

#[cfg(not(target_arch = "wasm32"))]
impl<'a> Staged<'a> {
    pub fn new(progress: &'a Progress) -> Self {
        Self {
            progress,
            files: Vec::new(),
            _unfinished: unfinished(),
        }
    }

    /// The next file, in the `folder` of its place.
    pub fn create(&mut self, folder: &Path) -> std::io::Result<std::fs::File> {
        let path = self.progress.staged(folder, self.files.len());
        let file = std::fs::File::create(&path)?;
        lock_beside().push(path.clone());
        self.files.push(path);
        Ok(file)
    }

    /// What `work` gives, which touches no file, so the end of the app doesn't wait for it.
    pub fn between<T>(
        &self,
        work: impl FnOnce() -> Result<T, ExportError>,
    ) -> Result<T, ExportError> {
        struct Back;
        impl Drop for Back {
            fn drop(&mut self) {
                UNFINISHED.fetch_add(1, Ordering::SeqCst);
            }
        }
        UNFINISHED.fetch_sub(1, Ordering::SeqCst);
        let back = Back;
        let made = work();
        drop(back);
        // An app that ends meanwhile stopped the export and removes the files so far.
        self.progress.go_on()?;
        made
    }

    /// Writes `bytes` to the `file` created last, giving back where it lies until it takes its
    /// place.
    pub fn write(&self, file: &mut std::fs::File, bytes: &[u8]) -> Result<PathBuf, ExportError> {
        write_until_stopped(file, bytes, self.progress)?;
        // A full quota on a network drive shows only here, before the old file is gone.
        sync(file)?;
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
        lock_beside().retain(|file| !self.files.contains(file));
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
    // They say what became of the file.
    #[cfg(not(target_arch = "wasm32"))]
    if matches!(error, ExportError::Slicer(_) | ExportError::Print { .. }) {
        return error.to_string();
    }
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

/// An export that runs, held by its dialog and then by the shell. Dropping it stops the export.
#[derive(Debug)]
pub struct Job {
    progress: Arc<Progress>,
    landing: mpsc::Receiver<Result<Saved, ExportError>>,
    files: Making,
    /// How many of what it makes one after another.
    steps: (usize, &'static str),
    since: iced::time::Instant,
    /// Whether it started without an open dialog, which then shows no error.
    pub(super) alone: bool,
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
    pub(super) fn start(
        files: Making,
        steps: (usize, &'static str),
        work: impl FnOnce(&Progress) -> Result<Saved, ExportError> + Send + 'static,
    ) -> Self {
        let (job, landing) = Self::new(files, steps);
        job.take_turn();
        let progress = Arc::clone(&job.progress);
        crate::background::spawn_kernel_work(move || {
            landing.send(work(&progress));
        });
        job
    }

    /// Has `request` run away from the page and `offer` take the bytes of `file` it makes.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn start(
        file: String,
        request: Result<Vec<u8>, ExportError>,
        offer: impl FnOnce(&js_sys::Uint8Array) -> Result<Saved, ExportError> + 'static,
    ) -> Self {
        let (mut job, landing) = Self::new(Making::one(file), (1, "body"));
        job.take_turn();
        job.asked();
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
    pub(super) fn ended(result: Result<Saved, ExportError>) -> Self {
        let (job, landing) = Self::new(Making::one(String::new()), (0, "body"));
        landing.send(result);
        job
    }

    fn new(files: Making, steps: (usize, &'static str)) -> (Self, Landing) {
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

    /// No other export starts before this one goes.
    fn take_turn(&self) {
        *lock_current() = Some((Arc::clone(&self.progress), self.files.clone()));
    }

    /// How the export ended, once it did.
    pub(super) fn landed(&self) -> Option<Result<Saved, ExportError>> {
        match self.landing.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(ExportError::Crashed)),
        }
    }

    /// Has it make no file, `false` once its files take their places, which it ends.
    #[must_use]
    pub fn stop(&self) -> bool {
        self.progress.stop()
    }

    /// Lets it leave its dialog, which has nothing left to ask.
    pub(super) fn asked(&self) {
        self.progress.asked();
    }

    #[must_use]
    pub const fn files(&self) -> &Making {
        &self.files
    }

    /// Whether its files take their places, too late to stop it.
    #[must_use]
    pub fn places_files(&self) -> bool {
        self.progress.stage.load(Ordering::SeqCst) == PLACES_FILES
    }

    /// Whether a program has its finished file, so the app can close without a word.
    #[must_use]
    pub fn handed(&self) -> bool {
        self.progress.stage.load(Ordering::SeqCst) == HANDED
    }

    /// Whether it runs long enough to leave its dialog, or `now` leaves, with nothing left to ask.
    pub(super) fn leaves_dialog(&self, now: bool) -> bool {
        self.progress.asked.load(Ordering::SeqCst) && (now || self.since.elapsed() >= SHOWN_AFTER)
    }

    /// What the shell says once an export without a dialog ended, an error when it made no file.
    ///
    /// # Errors
    /// Returns why the export made no file.
    #[must_use]
    pub fn outcome(&self) -> Option<Result<String, String>> {
        Some(match self.landed()? {
            Ok(Saved::Made(made)) => Ok(made_line(&made)),
            Ok(Saved::Handed(line)) => Ok(line),
            #[cfg(not(target_arch = "wasm32"))]
            Ok(Saved::Exists(_)) => {
                unreachable!("an export leaves its dialog once the folder was looked through")
            }
            Err(e) => Err(failed_line(&e)),
        })
    }

    /// What it does and for how long, once it runs long enough to say so.
    pub(super) fn line(&self) -> Option<String> {
        self.line_parts().map(|parts| parts.concat())
    }

    /// What it does and for how long, once it runs long enough to say so, as what stands before
    /// the name of its file or folder, that name and what stands after it, like the ending.
    #[must_use]
    pub fn line_parts(&self) -> Option<[String; 3]> {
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
        let Making { several, name } = &self.files;
        let before = several.map_or_else(
            || "Exporting ".to_owned(),
            |files| format!("Exporting {files} files to "),
        );
        let (name, ending) = match name.rfind('.') {
            Some(dot) if several.is_none() => name.split_at(dot),
            _ => (name.as_str(), ""),
        };
        let after = format!("{ending}{step}, {} s", running.as_secs());
        Some([before, name.to_owned(), after])
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.progress.stop();
        lock_current().take_if(|(progress, _)| Arc::ptr_eq(progress, &self.progress));
    }
}
