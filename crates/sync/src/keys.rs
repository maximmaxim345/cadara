//! Sets of entry keys, as runs of consecutive clocks per session.

use project::{LogKey, SessionId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The most runs one set holds. A log whose writers take turns has one per entry.
const MAX_RUNS: usize = 1 << 20;

/// Which entries a peer holds, per session as runs of clocks.
///
/// A run `[first, last]` holds an entry at every clock between. A clock the session skips is in
/// no run, so an entry added there later counts as missing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Listed", into = "Listed")]
pub struct Keys {
    /// The last clock of each run by its first. No session is without one.
    sessions: BTreeMap<SessionId, BTreeMap<u64, u64>>,
    runs: usize,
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
            if !sound || keys.runs + runs.len() > MAX_RUNS {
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
        let list = |runs: BTreeMap<u64, u64>| runs.into_iter().map(Into::into).collect();
        let sessions = keys.sessions.into_iter();
        sessions.map(|(s, runs)| (s, list(runs))).collect()
    }
}

impl Keys {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    /// The sessions it holds entries of.
    pub(crate) fn sessions(&self) -> impl Iterator<Item = SessionId> + '_ {
        self.sessions.keys().copied()
    }

    /// How many entries it holds.
    #[must_use]
    pub fn count(&self) -> u64 {
        let runs = self.sessions.values().flatten();
        runs.fold(0, |sum, (first, last)| {
            sum.saturating_add(last - first).saturating_add(1)
        })
    }

    /// The run of `session` that starts at `clock` or is the last to start before it.
    fn run_at(&self, session: SessionId, clock: u64) -> Option<[u64; 2]> {
        let runs = self.sessions.get(&session)?;
        let (first, last) = runs.range(..=clock).next_back()?;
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
        let runs = self.sessions.entry(session).or_default();
        while let Some((&start, &end)) = runs.range(first..=last.saturating_add(1)).next() {
            runs.remove(&start);
            self.runs -= 1;
            last = last.max(end);
        }
        runs.insert(first, last);
        self.runs += 1;
    }

    pub fn remove(&mut self, key: &LogKey) {
        let clock = key.lamport;
        let run = self.run_at(key.session, clock);
        let Some([first, last]) = run.filter(|[_, last]| clock <= *last) else {
            return;
        };
        let Some(runs) = self.sessions.get_mut(&key.session) else {
            return;
        };
        runs.remove(&first);
        self.runs -= 1;
        if first < clock {
            runs.insert(first, clock - 1);
            self.runs += 1;
        }
        if clock < last {
            runs.insert(clock + 1, last);
            self.runs += 1;
        }
        if runs.is_empty() {
            self.sessions.remove(&key.session);
        }
    }

    /// Adds every key of `other`.
    ///
    /// # Errors
    /// Returns [`KeysError`] when that makes more runs than a peer keeps of another.
    pub(crate) fn extend(&mut self, other: Self) -> Result<(), KeysError> {
        for (session, runs) in other.sessions {
            for run in runs {
                self.add(session, run.into());
            }
        }
        if self.runs > MAX_RUNS {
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
