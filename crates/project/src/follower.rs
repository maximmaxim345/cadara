//! Replaying the entries of other peers away from the project a user works in.
//!
//! An entry of another peer can sort below entries the project replayed already, and then the
//! replay goes over the whole log. A project that defers its arrivals
//! ([`Project::defer_arrivals`]) leaves them waiting aside, where they wait for their history
//! too, and a [`Follower`], a copy of the project another thread may hold, replays them there.
//! [`Project::take_caught_up`] then moves them into the log together with that replay.
//!
//! Until then an entry is in neither the log nor a view, so what the user writes meanwhile does
//! not claim to have seen it (`docs/specs/history-semantics.md` section 2).

use crate::receive::{content_hash, Received};
use crate::replay::{Replay, ViewParts};
use crate::snapshots::{Lines, Snapshots};
use crate::{
    BranchId, Delivery, LogEntry, LogKey, ModuleRegistry, Project, ProjectView, ProjectViewError,
    UserId,
};
use std::collections::{BTreeSet, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{MutexGuard, PoisonError};

/// A copy of a project that replays the entries waiting aside in it, on another thread.
///
/// Losing one loses nothing: what the project has not taken yet still waits aside there.
#[derive(Debug)]
pub struct Follower {
    project: Project,
    /// The entries at the start of the followed project's log this one holds.
    len: usize,
    /// The entries handed over that the followed project has not taken yet.
    given: HashSet<LogKey>,
    /// Those of `given` in the log of this copy, in the order they joined it.
    joined: Vec<LogKey>,
    /// Those of `given` refused here.
    refused: Vec<LogKey>,
    /// Those of `given` the replay panicked on.
    unreadable: Vec<LogKey>,
}

/// What a project holds that its [`Follower`] does not.
#[derive(Debug)]
pub struct News {
    branch: BranchId,
    own: Vec<LogEntry>,
    arrived: Vec<LogEntry>,
}

/// The replay a [`Follower`] made, for [`Project::take_caught_up`].
#[derive(Debug)]
pub struct CaughtUp {
    user: UserId,
    branch: BranchId,
    /// [`Project::times_dropped`] and the length of the followed project's log it holds for.
    times_dropped: u64,
    len: usize,
    joined: Vec<LogKey>,
    refused: Vec<LogKey>,
    unreadable: Vec<LogKey>,
    replay: Replay,
    snapshots: Lines,
    parts: ViewParts,
}

impl CaughtUp {
    /// Whether it brings the project nothing.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.joined.is_empty() && self.refused.is_empty() && self.unreadable.is_empty()
    }

    /// The entries that made the replay panic, which the project keeps aside.
    #[must_use]
    pub fn unreadable(&self) -> &[LogKey] {
        &self.unreadable
    }
}

/// Why [`Follower::catch_up`] replayed nothing.
#[derive(Debug, thiserror::Error)]
pub enum CatchUpError {
    #[error("The replay of the project crashed.")]
    Crashed,
    #[error(transparent)]
    View(#[from] ProjectViewError),
}

/// Why [`Project::take_caught_up`] took nothing.
#[derive(Debug, thiserror::Error)]
pub enum NotCaughtUp {
    /// Its follower catches up with that first.
    #[error("The project changed since.")]
    Changed,
    #[error(transparent)]
    View(#[from] ProjectViewError),
}

/// The snapshots of `project`, for a moment.
fn snapshots(project: &Project) -> MutexGuard<'_, Snapshots> {
    let snapshots = project.snapshots.lock();
    snapshots.unwrap_or_else(PoisonError::into_inner)
}

impl Follower {
    /// Follows `project` from now on. This copies its log.
    #[must_use]
    pub fn new(project: &Project) -> Self {
        let mut copy = project.fork_replica(project.user);
        copy.received.aside.clear();
        // What it gets comes from the project, which decided what it takes back.
        copy.received.let_go.clear();
        Self {
            project: copy,
            len: project.log.len(),
            // A copy made after a crash does not crash on the same entry again.
            given: project.received.unreadable.iter().copied().collect(),
            joined: Vec::new(),
            refused: Vec::new(),
            unreadable: Vec::new(),
        }
    }

    /// Whether this can go on following `project`, else a new one has to.
    #[must_use]
    pub fn follows(&self, project: &Project) -> bool {
        self.project.uuid == project.uuid
            && self.project.user == project.user
            && self.project.times_dropped == project.times_dropped
            && self.len <= project.log.len()
            // Entries the project let go to stay within its bounds.
            && self.joined.iter().chain(&self.refused).all(|key| {
                project.received.aside.contains_key(key)
                    || project.positions.contains_key(key)
                    || project.received.refused.contains_key(key)
            })
    }

    /// Takes over what `project`, which this one follows, holds and this one does not.
    pub fn news(&mut self, project: &Project) -> News {
        let since = &project.log[self.len..];
        self.len = project.log.len();
        let joined: HashSet<LogKey> = self.joined.iter().copied().collect();
        let mut own = since.to_vec();
        own.retain(|entry| !joined.contains(&entry.key()));
        // The project took those itself, or together with the last replay.
        let taken: HashSet<LogKey> = since.iter().map(LogEntry::key).collect();
        self.given.retain(|key| !taken.contains(key));
        self.joined.retain(|key| !taken.contains(key));
        self.refused
            .retain(|key| !project.received.refused.contains_key(key));
        self.unreadable
            .retain(|key| !project.received.unreadable.contains(key));
        let aside = project.received.aside.iter();
        let arrived = aside
            .filter(|(key, _)| self.given.insert(**key))
            .map(|(_, aside)| aside.entry.clone())
            .collect();
        News {
            branch: project.branch,
            own,
            arrived,
        }
    }

    /// Replays `news`, the slow part. An entry that makes the replay panic is left out and named
    /// in [`CaughtUp::unreadable`], and what builds on it goes on waiting.
    ///
    /// # Errors
    /// Returns an error if a required module is not found in the registry, or when the replay
    /// panics without the new entries too. This follower is of no use after either.
    pub fn catch_up(
        &mut self,
        news: &News,
        reg: &ModuleRegistry,
    ) -> Result<CaughtUp, CatchUpError> {
        let project = &mut self.project;
        project.branch = news.branch;
        project.receive_again(&news.own, reg);
        let waiting = std::mem::take(&mut project.received.aside);
        let mut arrived: Vec<LogEntry> = waiting.into_values().map(|aside| aside.entry).collect();
        arrived.extend(news.arrived.iter().cloned());
        arrived.sort_by_key(LogEntry::key);
        let before = Checkpoint::of(project);
        let mut readable = 0;
        let (replay, parts) = loop {
            if let Some(replayed) = attempt(project, &arrived, reg) {
                break replayed?;
            }
            before.roll_back(project);
            let at = crashes_at(project, &before, &arrived, readable, reg)
                .ok_or(CatchUpError::Crashed)?;
            self.unreadable.push(arrived.remove(at).key());
            readable = at;
        };
        self.joined
            .extend(project.log[before.len..].iter().map(LogEntry::key));
        let refused = project.received.refused.keys();
        self.refused
            .extend(refused.filter(|key| !before.received.refused.contains_key(key)));
        let caught_up = CaughtUp {
            user: project.user,
            branch: news.branch,
            times_dropped: project.times_dropped,
            len: self.len,
            joined: self.joined.clone(),
            refused: self.refused.clone(),
            unreadable: self.unreadable.clone(),
            parts,
            snapshots: snapshots(project).lines(),
            replay: replay.clone(),
        };
        project.keep_replay(replay);
        Ok(caught_up)
    }
}

/// What receiving entries changes in a project, to take it back.
struct Checkpoint {
    len: usize,
    heads: BTreeSet<LogKey>,
    clock: u64,
    received: Received,
}

impl Checkpoint {
    fn of(project: &Project) -> Self {
        Self {
            len: project.log.len(),
            heads: project.heads.clone(),
            clock: project.lamport_clock,
            received: project.received.clone(),
        }
    }

    fn roll_back(&self, project: &mut Project) {
        project.log.truncate(self.len);
        project.positions.retain(|_, at| *at < self.len);
        project.forget_lookup();
        project.heads.clone_from(&self.heads);
        project.lamport_clock = self.clock;
        project.received = self.received.clone();
    }
}

/// Receives `arrived` and replays, `None` when that panics.
fn attempt(
    project: &mut Project,
    arrived: &[LogEntry],
    reg: &ModuleRegistry,
) -> Option<Result<(Replay, ViewParts), ProjectViewError>> {
    // A panic leaves nothing behind that `Checkpoint::roll_back` does not take back: the kept
    // replay is gone by then, and snapshots are checked before a replay starts from one.
    catch_unwind(AssertUnwindSafe(|| {
        project.receive_again(arrived, reg);
        let replay = project.replayed(reg, project.branch, u64::MAX)?;
        let parts = replay.state.clone().into_view(reg);
        Ok((replay, parts))
    }))
    .ok()
}

/// Which of `arrived`, sorted by key, makes the replay panic together with those before it, where
/// the first `readable` do not and all do. `None` when it panics without any of them.
fn crashes_at(
    project: &mut Project,
    before: &Checkpoint,
    arrived: &[LogEntry],
    readable: usize,
    reg: &ModuleRegistry,
) -> Option<usize> {
    let mut crashes = |first: usize| {
        let crashed = attempt(project, &arrived[..first], reg).is_none();
        before.roll_back(project);
        crashed
    };
    if readable == 0 && crashes(0) {
        return None;
    }
    let (mut fine, mut bad) = (readable, arrived.len());
    while bad - fine > 1 {
        let middle = usize::midpoint(fine, bad);
        if crashes(middle) {
            bad = middle;
        } else {
            fine = middle;
        }
    }
    bad.checked_sub(1)
}

impl Project {
    /// Whether received entries wait aside for a [`Follower`], off by default. Only
    /// [`Project::receive`] waits: joining a log ([`Project::merge_remote`]) does not.
    pub const fn defer_arrivals(&mut self, on: bool) {
        self.received.deferred = on;
    }

    /// Whether [`Project::defer_arrivals`] is on.
    #[must_use]
    pub const fn defers_arrivals(&self) -> bool {
        self.received.deferred
    }

    /// Moves the entries `caught_up` replayed from aside into the log and returns the view with
    /// them, without a replay here.
    ///
    /// # Errors
    /// Returns [`NotCaughtUp::Changed`] and takes nothing when the project changed since its
    /// [`Follower`] took over the news, whose next replay then holds both.
    pub fn take_caught_up(
        &mut self,
        caught_up: CaughtUp,
        reg: &ModuleRegistry,
    ) -> Result<(ProjectView, Delivery), NotCaughtUp> {
        let mut aside = caught_up.joined.iter().chain(&caught_up.refused);
        if caught_up.len != self.log.len()
            || caught_up.times_dropped != self.times_dropped
            || caught_up.branch != self.branch
            || caught_up.user != self.user
            || !aside.all(|key| self.received.aside.contains_key(key))
        {
            return Err(NotCaughtUp::Changed);
        }
        let delivery = Delivery {
            exposed: caught_up.joined.len(),
            refused: caught_up.refused.len(),
            ..Delivery::default()
        };
        self.received.mark += 1;
        self.received.unreadable.extend(&caught_up.unreadable);
        if !caught_up.refused.is_empty() {
            self.forget_lookup();
        }
        for key in caught_up.refused {
            if let Some(aside) = self.received.aside.remove(&key) {
                self.refuse(key, content_hash(&aside.entry));
            }
        }
        for key in caught_up.joined {
            if let Some(aside) = self.received.aside.remove(&key) {
                self.expose(aside.entry);
            }
        }
        self.index_log();
        // The follower's log took what arrived before what was written here meanwhile.
        self.keep_replay(caught_up.replay.reordered());
        snapshots(self).go_on_from(caught_up.snapshots);
        let mut parts = caught_up.parts;
        self.apply_private(reg, self.branch, &mut parts.0)?;
        let view = self.finish_view(reg, parts, self.user, self.branch)?;
        Ok((view, delivery))
    }

    /// Whether entries wait for a replay that a [`Follower`] has not taken over.
    #[must_use]
    pub fn has_news(&self, follower: Option<&Follower>) -> bool {
        let waiting = self.awaiting_replay();
        let mut waiting = waiting.iter();
        waiting.any(|key| follower.is_none_or(|follower| !follower.given.contains(key)))
    }
}
