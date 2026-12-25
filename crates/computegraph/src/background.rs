//! Node outputs computed away from the thread computing the graph, while the node's last output stands in.

use crate::{NodeError, NodeOutput};
use std::any::Any;
use std::fmt;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, PoisonError};

/// Runs work away from the thread computing the graph.
///
/// The host wakes itself once each piece of work returns, so its next
/// compute takes the result.
pub trait Spawn: Send + Sync + fmt::Debug {
    fn spawn(&self, work: Box<dyn FnOnce() + Send>);
}

/// What a node returns to compute its output with `work` through the
/// [`Spawn`] of its [`crate::ComputationContext`].
///
/// Its port has the type `T`. While `work` runs, dependents read the node's
/// last output, or the stand-in it names with [`Background::or`] before it
/// has one. With neither, no cache or no spawner, `work` runs right where the
/// graph computes. The requested output of a compute keeps no last output, so
/// a node computed as one always runs `work` there.
///
/// Work that can fail returns a [`Result`], see "Nodes that can fail" of [`crate::node`]. A
/// node whose last work failed keeps failing while newer work runs.
///
/// ```
/// use computegraph::{node, Background, ComputeGraph};
///
/// #[derive(Debug, Clone, PartialEq)]
/// struct Square;
///
/// #[node(Square)]
/// fn run(&self, value: &u64) -> Background<u64> {
///     let value = *value;
///     Background::new(move || value * value)
/// }
/// ```
pub struct Background<T> {
    work: Box<dyn FnOnce() -> T + Send>,
    stand_in: Option<T>,
}

impl<T: Send + 'static> Background<T> {
    #[must_use]
    pub fn new(work: impl FnOnce() -> T + Send + 'static) -> Self {
        Self {
            work: Box::new(work),
            stand_in: None,
        }
    }

    /// Outputs `value` while the node has no last output, instead of waiting for the work.
    #[must_use]
    pub fn or(mut self, value: T) -> Self {
        self.stand_in = Some(value);
        self
    }

    #[doc(hidden)]
    pub fn into_output(self, wrap: fn(T) -> JobResult) -> JobResult {
        let Self { work, stand_in } = self;
        let stand_in = stand_in.map(wrap).transpose()?.map(Box::new);
        Ok(NodeOutput::Background(
            Job(Mutex::new(Box::new(move || wrap(work())))),
            stand_in,
        ))
    }
}

impl<T> fmt::Debug for Background<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Background").finish_non_exhaustive()
    }
}

type JobResult = Result<NodeOutput, NodeError>;

/// The work of a [`Background`] output, giving the node's output.
pub struct Job(Mutex<Box<dyn FnOnce() -> JobResult + Send>>);

impl Job {
    pub(crate) fn run(self) -> JobResult {
        (self.0.into_inner().unwrap_or_else(PoisonError::into_inner))()
    }
}

impl fmt::Debug for Job {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Job").finish_non_exhaustive()
    }
}

type Landed = Arc<Mutex<Option<Result<JobResult, Box<dyn Any + Send>>>>>;

/// The background work of one node: the job under way and the newest one waiting for it.
#[derive(Debug, Default)]
pub struct Runs {
    /// The job under way and when it started.
    running: Option<(Landed, web_time::Instant)>,
    next: Option<Job>,
}

impl Runs {
    /// Starts `job`, or lets it wait for the job under way in place of any older one waiting.
    pub fn request(&mut self, job: Job, spawner: &dyn Spawn) {
        if self.running.is_some() {
            self.next = Some(job);
        } else {
            self.start(job, spawner);
        }
    }

    /// The result of the job that landed, starting the waiting job.
    ///
    /// # Panics
    /// Resumes the panic of a job that panicked, on the thread computing the graph.
    pub fn take_landed(&mut self, spawner: &dyn Spawn) -> Option<JobResult> {
        let landed = self
            .running
            .as_ref()?
            .0
            .lock()
            .expect("no job panics while holding its slot")
            .take()?;
        self.running = None;
        if let Some(job) = self.next.take() {
            self.start(job, spawner);
        }
        Some(landed.unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
    }

    /// When the job under way started, `None` while none is.
    pub fn since(&self) -> Option<web_time::Instant> {
        self.running.as_ref().map(|(_, since)| *since)
    }

    fn start(&mut self, job: Job, spawner: &dyn Spawn) {
        let landed = Landed::default();
        let slot = Arc::clone(&landed);
        spawner.spawn(Box::new(move || {
            let output = std::panic::catch_unwind(AssertUnwindSafe(|| job.run()));
            *slot.lock().expect("no job panics while holding its slot") = Some(output);
        }));
        self.running = Some((landed, web_time::Instant::now()));
    }
}
