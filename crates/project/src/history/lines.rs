//! The line of changes a branch shows for one data, from the branches it came from to its newest,
//! see [`History::line`].

use super::{EntryKind, History, Relation};
use crate::branch::BranchId;
use crate::graph::Index;
use crate::history::LogKey;
use crate::oplog::{LogEntry, LogPayload};
use crate::{DataId, FORKS_SCOPE};
use std::collections::{BTreeSet, HashMap};

/// Where a branch started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fork {
    /// The position of the entry that started it.
    pub position: usize,
    /// The branch it started from.
    pub from: BranchId,
    /// The entries it started with.
    holds: BTreeSet<LogKey>,
}

/// What a point of a [`History::line`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointKind {
    Change(Relation),
    /// A merge into the branch that changed the data or data it reads.
    Merge(Relation),
    /// The branch starts here.
    Fork,
}

/// One point of a [`History::line`], the state right after an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinePoint {
    pub position: usize,
    /// The branch the state is of: the line's own, or before its start one it came from.
    pub branch: BranchId,
    pub kind: PointKind,
}

impl History {
    /// Where `branch` started, `None` for Main and a branch older than recorded forks.
    #[must_use]
    pub fn fork_of(&self, branch: BranchId) -> Option<&Fork> {
        self.forks.get(&branch)
    }

    /// The points of `root` on `branch` in log order at which a document holds it: those of the
    /// branch it started from up to there, its start, then its own changes. An edit a merge
    /// brought shows with the merge, not where it was made.
    #[must_use]
    pub fn line(&self, root: DataId, branch: BranchId) -> Vec<LinePoint> {
        let mut line = self.line_before(root, branch, usize::MAX);
        line.retain(|point| self.holds_on(point.position, root, point.branch));
        line
    }

    /// The line of `branch`, whose start lies before the entry at `before`.
    fn line_before(&self, root: DataId, branch: BranchId, before: usize) -> Vec<LinePoint> {
        let fork = self
            .fork_of(branch)
            .filter(|fork| fork.position < before && fork.from != branch);
        let mut line = fork.map_or_else(Vec::new, |fork| {
            let mut came = self.line_before(root, fork.from, fork.position);
            came.retain(|point| fork.holds.contains(&self.entries[point.position].key));
            came
        });
        for mark in self.marks_on(root, branch) {
            let entry = &self.entries[mark.position];
            if entry.branch != Some(branch) {
                continue;
            }
            let merges = match entry.kind {
                EntryKind::Undo { target } | EntryKind::Redo { target } => {
                    target.is_some_and(|target| {
                        matches!(self.entries[target].kind, EntryKind::Merge { .. })
                    })
                }
                EntryKind::Merge { .. } => true,
                _ => false,
            };
            let kind = if fork.is_some_and(|fork| fork.position == mark.position) {
                PointKind::Fork
            } else if merges && mark.relation == Relation::Other {
                continue;
            } else if matches!(entry.kind, EntryKind::Merge { .. }) {
                PointKind::Merge(mark.relation)
            } else {
                PointKind::Change(mark.relation)
            };
            line.push(LinePoint {
                position: mark.position,
                branch,
                kind,
            });
        }
        line
    }

    /// The history the merge at `position` saw when its review opened, including entries
    /// outside the source branch. A change that arrived before acceptance can still be absent.
    /// Returns `None` if there is no merge at that position.
    #[must_use]
    pub fn merge_history(&self, position: usize) -> Option<BTreeSet<LogKey>> {
        let entry = self.log.get(position)?;
        let LogPayload::MergeBranch { taken, .. } = &entry.payload else {
            return None;
        };
        let before = &self.log[..position];
        Some(taken.as_ref().map_or_else(
            // Format version 1 took everything below the merge's clock.
            || {
                before
                    .iter()
                    .take_while(|earlier| earlier.lamport < entry.lamport)
                    .map(LogEntry::key)
                    .collect()
            },
            |heads| Index::new(before).reached(heads),
        ))
    }

    /// The position of the newest entry that changed `branch`, its start included and the branch
    /// list left out, `None` before the first.
    #[must_use]
    pub fn newest_on(&self, branch: BranchId) -> Option<usize> {
        self.entries.iter().rposition(|entry| {
            entry.branch == Some(branch)
                && entry.kind.changes_project()
                && entry.scope != Some(self.list)
        })
    }

    /// The position of the newest entry before `position` that changed the branch the entry at
    /// `position` is on.
    #[must_use]
    pub fn previous_on_branch(&self, position: usize) -> Option<usize> {
        let branch = self.entries.get(position)?.branch;
        self.entries[..position]
            .iter()
            .rposition(|entry| entry.branch == branch && entry.kind.changes_project())
    }
}

impl EntryKind {
    /// Whether the entry changes what every user sees of the project. An Undo or a Redo that had
    /// nothing left to reach, which earlier versions wrote, does not.
    #[must_use]
    pub const fn changes_project(&self) -> bool {
        matches!(
            self,
            Self::Edit { .. }
                | Self::Undo { target: Some(_) }
                | Self::Redo { target: Some(_) }
                | Self::Merge { .. }
        )
    }
}

/// Where each branch of `log`, sorted, started.
pub(super) fn forks(log: &[LogEntry]) -> HashMap<BranchId, Fork> {
    let mut forks = HashMap::new();
    let mut index = None;
    for (position, entry) in log.iter().enumerate() {
        let LogPayload::MergeBranch { from, into, taken } = &entry.payload else {
            continue;
        };
        let Some(taken) = taken.as_ref().filter(|_| entry.scope == Some(FORKS_SCOPE)) else {
            continue;
        };
        forks.entry(*into).or_insert_with(|| Fork {
            position,
            from: *from,
            holds: index.get_or_insert_with(|| Index::new(log)).reached(taken),
        });
    }
    forks
}
