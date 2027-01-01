//! Which reads run at once, so that together they fit the memory of the computer.

use super::TICK;
use occara::step::ReadWatch;
use project::AttachmentId;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

/// Reads at once at most, however small.
const AT_ONCE: usize = 4;
/// What a child takes for each byte of its file, 8 on Linux and 11 on macOS for one of 99 MB. One
/// that places mirrored parts very often takes far more, which only its first read tells.
const TIMES_THE_FILE: u64 = 12;
/// What a child takes for the smallest file.
const AT_LEAST: u64 = 64 << 20;
/// Reads that run together get this part of the memory. The rest is for the app, which holds the
/// files and what was read from them, and for other programs.
const PART: u64 = 4;
/// The memory of a computer that doesn't say.
const USUAL: u64 = 8 << 30;

struct Line {
    /// The reads that wait, in the order they came, so that small ones never keep a large one out.
    waiting: VecDeque<u64>,
    next: u64,
    running: usize,
    /// What the running ones need.
    taken: u64,
}

static LINE: Mutex<Line> = Mutex::new(Line {
    waiting: VecDeque::new(),
    next: 0,
    running: 0,
    taken: 0,
});
static MOVED: Condvar = Condvar::new();

/// The memory the last read of each file took.
static TOOK: Mutex<BTreeMap<AttachmentId, u64>> = Mutex::new(BTreeMap::new());

fn took() -> MutexGuard<'static, BTreeMap<AttachmentId, u64>> {
    TOOK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lets a read run until it drops. Whoever has one waits for no other read, so all come to an end.
pub struct Turn {
    file: AttachmentId,
    needs: u64,
}

impl Turn {
    /// Waits until `file` can be read beside what runs, in `memory` bytes. One that needs more than
    /// its part runs alone. `None` once `watch` stopped the read.
    pub fn wait(file: &[u8], memory: u64, watch: &ReadWatch) -> Option<Self> {
        let guess = AT_LEAST.saturating_add((file.len() as u64).saturating_mul(TIMES_THE_FILE));
        let file = AttachmentId::of(file);
        let needs = took().get(&file).copied().unwrap_or(guess);
        let mut line = LINE.lock().unwrap_or_else(PoisonError::into_inner);
        let ticket = line.next;
        line.next += 1;
        line.waiting.push_back(ticket);
        while !watch.stopped() {
            let fits = line.running < AT_ONCE && line.taken.saturating_add(needs) <= memory / PART;
            if line.waiting.front() == Some(&ticket) && (line.running == 0 || fits) {
                line.waiting.pop_front();
                line.running += 1;
                line.taken = line.taken.saturating_add(needs);
                drop(line);
                MOVED.notify_all();
                return Some(Self { file, needs });
            }
            let waited = MOVED.wait_timeout(line, TICK);
            line = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        line.waiting.retain(|waiting| *waiting != ticket);
        drop(line);
        MOVED.notify_all();
        None
    }

    /// Notes for the next read of the file that this one took `memory` bytes, `whole` unless it was
    /// ended before it was done.
    pub fn took(&self, memory: u64, whole: bool) {
        let needs = if whole {
            memory
        } else {
            memory.max(self.needs)
        };
        took().insert(self.file, needs);
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut line = LINE.lock().unwrap_or_else(PoisonError::into_inner);
        line.running -= 1;
        line.taken = line.taken.saturating_sub(self.needs);
        drop(line);
        MOVED.notify_all();
    }
}

/// The bytes of memory this process may use.
pub fn memory() -> u64 {
    static MEMORY: OnceLock<u64> = OnceLock::new();
    *MEMORY.get_or_init(|| {
        let installed = installed().unwrap_or(USUAL);
        allowed().map_or(installed, |allowed| allowed.min(installed))
    })
}

#[cfg(unix)]
fn installed() -> Option<u64> {
    // SAFETY: it only asks the system.
    let ask = |name| u64::try_from(unsafe { libc::sysconf(name) }).ok();
    ask(libc::_SC_PHYS_PAGES)?.checked_mul(ask(libc::_SC_PAGESIZE)?)
}

#[cfg(windows)]
fn installed() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: the call fills the struct, whose length it is told.
    unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = u32::try_from(size_of::<MEMORYSTATUSEX>()).ok()?;
        (GlobalMemoryStatusEx(&raw mut status) != 0).then_some(status.ullTotalPhys)
    }
}

/// The least that the groups of processes this one is in allow, as for a service or a container.
#[cfg(target_os = "linux")]
fn allowed() -> Option<u64> {
    let groups = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let own = groups.lines().find_map(|line| line.strip_prefix("0::/"))?;
    std::path::Path::new("/sys/fs/cgroup")
        .join(own)
        .ancestors()
        .take_while(|group| group.starts_with("/sys/fs/cgroup"))
        .filter_map(|group| std::fs::read_to_string(group.join("memory.max")).ok())
        .filter_map(|limit| limit.trim().parse().ok())
        .min()
}

#[cfg(not(target_os = "linux"))]
const fn allowed() -> Option<u64> {
    None
}
