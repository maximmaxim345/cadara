//! Which entries the history of one data shows on a branch, see [`History::marks_on`].

use super::{resolve_sessions, EntryDescription, EntryKind, History, Shape};
use crate::branch::BranchId;
use crate::oplog::{LogEntry, LogPayload};
use crate::user::SessionId;
use crate::{resolve, DataId};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// How an entry of a data's history relates to that data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    /// The entry changed the data, see [`EntryDescription::data`].
    Direct,
    /// The entry changed data the data reads, directly or through others, right before or
    /// right after it on the branch of the entry's session.
    Component,
    /// A merge into the history's branch, or an Undo or Redo of one, that brought no change
    /// of the data or of data it read.
    Other,
}

/// An entry the history of one data shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    /// The position of the entry.
    pub position: usize,
    pub relation: Relation,
    /// For an edit of another branch, the position of the first merge into the history's
    /// branch that brought it and is in effect at the end of the log, else of the first that
    /// brought it, such as the merge a branch starts with.
    pub via: Option<usize>,
}

impl Shape {
    /// `root` and the data it reads, directly or through others.
    fn reach(&self, root: DataId) -> BTreeSet<DataId> {
        let mut reached = BTreeSet::new();
        let mut pending = vec![root];
        while let Some(data) = pending.pop() {
            if reached.insert(data) {
                pending.extend(self.references.get(&data).into_iter().flatten());
            }
        }
        reached
    }
}

impl History {
    /// The positions of the edits of other branches the merge at `position` made visible on
    /// the branch it merged into, by today's rule that a merge brings what its source had
    /// below its clock. Empty for other entries.
    #[must_use]
    pub fn brought(&self, position: usize) -> &[usize] {
        self.brought.get(&position).map_or(&[], Vec::as_slice)
    }

    /// The edits, Undos, Redos and merges the history of `root` on this history's branch
    /// shows, once each, in log order, see [`History::marks_on`].
    #[must_use]
    pub fn marks(&self, root: DataId) -> Vec<Mark> {
        self.marks_on(root, self.branch)
    }

    /// The edits, Undos, Redos and merges the history of `root` on `branch` shows, once each,
    /// in log order.
    ///
    /// An edit, or an Undo or a Redo of one, counts when it changed `root` or data `root` read
    /// right before or right after it, on the branch of the entry's session. Entries of
    /// `branch`'s sessions count, edits of other branches that a merge into `branch` brought
    /// ([`Mark::via`]), and an Undo or a Redo of another branch whose edit `branch` shows right
    /// then, since it changes `branch` at once. A merge into `branch` written by one of its
    /// sessions, and an Undo or a Redo of one, always counts, by what it brought.
    ///
    /// Not counted yet: a merge into `branch` written by a session of another branch, though
    /// it changes `branch`.
    #[must_use]
    pub fn marks_on(&self, root: DataId, branch: BranchId) -> Vec<Mark> {
        let mut first: HashMap<usize, usize> = HashMap::new();
        for in_effect in [true, false] {
            for (position, entry) in self.entries.iter().enumerate() {
                if let EntryKind::Merge { into, undone, .. } = entry.kind {
                    if into == branch && entry.branch == Some(branch) && in_effect != undone {
                        for &edit in self.brought(position) {
                            first.entry(edit).or_insert(position);
                        }
                    }
                }
            }
        }
        let merges_here = |entry: &EntryDescription| matches!(entry.kind, EntryKind::Merge { into, .. } if into == branch);
        let mut cache: Vec<(Arc<Shape>, BTreeSet<DataId>)> = Vec::new();
        let mut reach_of = |shape: &Arc<Shape>| -> BTreeSet<DataId> {
            if let Some((_, reached)) = cache.iter().find(|(of, _)| Arc::ptr_eq(of, shape)) {
                return reached.clone();
            }
            let reached = shape.reach(root);
            if cache.len() == 4 {
                cache.remove(0);
            }
            cache.push((Arc::clone(shape), reached.clone()));
            reached
        };
        let mut marks = Vec::new();
        let mut merges = Merges::new();
        for (position, entry) in self.entries.iter().enumerate() {
            self.follow_merges(position, &mut merges);
            let here = entry.branch == Some(branch);
            let target = match entry.kind {
                EntryKind::Undo { target } | EntryKind::Redo { target } => target,
                _ => None,
            };
            let via = first.get(&position).copied();
            let steps_shown = !here && target.is_some_and(|t| self.shown_on(t, branch, &merges));
            if !here && via.is_none() && !steps_shown {
                continue;
            }
            let merge = here
                && match entry.kind {
                    EntryKind::Merge { .. } => merges_here(entry),
                    _ => target.is_some_and(|t| merges_here(&self.entries[t])),
                };
            let counts = merge || matches!(entry.kind, EntryKind::Edit { .. }) || target.is_some();
            if !counts {
                continue;
            }
            let data = match (&entry.kind, target) {
                (EntryKind::Merge { .. }, _) => self.merged_data(position),
                (_, Some(t)) if matches!(self.entries[t].kind, EntryKind::Merge { .. }) => {
                    self.merged_data(t)
                }
                _ => entry.data.clone(),
            };
            let shapes = &self.shapes[&entry.branch.unwrap_or(self.branch)];
            let relation = if data.contains(&root) {
                Some(Relation::Direct)
            } else {
                let mut used = position
                    .checked_sub(1)
                    .map_or_else(BTreeSet::new, |p| reach_of(&shapes[p]));
                used.extend(reach_of(&shapes[position]));
                (!data.is_disjoint(&used)).then_some(Relation::Component)
            };
            if let Some(relation) = relation.or_else(|| merge.then_some(Relation::Other)) {
                marks.push(Mark {
                    position,
                    relation,
                    via,
                });
            }
        }
        marks
    }

    /// The data of the edits the merge at `position` brought.
    fn merged_data(&self, position: usize) -> BTreeSet<DataId> {
        self.brought(position)
            .iter()
            .flat_map(|&edit| self.entries[edit].data.iter().copied())
            .collect()
    }

    /// Whether `branch` shows the edit at `edit` of another branch while `merges` are in effect.
    fn shown_on(&self, edit: usize, branch: BranchId, merges: &Merges) -> bool {
        let Some(from) = self.entries[edit].branch else {
            return false;
        };
        from != branch
            && matches!(self.entries[edit].kind, EntryKind::Edit { .. })
            && resolve::op_is_visible(self.log[edit].lamport, from, branch, u64::MAX, merges)
    }

    /// Makes `merges`, those in effect before the entry at `position`, those in effect after it.
    fn follow_merges(&self, position: usize, merges: &mut Merges) {
        let (at, ends) = match self.entries[position].kind {
            EntryKind::Merge { .. } => (position, false),
            EntryKind::Undo { target: Some(at) } => (at, true),
            EntryKind::Redo { target: Some(at) } => (at, false),
            _ => return,
        };
        let EntryKind::Merge { from, into, .. } = self.entries[at].kind else {
            return;
        };
        let merge = (from, self.log[at].lamport);
        let into = merges.entry(into).or_default();
        if !ends {
            into.push(merge);
        } else if let Some(ended) = into.iter().position(|other| *other == merge) {
            into.remove(ended);
        }
    }
}

/// The merges in effect into each branch with their sources and clocks, as
/// [`resolve::op_is_visible`] reads them.
type Merges = HashMap<BranchId, Vec<(BranchId, u64)>>;

/// The merges in effect at the end of `prefix`, as [`resolve::op_is_visible`] reads them.
fn live_merges(prefix: &[LogEntry]) -> Merges {
    let (active, _) = resolve_sessions(prefix);
    let live: Vec<&LogEntry> = active
        .iter()
        .map(|&p| &prefix[p])
        .filter(|entry| matches!(entry.payload, LogPayload::MergeBranch { .. }))
        .collect();
    resolve::live_merges_index(&live)
}

/// The edits a merge at `position` of `log` made visible on `into`: those of other branches,
/// in effect there, that the merges in effect before it did not make visible and those after
/// it do.
pub(super) fn brought(
    log: &[LogEntry],
    position: usize,
    into: BranchId,
    branch_of: impl Fn(SessionId) -> Option<BranchId>,
) -> Vec<usize> {
    let before = live_merges(&log[..position]);
    let after = live_merges(&log[..=position]);
    let (active, _) = resolve_sessions(&log[..=position]);
    (0..position)
        .filter(|&p| matches!(log[p].payload, LogPayload::Changes(_)) && active.contains(&p))
        .filter(|&p| {
            let entry = &log[p];
            branch_of(entry.session).is_some_and(|branch| {
                let visible =
                    |merges| resolve::op_is_visible(entry.lamport, branch, into, u64::MAX, merges);
                branch != into && !visible(&before) && visible(&after)
            })
        })
        .collect()
}
