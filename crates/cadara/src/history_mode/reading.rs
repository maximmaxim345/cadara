//! Reads what the timeline shows of the project's log without holding up the window: on a thread,
//! or in the browser, which has none, on the page a slice per frame.

use iced::time::{Duration, Instant};
use project::{Branch, BranchId, DataId, EntryKind, History, LinePoint, Mark, ModuleRegistry};
use project::{PointKind, Project};
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

/// How long a frame reads on the page.
const SLICE: Duration = Duration::from_millis(12);
/// The page starts no slice sooner after the last one. Each message comes by here, and many can come
/// before a frame.
const FRAME: Duration = Duration::from_millis(15);
/// How long a list already on screen is read again before the timeline says so.
pub const QUIET: Duration = Duration::from_millis(100);

/// How the history is read, which tests and the debug driver change.
#[derive(Debug, Clone, Copy)]
pub struct Manner {
    /// How long opening History waits for the list, so one read soon shows at once.
    pub open: Duration,
    /// How long a frame waits for the list after a change to the log.
    pub changed: Duration,
    /// Reads on the page also where there are threads.
    pub on_page: bool,
    /// How long a frame reads on the page.
    pub slice: Duration,
    /// What was read never lands, so what shows meanwhile stays.
    #[cfg(debug_driver)]
    pub held: bool,
    /// What goes wrong with every reading.
    #[cfg(debug_driver)]
    pub broken: Option<Broken>,
}

/// Where a reading fails.
#[cfg(debug_driver)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    Start,
    End,
}

impl Default for Manner {
    fn default() -> Self {
        Self {
            open: Duration::from_millis(100),
            changed: Duration::from_millis(16),
            on_page: cfg!(target_arch = "wasm32"),
            slice: SLICE,
            #[cfg(debug_driver)]
            held: false,
            #[cfg(debug_driver)]
            broken: None,
        }
    }
}

impl Manner {
    /// How long a frame waits for a list it starts to read. The page never reads longer than a
    /// slice there.
    pub const fn at_change(&self) -> Duration {
        if self.on_page {
            Duration::ZERO
        } else {
            self.changed
        }
    }
}

/// What the timeline of a document shows of the log.
#[derive(Debug)]
pub struct Read {
    pub entries: History,
    /// The points of the document on each branch.
    pub lines: HashMap<BranchId, Vec<LinePoint>>,
    /// What each of those branches shows of the document, brought by merges too.
    marks: HashMap<BranchId, Vec<Mark>>,
    /// For the merges on the lines, by position, the newest change shown of its source branch it
    /// took.
    pub joins: HashMap<usize, usize>,
    /// How many items the open branch has left to review.
    pub left: usize,
}

impl Read {
    /// What `branch` shows of `data`, the document this was read for.
    pub fn marks_on(&self, data: DataId, branch: BranchId) -> Cow<'_, [Mark]> {
        self.marks.get(&branch).map_or_else(
            || Cow::Owned(self.entries.marks_on(data, branch)),
            |marks| Cow::Borrowed(&marks[..]),
        )
    }
}

/// The log could not be read.
#[derive(Debug)]
pub struct Unreadable;

type Outcome = Result<Read, Unreadable>;

/// The state of the project a list is of: the mark of its log and the open branch.
pub type Of = ((u64, usize), BranchId);

enum Work {
    Away {
        landing: Receiver<Outcome>,
        stopped: Arc<AtomicBool>,
    },
    Here {
        work: Pin<Box<dyn Future<Output = Outcome>>>,
        /// When the work pauses next.
        until: Rc<Cell<Instant>>,
        slice: Duration,
    },
}

/// A list being read. Dropping it stops.
pub struct Reading {
    pub of: Of,
    /// The branches of the project at that state.
    pub branches: Vec<Branch>,
    /// The list shows the present once it is there.
    pub at_present: bool,
    /// Since when the list on screen lacks changes.
    since: Instant,
    /// When the page started its last slice.
    sliced: Option<Instant>,
    work: Work,
}

impl Drop for Reading {
    fn drop(&mut self) {
        if let Work::Away { stopped, .. } = &self.work {
            stopped.store(true, Ordering::Relaxed);
        }
    }
}

impl Reading {
    /// Reads what the timeline of `data` shows of `project`, a copy as of `of`, on `branches`.
    pub fn start(
        project: Project,
        reg: &ModuleRegistry,
        of: Of,
        data: DataId,
        branches: Vec<Branch>,
        manner: Manner,
    ) -> Self {
        let reg = reg.clone();
        let ids: Vec<_> = branches.iter().map(|branch| branch.id).collect();
        let work = if manner.on_page {
            let until = Rc::new(Cell::new(Instant::now()));
            let pause = {
                let until = Rc::clone(&until);
                async move || {
                    if Instant::now() >= until.get() {
                        next_poll().await;
                    }
                }
            };
            let work = Box::pin(async move { read(&project, &reg, data, &ids, pause).await });
            let slice = manner.slice;
            Work::Here { work, until, slice }
        } else {
            let (land, landing) = channel();
            let stopped = Arc::new(AtomicBool::new(false));
            let stop = Arc::clone(&stopped);
            let work = move || {
                let pause = async || {
                    if stop.load(Ordering::Relaxed) {
                        next_poll().await;
                    }
                };
                // It pauses only once nobody waits for it any more.
                let read = std::pin::pin!(read(&project, &reg, data, &ids, pause));
                if let Poll::Ready(outcome) = poll(read) {
                    let _ = land.send(outcome);
                    workspace_kit::background::wake();
                }
            };
            #[cfg(not(target_arch = "wasm32"))]
            workspace_kit::background::spawn_kernel_work(work);
            #[cfg(target_arch = "wasm32")]
            work();
            Work::Away { landing, stopped }
        };
        Self {
            of,
            branches,
            at_present: false,
            since: Instant::now(),
            sliced: None,
            work,
        }
    }

    /// Whether the project still has all this reads when it is at `now`: its log only grew and the
    /// same branch is open.
    pub fn is_part_of(&self, now: Of) -> bool {
        let ((dropped, _), open) = now;
        self.of.0 .0 == dropped && self.of.1 == open
    }

    /// Reads on where `earlier` ended, whose list lacks changes from before this started.
    pub const fn go_on_from(&mut self, earlier: &Self) {
        self.since = earlier.since;
        self.sliced = earlier.sliced;
    }

    /// Whether it takes long enough for the timeline to say so.
    pub fn is_slow(&self) -> bool {
        self.since.elapsed() >= QUIET
    }

    /// What was read once it is there, for which this waits at most `time`. On the page it reads
    /// that long, and a slice per frame where that is no time.
    pub fn land(&mut self, time: Duration) -> Option<Outcome> {
        match &mut self.work {
            Work::Away { landing, .. } => match landing.recv_timeout(time) {
                Ok(outcome) => Some(outcome),
                Err(RecvTimeoutError::Timeout) => None,
                // The thread panicked.
                Err(RecvTimeoutError::Disconnected) => Some(Err(Unreadable)),
            },
            Work::Here { work, until, slice } => {
                let now = Instant::now();
                let sliced = self.sliced.is_some_and(|at| now.duration_since(at) < FRAME);
                if sliced && time.is_zero() {
                    return None;
                }
                self.sliced = Some(now);
                until.set(now + time.max(*slice));
                match poll(work.as_mut()) {
                    Poll::Ready(outcome) => Some(outcome),
                    Poll::Pending => None,
                }
            }
        }
    }
}

fn poll<T>(work: Pin<&mut (impl Future<Output = T> + ?Sized)>) -> Poll<T> {
    work.poll(&mut Context::from_waker(Waker::noop()))
}

/// Resolves when polled again.
async fn next_poll() {
    let mut polled = false;
    std::future::poll_fn(|_| {
        if std::mem::replace(&mut polled, true) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
}

// The thread that reads runs it to its end, and the page has only one.
#[allow(clippy::future_not_send)]
async fn read(
    project: &Project,
    reg: &ModuleRegistry,
    data: DataId,
    branches: &[BranchId],
    mut pause: impl AsyncFnMut(),
) -> Outcome {
    let entries = project.history_in_parts(reg, &mut pause).await;
    let entries = entries.map_err(|error| {
        log::error!("reading the history failed: {error}");
        Unreadable
    })?;
    let mut lines = HashMap::new();
    let mut marks = HashMap::new();
    for branch in branches {
        pause().await;
        lines.insert(*branch, entries.line(data, *branch));
        pause().await;
        marks.insert(*branch, entries.marks_on(data, *branch));
    }
    let mut joins = HashMap::new();
    for point in lines.values().flatten() {
        let merges = matches!(point.kind, PointKind::Merge(_));
        if merges && !joins.contains_key(&point.position) {
            pause().await;
            if let Some(source) = joined(&entries, &lines, point.position) {
                joins.insert(point.position, source);
            }
        }
    }
    let open = project.current_branch();
    let items = project.review_items_in_parts(reg, open, &mut pause).await;
    Ok(Read {
        entries,
        lines,
        marks,
        joins,
        left: items.map_or(0, |items| items.len()),
    })
}

/// The newest point shown of the source branch of the merge at `merge` that it took: a change on
/// its line or its present.
fn joined(
    entries: &History,
    lines: &HashMap<BranchId, Vec<LinePoint>>,
    merge: usize,
) -> Option<usize> {
    let EntryKind::Merge { from, .. } = entries.entry(merge)?.kind else {
        return None;
    };
    let taken = entries.merge_history(merge)?;
    let present = lines.get(&from).and_then(|_| entries.newest_on(from));
    lines
        .values()
        .flatten()
        .filter(|point| point.branch == from)
        .map(|point| point.position)
        .chain(present)
        .filter(|at| entries.entry(*at).is_some_and(|e| taken.contains(&e.key)))
        .max()
}
