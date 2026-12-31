//! Sets of entry keys, as runs of consecutive clocks per session.

use project::{LogKey, SessionId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The most runs one set holds, and all that one peer says of its entries. A log whose writers
/// take turns has one per entry.
pub const MAX_RUNS: usize = 1 << 20;

/// Which entries a peer holds, per session as runs of clocks.
///
/// A run `[first, last]` holds an entry at every clock between. A clock the session skips is in
/// no run, so an entry added there later counts as missing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Listed", into = "Listed")]
pub struct Keys {
    /// The last clock of each run by its session and its first. One flat map, since somebody can
    /// list a million sessions of one entry.
    runs: BTreeMap<(SessionId, u64), u64>,
}

type Listed = BTreeMap<SessionId, Vec<[u64; 2]>>;

#[derive(Clone, Copy, Debug, thiserror::Error)]
#[error("The runs of clocks are out of order or too many.")]
pub struct KeysError;

impl TryFrom<Listed> for Keys {
    type Error = KeysError;

    fn try_from(sessions: Listed) -> Result<Self, KeysError> {
        let mut keys = Self::default();
        for (session, runs) in sessions {
            let sound = runs.iter().all(|[first, last]| first <= last)
                && runs.windows(2).all(|pair| pair[0][1] < pair[1][0]);
            if !sound || keys.runs.len() + runs.len() > MAX_RUNS {
                return Err(KeysError);
            }
            for run in runs {
                keys.add(session, run);
            }
        }
        Ok(keys)
    }
}

impl From<Keys> for Listed {
    fn from(keys: Keys) -> Self {
        let mut listed = Self::new();
        for ((session, first), last) in keys.runs {
            listed.entry(session).or_default().push([first, last]);
        }
        listed
    }
}

impl Keys {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// The sessions it holds entries of, one as often as it has runs.
    pub(crate) fn sessions(&self) -> impl Iterator<Item = SessionId> + '_ {
        self.runs.keys().map(|(session, _)| *session)
    }

    /// How many runs it holds, which is what it takes in memory.
    pub(crate) fn runs(&self) -> usize {
        self.runs.len()
    }

    /// How many entries it holds.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.runs.iter().fold(0, |sum, ((_, first), last)| {
            sum.saturating_add(last - first).saturating_add(1)
        })
    }

    /// The run of `session` that starts at `clock` or is the last to start before it.
    fn run_at(&self, session: SessionId, clock: u64) -> Option<[u64; 2]> {
        let mut before = self.runs.range((session, 0)..=(session, clock));
        let ((_, first), last) = before.next_back()?;
        Some([*first, *last])
    }

    #[must_use]
    pub fn contains(&self, key: &LogKey) -> bool {
        self.run_at(key.session, key.lamport)
            .is_some_and(|[_, last]| key.lamport <= last)
    }

    pub fn insert(&mut self, key: LogKey) {
        self.add(key.session, [key.lamport; 2]);
    }

    /// Adds a run, joining those it overlaps or continues.
    fn add(&mut self, session: SessionId, [mut first, mut last]: [u64; 2]) {
        if let Some([start, end]) = self.run_at(session, first) {
            if end.saturating_add(1) >= first {
                first = start;
            }
        }
        let touched = |last: u64| (session, first)..=(session, last.saturating_add(1));
        while let Some((&run, &end)) = self.runs.range(touched(last)).next() {
            self.runs.remove(&run);
            last = last.max(end);
        }
        self.runs.insert((session, first), last);
    }

    pub fn remove(&mut self, key: &LogKey) {
        let clock = key.lamport;
        let run = self.run_at(key.session, clock);
        let Some([first, last]) = run.filter(|[_, last]| clock <= *last) else {
            return;
        };
        self.runs.remove(&(key.session, first));
        if first < clock {
            self.runs.insert((key.session, first), clock - 1);
        }
        if clock < last {
            self.runs.insert((key.session, clock + 1), last);
        }
    }

    /// Adds every key of `other`.
    ///
    /// # Errors
    /// Returns [`KeysError`] when that makes more runs than a peer keeps of another.
    pub(crate) fn extend(&mut self, other: Self) -> Result<(), KeysError> {
        for ((session, first), last) in other.runs {
            self.add(session, [first, last]);
        }
        if self.runs.len() > MAX_RUNS {
            return Err(KeysError);
        }
        Ok(())
    }
}

impl FromIterator<LogKey> for Keys {
    fn from_iter<T: IntoIterator<Item = LogKey>>(keys: T) -> Self {
        let mut out = Self::default();
        for key in keys {
            out.insert(key);
        }
        out
    }
}
