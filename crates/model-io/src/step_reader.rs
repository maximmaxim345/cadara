//! Reading STEP files in a child process.
//!
//! A damaged file can make the kernel reach for memory that isn't there, which ends the process it
//! runs in. So the app starts itself once more for each file, hands it the bytes, and takes over what it read ([`modeling_module::operation::import`]).
//!
//! The child gets the file through its standard input and answers through its standard output. The
//! kernel prints there too, so each part of an answer starts with a mark.

mod confine;

use modeling_module::operation::import::{answer, AWAY};
use modeling_module::step_error::ImportError;
use occara::step::ReadWatch;
use std::ffi::OsString;
use std::io::{self, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

pub use confine::confine;

/// The argument the app starts itself with to read a file.
pub const ARGUMENT: &str = "--read-step-file";

/// Starts each part of an answer. Its first byte is not in it again.
const MARK: [u8; 8] = *b"\0STEP:\xff\x01";
const READY: u8 = b'r';
const PERCENT: u8 = b'p';
const TREE: u8 = b't';
const ERROR: u8 = b'e';

/// How often a waiting read looks whether it is stopped.
const TICK: Duration = Duration::from_millis(50);
/// Reads at once at most, since a large file takes gigabytes of memory while it is read.
const AT_ONCE: usize = 4;
/// Enough for the deep recursions of the kernel, like the main thread has on most systems.
const STACK: usize = 8 << 20;

/// Of the variables of the app the child needs only those that say where libraries lie.
const VARIABLES: [&str; 4] = [
    "LD_LIBRARY_PATH",
    "DYLD_LIBRARY_PATH",
    "DYLD_FALLBACK_LIBRARY_PATH",
    "SYSTEMROOT",
];

/// The program that reads STEP files, which calls [`serve`].
#[derive(Debug, Clone)]
pub struct Reader {
    program: PathBuf,
    args: Vec<OsString>,
    patience: Option<Duration>,
}

/// The one [`Reader::install`] set.
static READER: OnceLock<Reader> = OnceLock::new();

impl Reader {
    #[must_use]
    pub const fn new(program: PathBuf, args: Vec<OsString>) -> Self {
        Self {
            program,
            args,
            patience: None,
        }
    }

    /// This program, which has to call [`serve_if_asked`] before anything else.
    #[must_use]
    pub fn this_program() -> Self {
        // Names the running program also after an update replaced or removed its file.
        #[cfg(target_os = "linux")]
        let program = PathBuf::from("/proc/self/exe");
        #[cfg(not(target_os = "linux"))]
        let program = std::env::current_exe().unwrap_or_else(|e| {
            log::error!("STEP files can't be read, this program doesn't know where it lies: {e}");
            PathBuf::new()
        });
        Self::new(program, vec![ARGUMENT.into()])
    }

    /// Gives a read up that got no percent further for `patience`, in place of a time that grows
    /// with the file.
    #[must_use]
    pub const fn with_patience(mut self, patience: Duration) -> Self {
        self.patience = Some(patience);
        self
    }

    /// Has this one read every STEP file of the process from now on, unless another was set before.
    pub fn install(self) {
        if READER.set(self).is_ok() {
            let _ = AWAY.set(|file, as_kernel, watch| {
                let reader = READER.get().ok_or(ImportError::NoReader)?;
                reader.read(file, as_kernel, watch)
            });
        }
    }

    /// What `file` holds, as the bytes [`answer`] makes of it in the child.
    ///
    /// # Errors
    /// Returns why no step can import the file, or any error once `watch` stopped the read.
    pub fn read(
        &self,
        file: &[u8],
        as_kernel: bool,
        watch: &ReadWatch,
    ) -> Result<Vec<u8>, ImportError> {
        let turn = Turn::wait(watch).ok_or(ImportError::Unreadable)?;
        let mut child = self.start().map_err(|e| {
            log::error!("starting the reader of STEP files failed: {e}");
            ImportError::NoReader
        })?;
        let pipes = child.0.stdin.take().zip(child.0.stdout.take());
        let (mut stdin, stdout) = pipes.ok_or(ImportError::NoReader)?;
        // Many times what a slow computer needs. A damaged file can keep the kernel busy for good.
        let patience = self
            .patience
            .unwrap_or_else(|| Duration::from_secs(30 + (file.len() as u64 >> 19)));
        let (tell, told) = mpsc::channel();
        let read = std::thread::scope(|scope| {
            scope.spawn(move || {
                // A child that is gone already answers nothing below.
                let _ = ask(&mut stdin, file, as_kernel);
                let mut answers = BufReader::new(stdout);
                while let Ok(part) = Part::next(&mut answers) {
                    if tell.send(part).is_err() {
                        break;
                    }
                }
                // The child ends once this closes.
                drop(stdin);
            });
            let (mut started, mut still) = (false, Duration::ZERO);
            let read = loop {
                if watch.stopped() {
                    break Err(ImportError::Unreadable);
                }
                match told.recv_timeout(TICK) {
                    Ok(Part::Ready) => started = true,
                    Ok(Part::Percent(percent)) => {
                        watch.reach(percent);
                        still = Duration::ZERO;
                    }
                    Ok(Part::Read(read)) => break read,
                    // Counted here, as a clock may go on while the computer sleeps.
                    Err(RecvTimeoutError::Timeout) if still < patience => still += TICK,
                    Err(RecvTimeoutError::Timeout) => {
                        log::error!("reading a STEP file stood still for {patience:?}");
                        break Err(ImportError::TooSlow);
                    }
                    Err(RecvTimeoutError::Disconnected) => {
                        log::error!("the reader of a STEP file ended: {:?}", child.0.wait());
                        break Err(if started {
                            ImportError::Damaged
                        } else {
                            ImportError::NoReader
                        });
                    }
                }
            };
            drop(child);
            read
        });
        drop(turn);
        read
    }

    fn start(&self) -> io::Result<Running> {
        let mut command = Command::new(&self.program);
        command.args(&self.args).env_clear();
        for name in VARIABLES {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        }
        // On macOS a child started at the same time could get the pipes of this one, which would
        // then never close.
        let _alone = READS.lock().unwrap_or_else(PoisonError::into_inner);
        command.spawn().map(Running)
    }
}

/// A child, ended once this is dropped.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// How many reads run.
static READS: Mutex<usize> = Mutex::new(0);
static ENDED: Condvar = Condvar::new();

/// One of the [`AT_ONCE`] reads.
struct Turn;

impl Turn {
    /// `None` once `watch` stopped the read.
    fn wait(watch: &ReadWatch) -> Option<Self> {
        let mut reads = READS.lock().unwrap_or_else(PoisonError::into_inner);
        while *reads >= AT_ONCE {
            if watch.stopped() {
                return None;
            }
            let waited = ENDED.wait_timeout(reads, TICK);
            reads = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        *reads += 1;
        drop(reads);
        Some(Self)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *READS.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        ENDED.notify_one();
    }
}

/// A part of what the child answers.
enum Part {
    /// It runs and will read the file.
    Ready,
    Percent(u8),
    Read(Result<Vec<u8>, ImportError>),
}

impl Part {
    /// The next one, past all the kernel printed.
    fn next(from: &mut impl Read) -> io::Result<Self> {
        let mut byte = [0];
        let mut matched = 0;
        while matched < MARK.len() {
            from.read_exact(&mut byte)?;
            matched = if byte[0] == MARK[matched] {
                matched + 1
            } else {
                usize::from(byte[0] == MARK[0])
            };
        }
        from.read_exact(&mut byte)?;
        let bytes = sized(from)?;
        let unknown = || io::Error::from(io::ErrorKind::InvalidData);
        match (byte[0], bytes.as_slice()) {
            (READY, _) => Ok(Self::Ready),
            (PERCENT, [percent]) => Ok(Self::Percent(*percent)),
            (TREE, _) => Ok(Self::Read(Ok(bytes))),
            (ERROR, error) => Ok(Self::Read(Err(serde_json::from_slice(error)?))),
            _ => Err(unknown()),
        }
    }
}

/// Writes how many `bytes` there are, then them.
fn write_sized(to: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    to.write_all(&(bytes.len() as u64).to_le_bytes())?;
    to.write_all(bytes)?;
    to.flush()
}

/// The bytes [`write_sized`] wrote.
fn sized(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0; 8];
    from.read_exact(&mut length)?;
    let length = u64::from_le_bytes(length);
    let mut bytes = Vec::new();
    if from.take(length).read_to_end(&mut bytes)? as u64 == length {
        Ok(bytes)
    } else {
        Err(io::ErrorKind::UnexpectedEof.into())
    }
}

fn ask(to: &mut impl Write, file: &[u8], as_kernel: bool) -> io::Result<()> {
    to.write_all(&[u8::from(as_kernel)])?;
    write_sized(to, file)
}

/// In the child, writes a part of the answer. The app is gone when that fails.
fn tell(kind: u8, bytes: &[u8]) {
    let mut to = io::stdout().lock();
    let told = to
        .write_all(&MARK)
        .and_then(|()| to.write_all(&[kind]))
        .and_then(|()| write_sized(&mut to, bytes));
    if told.is_err() {
        confine::end();
    }
}

/// Reads the one file an app hands over and ends, when this program was started for that.
pub fn serve_if_asked() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == ARGUMENT)
    {
        serve();
    }
}

/// Reads the one file the app that started this process hands over, answers it and ends.
pub fn serve() -> ! {
    /// Ends the process with the thread that reads, also when that panics.
    struct Last;
    impl Drop for Last {
        fn drop(&mut self) {
            confine::end();
        }
    }

    confine::end_quietly();
    let (hand, handed) = mpsc::channel::<(bool, Vec<u8>)>();
    // Before the limits below, which allow no new threads.
    let thread = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            let _last = Last;
            let Ok((as_kernel, file)) = handed.recv() else {
                return;
            };
            let watch = ReadWatch::reporting(|percent| tell(PERCENT, &[percent]));
            match answer(&file, as_kernel, &watch) {
                Ok(tree) => tell(TREE, &tree),
                Err(error) => {
                    tell(ERROR, &serde_json::to_vec(&error).unwrap_or_default());
                }
            }
        });
    if thread.is_ok() {
        confine();
        tell(READY, &[]);
        let mut from = io::stdin().lock();
        let mut as_kernel = [0];
        let file = from
            .read_exact(&mut as_kernel)
            .and_then(|()| sized(&mut from));
        if let Ok(file) = file {
            let _ = hand.send((as_kernel != [0], file));
            // The app holds the pipe open while it waits, so this returns once the app is gone.
            let _ = from.read(&mut [0]);
        }
    }
    confine::end()
}
