//! Reading STEP files in a child process.
//!
//! A damaged file can make the kernel reach for memory that isn't there, which ends the process it
//! runs in. So the app starts itself once more for each file, hands it the bytes, and takes over what it read ([`modeling_module::operation::import`]).
//!
//! The child gets the file through its standard input and answers through its standard output. The
//! kernel prints there too, so each part of an answer starts with a mark.

mod confine;
mod peak;
mod turns;

use modeling_module::operation::import::{answer, AWAY};
use modeling_module::step_error::ImportError;
use occara::step::ReadWatch;
use std::ffi::OsString;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use turns::Turn;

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
/// How long a child whose answers ended gets to end too, which tells why.
const ENDING: Duration = Duration::from_secs(1);
/// The largest error a child may answer.
const ERROR_LIMIT: u64 = 64 << 10;
/// What a child read may take this much, or a quarter of the memory where that is more. It only
/// ends one that went wrong. A small file gives as much as it likes, since each mirrored or scaled
/// placement in it is a copy of the part.
const TREE_LIMIT: u64 = 1 << 30;
/// Enough for the deep recursions of the kernel, like the main thread has on most systems.
const STACK: usize = 8 << 20;

/// Of the variables of the app the child needs only those that say where libraries lie.
const VARIABLES: [&str; 4] = [
    "LD_LIBRARY_PATH",
    "DYLD_LIBRARY_PATH",
    "DYLD_FALLBACK_LIBRARY_PATH",
    "SYSTEMROOT",
];

/// Held while a child starts. On macOS one started at the same time could get the pipes of the
/// other, which would then never close.
static STARTS: Mutex<()> = Mutex::new(());

/// The program that reads STEP files, which calls [`serve`].
#[derive(Debug, Clone)]
pub struct Reader {
    program: PathBuf,
    args: Vec<OsString>,
    /// Whether `program` is the one that runs, which may move meanwhile.
    own: bool,
    patience: Option<Duration>,
    memory: Option<u64>,
}

/// The one [`Reader::install`] set.
static READER: OnceLock<Reader> = OnceLock::new();

impl Reader {
    #[must_use]
    pub const fn new(program: PathBuf, args: Vec<OsString>) -> Self {
        Self {
            program,
            args,
            own: false,
            patience: None,
            memory: None,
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
        Self {
            own: true,
            ..Self::new(program, vec![ARGUMENT.into()])
        }
    }

    /// Gives a read up that got no percent further for `patience`, in place of a time that grows
    /// with the file.
    #[must_use]
    pub const fn with_patience(mut self, patience: Duration) -> Self {
        self.patience = Some(patience);
        self
    }

    /// Lets as many reads run at once as fit a computer with `memory` bytes, in place of this one.
    #[must_use]
    pub const fn with_memory(mut self, memory: u64) -> Self {
        self.memory = Some(memory);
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
        let memory = self.memory.unwrap_or_else(turns::memory);
        let turn = Turn::wait(file, memory, watch).ok_or(ImportError::Unreadable)?;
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
        let tree_limit = TREE_LIMIT.max(memory / 4);
        let (tell, told) = mpsc::channel();
        let read = std::thread::scope(|scope| {
            let talk = std::thread::Builder::new().spawn_scoped(scope, move || {
                // A child that is gone already answers nothing below.
                let _ = ask(&mut stdin, file, as_kernel);
                let mut answers = BufReader::new(stdout);
                while let Ok(part) = Part::next(&mut answers, tree_limit) {
                    if tell.send(part).is_err() {
                        break;
                    }
                }
                // The child ends once this closes.
                drop(stdin);
            });
            if let Err(e) = talk {
                log::error!("starting a thread for the reader of STEP files failed: {e}");
                return Err(ImportError::NoReader);
            }
            let (mut started, mut furthest) = (false, None);
            let mut still = Duration::ZERO;
            let mut took = 0;
            let read = loop {
                if watch.stopped() {
                    break Err(ImportError::Unreadable);
                }
                // One that is gone doesn't tell any more.
                took = peak::of(&child.0).unwrap_or(0).max(took);
                let since = Instant::now();
                let answer = told.recv_timeout(TICK);
                // No more than a tick each time, as the clock may go on while the computer sleeps.
                still += since.elapsed().min(TICK);
                match answer {
                    Ok(Part::Ready) => started = true,
                    Ok(Part::Read(read)) => break read,
                    // Only a new one counts, so that a child can't answer for good.
                    Ok(Part::Percent(percent)) if Some(percent) > furthest => {
                        watch.reach(percent);
                        furthest = Some(percent);
                        still = Duration::ZERO;
                    }
                    Ok(Part::Percent(_)) | Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        let status = child.ended_within(ENDING);
                        log::error!("the reader of a STEP file ended: {status:?}");
                        break Err(if status.is_some_and(is_cut_off) {
                            ImportError::NoMemory
                        } else if started {
                            ImportError::Damaged
                        } else {
                            ImportError::NoReader
                        });
                    }
                }
                if still >= patience {
                    log::error!("reading a STEP file stood still for {patience:?}");
                    break Err(ImportError::TooSlow);
                }
            };
            took = peak::of(&child.0).unwrap_or(0).max(took);
            if took > 0 {
                turn.took(took, read.is_ok());
            }
            drop(child);
            read
        });
        drop(turn);
        read
    }

    fn start(&self) -> io::Result<Running> {
        let mut command = Command::new(if self.own {
            now_at(&self.program)
        } else {
            self.program.clone()
        });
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
        let _alone = STARTS.lock().unwrap_or_else(PoisonError::into_inner);
        command.spawn().map(Running)
    }
}

/// Where the running program lies that was started from `program`. Somebody may have moved it, as
/// from Downloads to Applications.
#[cfg(target_os = "macos")]
fn now_at(program: &Path) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    let mut path = vec![0_u8; 4096];
    // SAFETY: the system writes no more than the length it is told.
    let length = unsafe {
        let length = u32::try_from(path.len()).unwrap_or(0);
        libc::proc_pidpath(libc::getpid(), path.as_mut_ptr().cast(), length)
    };
    path.truncate(usize::try_from(length).unwrap_or(0));
    let now = PathBuf::from(std::ffi::OsStr::from_bytes(&path));
    if now.is_file() {
        now
    } else {
        program.to_owned()
    }
}

/// Where the running program lies that was started from `program`, which on Linux names it wherever
/// it lies. Windows doesn't say where it was moved.
#[cfg(not(target_os = "macos"))]
fn now_at(program: &Path) -> PathBuf {
    program.to_owned()
}

/// Whether somebody else ended the process, as the system does when memory runs out, and no crash.
#[cfg(unix)]
fn is_cut_off(status: ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    status.signal() == Some(libc::SIGKILL)
}

/// Whether the process found no memory or somebody else ended it, and no other crash.
#[cfg(windows)]
fn is_cut_off(status: ExitStatus) -> bool {
    use windows_sys::Win32::Foundation::{STATUS_COMMITMENT_LIMIT, STATUS_NO_MEMORY};
    // The Task Manager ends a process with 1.
    [STATUS_NO_MEMORY, STATUS_COMMITMENT_LIMIT, 1].contains(&status.code().unwrap_or(0))
}

/// A child, ended once this is dropped.
struct Running(Child);

impl Running {
    /// How the child ended by itself, `None` when it still runs after `patience`.
    fn ended_within(&mut self, patience: Duration) -> Option<ExitStatus> {
        const LOOK: Duration = Duration::from_millis(5);
        let mut waited = Duration::ZERO;
        loop {
            let status = self.0.try_wait().ok().flatten();
            if status.is_some() || waited >= patience {
                return status;
            }
            std::thread::sleep(LOOK);
            waited += LOOK;
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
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
    /// The next one, past all the kernel printed. A child that went wrong may answer anything, so
    /// what it read takes `tree_limit` bytes at most.
    fn next(from: &mut impl Read, tree_limit: u64) -> io::Result<Self> {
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
        let unknown = || io::Error::from(io::ErrorKind::InvalidData);
        let limit = match byte[0] {
            READY => 0,
            PERCENT => 1,
            TREE => tree_limit,
            ERROR => ERROR_LIMIT,
            _ => return Err(unknown()),
        };
        let bytes = sized(from, limit)?;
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

/// The bytes [`write_sized`] wrote, an error for more than `limit`.
fn sized(from: &mut impl Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut length = [0; 8];
    from.read_exact(&mut length)?;
    let length = u64::from_le_bytes(length);
    if length > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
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

    confine::close_inherited();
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
            .and_then(|()| sized(&mut from, u64::MAX));
        if let Ok(file) = file {
            let _ = hand.send((as_kernel != [0], file));
            // The app holds the pipe open while it waits, so this returns once the app is gone.
            let _ = from.read(&mut [0]);
        }
    }
    confine::end()
}
