//! Replay snapshots: the [`State`] a replay reached at points of the log, kept in memory per
//! branch and viewer, so a view at any position replays only the entries after the newest snapshot
//! it can start from. Nothing here is saved.
//!
//! # When a snapshot is valid
//!
//! A snapshot at key `k` holds the state after the entries a replay applied at or below `k`, and
//! the [`Fingerprint`] of their keys in key order. A key always holds the same entry, and a
//! session the same user and branch, so for one branch, viewer and set of modules with their
//! replay hooks the state follows from those keys alone. Only a faulty writer starts a session
//! twice: another branch changes the keys applied, and another user drops the snapshots
//! ([`Line::declare`]). A replay that applies entries at or below `k` with the same
//! fingerprint therefore reaches the same state at `k`, and starts from the snapshot instead: a
//! view through snapshots always equals a replay from the start.
//!
//! For a view at a position after `k`, the fingerprints differ when
//! - an Undo or Redo after `k` cancels or restores an entry at or below `k`,
//! - a branch merge after `k`, or an Undo or Redo of one, shows or hides an entry at or below `k`,
//! - an entry arrived at or below `k`, from another replica, that the view applies.
//!
//! A view drops the snapshots at or below its position that it cannot start from. The others
//! stay: snapshots above the entry an Undo cancels serve views before the Undo, which the history
//! of the project shows, until such a view at or after the Undo drops them.
//!
//! # Which snapshots are kept
//!
//! Positions count the entries at or below them. A snapshot at distance `d` from the nearest of
//! the tip of the log and the position of the last view before the tip is kept when its position
//! is a multiple of the grid at `d`: the smallest power of two times [`GAP`] that is at least
//! `d` / [`RATIO`]. The snapshot at the last view is kept too, and of all these the [`KEPT`]
//! nearest. A replay offers a snapshot wherever this keeps one. The grids are
//! nested, so a snapshot stays while the tip moves on until its grid grows past it.
//!
//! So where replays passed, a view near the tip or the last view replays fewer than twice
//! [`GAP`] entries, and one farther away a number that grows with its distance from them. Each
//! side of the tip and the last view keeps about `RATIO / 2` snapshots per doubling of the
//! distance, so their number grows with the logarithm of the length of the log. Snapshots share
//! each data that is alike in them, so one costs the data changed since the snapshot before it. At
//! most [`LINES`] branch and viewer pairs keep snapshots, the least recently used dropped first.

use crate::branch::BranchId;
use crate::module_data::ModuleRegistry;
use crate::replay::{registered, Registered, State};
use crate::user::{SessionId, UserId};
use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::sync::Arc;

/// The key of a log entry, which orders the log.
pub type Key = (u64, SessionId);

/// Entries between kept snapshots near the tip and the last view.
pub const GAP: usize = 16;
/// Kept snapshots lie at least their distance from the tip or the last view divided by this apart.
pub const RATIO: usize = 4;
/// Snapshots kept per branch and viewer.
pub const KEPT: usize = 64;
/// Branch and viewer pairs that keep snapshots, and branches that keep a replay.
pub const LINES: usize = 4;

/// The hash of the entries a replay applied, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint(blake3::Hash);

/// The entries a replay applied so far, hashed in order.
///
/// The keys are gathered and hashed in runs, which BLAKE3 hashes about twice as fast as one key
/// at a time. The hash is the same however the runs fall.
#[derive(Debug, Clone, Default)]
pub struct Trail {
    hasher: blake3::Hasher,
    pending: Vec<u8>,
}

/// Keys gathered before they are hashed.
const RUN: usize = 16 * 1024;

impl Trail {
    /// Adds the entry at `key`.
    pub fn push(&mut self, key: Key) {
        key.hash(&mut Feed(&mut self.pending));
        if self.pending.len() >= RUN {
            self.hasher.update(&self.pending);
            self.pending.clear();
        }
    }

    pub fn fingerprint(&mut self) -> Fingerprint {
        self.hasher.update(&self.pending);
        self.pending.clear();
        Fingerprint(self.hasher.finalize())
    }
}

/// Gathers the bytes a [`Hash`] writes.
struct Feed<'a>(&'a mut Vec<u8>);

impl std::hash::Hasher for Feed<'_> {
    fn write(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    fn finish(&self) -> u64 {
        unreachable!("only the BLAKE3 hash is read")
    }
}

#[derive(Debug, Clone)]
struct Snapshot {
    /// The number of entries at or below its key when it was taken. Entries that land below it
    /// later leave it short, which only changes which snapshots [`Line::thin`] keeps.
    index: usize,
    fingerprint: Fingerprint,
    state: Arc<State>,
}

/// The snapshots of one branch and viewer.
#[derive(Debug, Default, Clone)]
pub struct Line {
    registered: Registered,
    kept: BTreeMap<Key, Snapshot>,
    /// The user of each session the snapshots were taken with.
    users: HashMap<SessionId, UserId>,
    /// The number of entries at or below the position of the last view before the tip, when it
    /// was viewed. Like [`Snapshot::index`] it can fall short later.
    view: Option<usize>,
}

impl Line {
    /// Takes the user each of `sessions` declares for the replay about to start. Drops the
    /// snapshots when one declared another user before, whose user state they hold.
    pub fn declare(&mut self, sessions: &HashMap<SessionId, UserId>) {
        let mut moved = false;
        for (session, user) in sessions {
            let before = self.users.insert(*session, *user);
            moved |= before.is_some_and(|before| before != *user);
        }
        if moved {
            self.kept.clear();
        }
    }

    /// Where a replay of the entries `keys`, applying those with a trail key in `marks`, starts:
    /// the number of entries the newest snapshot it can start from covers, its state and the
    /// trail up to it. Drops the snapshots at or below the last entry that the replay cannot
    /// start from.
    pub fn base(&mut self, keys: &[Key], marks: &[Option<Key>]) -> (usize, State, Trail) {
        let mut trail = Trail::default();
        let mut base = (0, None, Trail::default());
        let mut passed = Vec::new();
        if let Some(last) = keys.last() {
            let mut hashed = 0;
            for (key, snapshot) in self.kept.range(..=last) {
                let count = keys.partition_point(|k| k <= key);
                for mark in marks[hashed..count].iter().flatten() {
                    trail.push(*mark);
                }
                hashed = count;
                if trail.fingerprint() == snapshot.fingerprint {
                    base = (count, Some(*key), trail.clone());
                } else {
                    passed.push(*key);
                }
            }
        }
        for key in passed {
            self.kept.remove(&key);
        }
        let (count, key, trail) = base;
        let state = key.map(|key| State::clone(&self.kept[&key].state));
        (count, state.unwrap_or_default(), trail)
    }

    /// The distance of the snapshot after `index` entries from the nearest of the tip of a log
    /// of `tip` entries and the last view before the tip.
    fn distance(&self, index: usize, tip: usize) -> usize {
        let from_tip = tip.abs_diff(index);
        self.view
            .map_or(from_tip, |view| from_tip.min(view.abs_diff(index)))
    }

    /// Whether the keeping policy keeps a snapshot after `index` entries of a log of `tip` entries.
    pub fn keeps(&self, index: usize, tip: usize) -> bool {
        let grid = self
            .distance(index, tip)
            .div_ceil(RATIO * GAP)
            .max(1)
            .next_power_of_two()
            * GAP;
        self.view == Some(index) || index.is_multiple_of(grid)
    }

    /// Keeps `state`, reached by the entries with `fingerprint`, the last at `key` and the `index`th.
    pub fn offer(&mut self, key: Key, index: usize, fingerprint: Fingerprint, state: &State) {
        if self
            .kept
            .get(&key)
            .is_some_and(|kept| kept.fingerprint == fingerprint)
        {
            return;
        }
        self.kept.insert(
            key,
            Snapshot {
                index,
                fingerprint,
                state: Arc::new(state.clone()),
            },
        );
    }

    /// Records the position of a view before the tip, as the number of entries at or below it.
    pub const fn viewed(&mut self, index: usize) {
        self.view = Some(index);
    }

    /// Drops the snapshots the keeping policy leaves out, for a log of `tip` entries.
    pub fn thin(&mut self, tip: usize) {
        let kept = std::mem::take(&mut self.kept);
        let mut nearest: Vec<(usize, Key, Snapshot)> = kept
            .into_iter()
            .filter(|(_, snapshot)| self.keeps(snapshot.index, tip))
            .map(|(key, snapshot)| (self.distance(snapshot.index, tip), key, snapshot))
            .collect();
        nearest.sort_unstable_by_key(|(distance, key, _)| (*distance, *key));
        nearest.truncate(KEPT);
        self.kept = nearest
            .into_iter()
            .map(|(_, key, snapshot)| (key, snapshot))
            .collect();
    }
}

/// The snapshots of a project, per branch and viewer.
///
/// The viewer is part of the key because a state holds the user data of its viewer. A project
/// has one user today, so only the branch varies.
///
/// A view takes its line out for the replay and puts it back after. A second view of the same
/// line meanwhile starts from an empty one and replays from the start, and the line put back last
/// stays. That is slower, never wrong; the app opens views on one thread.
///
/// Copies of the project for browsing its history keep lines of their own, so their views at
/// points far from the tip never drop the snapshots that views of the project start from.
#[derive(Debug, Default)]
pub struct Snapshots {
    lines: Lines,
    browsing: Lines,
}

impl Snapshots {
    /// Takes out the snapshots of `branch` and `viewer`, none when they were taken with other modules or hooks.
    pub fn take(&mut self, branch: BranchId, viewer: UserId, reg: &ModuleRegistry) -> Line {
        self.lines
            .take(branch, viewer, reg)
            .unwrap_or_else(|| Line::empty(reg))
    }

    /// A copy of the snapshots views of the project start from, for [`Snapshots::go_on_from`].
    pub fn lines(&self) -> Lines {
        self.lines.clone()
    }

    /// Takes the snapshots of another replica of the project over those of the same branch and
    /// viewer here.
    pub fn go_on_from(&mut self, lines: Lines) {
        for (branch, viewer, line) in lines.0 {
            self.lines.put(branch, viewer, line);
        }
    }

    /// Puts back the snapshots of `branch` and `viewer`, as the most recently used.
    pub fn put(&mut self, branch: BranchId, viewer: UserId, line: Line) {
        self.lines.put(branch, viewer, line);
    }

    /// Takes out the snapshots for browsing the history of `branch` for `viewer`, a copy of those
    /// of its views while none are kept.
    pub fn take_browsing(
        &mut self,
        branch: BranchId,
        viewer: UserId,
        reg: &ModuleRegistry,
    ) -> Line {
        self.browsing.take(branch, viewer, reg).unwrap_or_else(|| {
            let line = self.take(branch, viewer, reg);
            let copy = line.clone();
            self.put(branch, viewer, line);
            copy
        })
    }

    /// Puts back the snapshots for browsing the history of `branch` for `viewer`.
    pub fn put_browsing(&mut self, branch: BranchId, viewer: UserId, line: Line) {
        self.browsing.put(branch, viewer, line);
    }
}

impl Line {
    fn empty(reg: &ModuleRegistry) -> Self {
        Self {
            registered: registered(reg),
            ..Self::default()
        }
    }
}

/// Lines by branch and viewer, the least recently used dropped past [`LINES`].
#[derive(Debug, Default, Clone)]
pub struct Lines(Vec<(BranchId, UserId, Line)>);

impl Lines {
    /// The line of `branch` and `viewer`, `None` when there is none or it was taken with other modules or hooks.
    fn take(&mut self, branch: BranchId, viewer: UserId, reg: &ModuleRegistry) -> Option<Line> {
        let registered = registered(reg);
        self.0
            .iter()
            .position(|(b, v, _)| *b == branch && *v == viewer)
            .map(|at| self.0.remove(at).2)
            .filter(|line| line.registered == registered)
    }

    fn put(&mut self, branch: BranchId, viewer: UserId, line: Line) {
        self.0.retain(|(b, v, _)| *b != branch || *v != viewer);
        self.0.push((branch, viewer, line));
        if self.0.len() > LINES {
            self.0.remove(0);
        }
    }
}
