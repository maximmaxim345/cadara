//! A merge worked out on copies of the project before anything is written
//! (`docs/specs/branches.md` section 6), see [`MergeProposal`].

use crate::branch::BranchId;
use crate::history::LogKey;
use crate::module_data::ModuleRegistry;
use crate::oplog::{LogEntry, LogPayload};
use crate::replay::Upto;
use crate::rules::Rules;
use crate::user::SessionId;
use crate::{MergeBranchError, Project, ProjectViewError, ReviewItem, StaleChoice, UserStateAt};
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};

/// Error of [`Project::propose_merge`].
#[derive(Debug, thiserror::Error)]
pub enum ProposeMergeError {
    #[error(transparent)]
    Merge(#[from] MergeBranchError),
    #[error(transparent)]
    View(#[from] ProjectViewError),
}

/// Error of [`MergeProposal::accept`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AcceptMergeError {
    #[error("The branch changed since the review showed it, review the result again.")]
    Moved,
    #[error(transparent)]
    Merge(#[from] MergeBranchError),
}

/// Which branches of a merge hold a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MergeSide {
    /// Only the branch the merge goes into.
    Into,
    /// Only the branch it takes.
    From,
    Both,
}

/// What [`MergeProposal::accept`] wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Merged {
    /// The choices that settle an item now.
    pub settled: usize,
}

/// A merge of one branch into the open one, written nowhere but in copies of the project.
///
/// It holds the open branch before the merge, the source frozen as it was when the proposal was
/// made, and the result with the choices made so far. Dropping it cancels the merge.
///
/// Making one replays the project several times. A project a frame draws from hands a
/// [`Project::read_only_at`] copy of itself to another thread, which makes the proposal of that,
/// and [`MergeProposal::accept`] takes the project itself again.
#[derive(Debug)]
pub struct MergeProposal {
    from: BranchId,
    into: BranchId,
    /// The heads the source was frozen at.
    taken: Vec<LogKey>,
    before: Project,
    source: Project,
    /// The merge without a choice, whose items the review lists.
    merged: Project,
    result: Project,
    items: Vec<ReviewItem>,
    choices: Vec<(ReviewItem, Value)>,
    /// The entries of the project the open branch was read from.
    read: usize,
}

/// The merge that brought an item, with the branches as its review showed them.
#[derive(Debug)]
pub struct MergeBehind {
    pub merge: LogKey,
    pub from: BranchId,
    pub into: BranchId,
    /// The branch it went into, before it.
    pub before: Project,
    /// The source as it took it.
    pub source: Project,
}

impl MergeBehind {
    /// Which of the two branches held the change at each of `keys`, `None` for one neither did.
    #[must_use]
    pub fn sides(&self, reg: &ModuleRegistry, keys: &[LogKey]) -> Vec<Option<MergeSide>> {
        let into = self.before.applied_changes(reg, self.into);
        let from = self.source.applied_changes(reg, self.from);
        sides(&into, &from, keys)
    }
}

fn sides(
    into: &BTreeSet<LogKey>,
    from: &BTreeSet<LogKey>,
    keys: &[LogKey],
) -> Vec<Option<MergeSide>> {
    let side = |key| match (into.contains(key), from.contains(key)) {
        (true, true) => Some(MergeSide::Both),
        (true, false) => Some(MergeSide::Into),
        (false, true) => Some(MergeSide::From),
        (false, false) => None,
    };
    keys.iter().map(side).collect()
}

impl Project {
    /// The merge that brought `item` to its branch: the first after which the branch held all its
    /// competing changes. `None` for changes made on the branch itself.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub fn merge_behind(
        &self,
        reg: &ModuleRegistry,
        item: &ReviewItem,
    ) -> Result<Option<MergeBehind>, ProjectViewError> {
        let rules = Rules::new(&self.log, reg);
        let holds = |heads: &[LogKey]| {
            let applied = rules.effective(item.branch, &rules.reached(heads));
            item.keys.iter().all(|key| applied.contains(key))
        };
        for (merge, entry) in &rules.index.entries {
            let LogPayload::MergeBranch {
                from,
                into,
                taken: Some(taken),
            } = &entry.payload
            else {
                continue;
            };
            let fork = entry.scope == Some(crate::FORKS_SCOPE);
            if *into != item.branch || fork || !holds(&[*merge]) {
                continue;
            }
            let seen = rules.index.names(entry);
            if holds(&seen) {
                return Ok(None);
            }
            return Ok(Some(MergeBehind {
                merge: *merge,
                from: *from,
                into: *into,
                before: self.copy_at_history(reg, *into, &rules.reached(&seen))?,
                source: self.copy_at_history(reg, *from, &rules.reached(taken))?,
            }));
        }
        Ok(None)
    }

    /// The merge of `from` into the open branch as a proposal, with the source as it is now.
    /// Writes nothing to this project.
    ///
    /// # Errors
    /// Returns an error when [`Project::merge_branch_at`] would refuse the merge, or a module
    /// the log uses is not registered.
    pub fn propose_merge(
        &self,
        reg: &ModuleRegistry,
        from: BranchId,
    ) -> Result<MergeProposal, ProposeMergeError> {
        let taken = self.heads();
        let mut source = self.read_only_at(reg, None, UserStateAt::Present)?;
        source.branch = from;
        source.replay = std::sync::Mutex::default();
        let (before, merged, items) = self.merge_apart(reg, from, &taken)?;
        let result = merged.read_only_at(reg, None, UserStateAt::Present)?;
        Ok(MergeProposal {
            from,
            into: self.branch,
            taken,
            before,
            source,
            merged,
            result,
            items,
            choices: Vec::new(),
            read: self.log.len(),
        })
    }

    /// A copy of the open branch, one with `from` at `taken` merged into it, and the items the
    /// merge brings.
    fn merge_apart(
        &self,
        reg: &ModuleRegistry,
        from: BranchId,
        taken: &[LogKey],
    ) -> Result<(Self, Self, Vec<ReviewItem>), ProposeMergeError> {
        let before = self.read_only_at(reg, None, UserStateAt::Present)?;
        let mut merged = self.read_only_at(reg, None, UserStateAt::Present)?;
        merged.merge_branch_at(from, self.branch, taken.to_vec())?;
        let open: HashSet<_> = before
            .review_items(reg, self.branch)?
            .into_iter()
            .map(|item| (item.data, item.target.to_string(), item.keys))
            .collect();
        let items = merged.review_items(reg, self.branch)?.into_iter();
        let brought =
            items.filter(|i| !open.contains(&(i.data, i.target.to_string(), i.keys.clone())));
        Ok((before, merged, brought.collect()))
    }

    /// The changes `branch` applies, without user state.
    #[must_use]
    pub fn applied_changes(&self, reg: &ModuleRegistry, branch: BranchId) -> BTreeSet<LogKey> {
        let rules = Rules::new(&self.log, reg);
        let effective = rules.effective(branch, &rules.up_to(Upto::Tip));
        let changes = effective
            .iter()
            .filter(|key| matches!(rules.entry(key).payload, LogPayload::Changes(_)));
        changes.copied().collect()
    }
}

impl MergeProposal {
    /// The branch the merge takes.
    #[must_use]
    pub const fn from(&self) -> BranchId {
        self.from
    }

    /// The branch the merge goes into, the open one.
    #[must_use]
    pub const fn into(&self) -> BranchId {
        self.into
    }

    /// The open branch before the merge.
    #[must_use]
    pub const fn before(&self) -> &Project {
        &self.before
    }

    /// The source as the merge takes it.
    #[must_use]
    pub const fn source(&self) -> &Project {
        &self.source
    }

    /// The open branch after the merge and the choices made so far.
    #[must_use]
    pub const fn result(&self) -> &Project {
        &self.result
    }

    /// The items the merge brings, as it leaves them without a choice.
    #[must_use]
    pub fn items(&self) -> &[ReviewItem] {
        &self.items
    }

    /// The value chosen for `item`.
    #[must_use]
    pub fn chosen(&self, item: &ReviewItem) -> Option<&Value> {
        let choice = self.choices.iter().find(|(i, _)| i == item);
        choice.map(|(_, value)| value)
    }

    /// The items without a choice, which a merge now leaves open.
    pub fn left(&self) -> impl Iterator<Item = &ReviewItem> {
        self.items.iter().filter(|item| self.chosen(item).is_none())
    }

    /// Whether the source has nothing the open branch lacks, so the merge changes nothing.
    #[must_use]
    pub fn brings_nothing(&self, reg: &ModuleRegistry) -> bool {
        self.before.applied_changes(reg, self.into) == self.merged.applied_changes(reg, self.into)
    }

    /// Which of the two branches hold the change at each of `keys`, `None` for one neither
    /// applies.
    #[must_use]
    pub fn sides(&self, reg: &ModuleRegistry, keys: &[LogKey]) -> Vec<Option<MergeSide>> {
        let into = self.before.applied_changes(reg, self.into);
        let from = self.source.applied_changes(reg, self.from);
        sides(&into, &from, keys)
    }

    /// Chooses `value` for `item`, also the value the merge gave, or takes the choice back while
    /// `None`. The result shows it at once.
    ///
    /// # Errors
    /// Returns [`StaleChoice`] when the merge brings no such item or its module can not write the
    /// value, and leaves the result as it was.
    pub fn choose(
        &mut self,
        reg: &ModuleRegistry,
        item: &ReviewItem,
        value: Option<Value>,
    ) -> Result<(), StaleChoice> {
        if !self.items.contains(item) {
            return Err(StaleChoice);
        }
        let mut choices = self.choices.clone();
        choices.retain(|(chosen, _)| chosen != item);
        choices.extend(value.map(|value| (item.clone(), value)));
        let (result, settled) = self.with_choices(reg, &choices)?;
        if settled.iter().any(Result::is_err) {
            return Err(StaleChoice);
        }
        self.result = result;
        self.choices = choices;
        Ok(())
    }

    /// The merge with `choices`, under the id of the result, so what was built of it stays valid
    /// where the choices change nothing.
    fn with_choices(
        &self,
        reg: &ModuleRegistry,
        choices: &[(ReviewItem, Value)],
    ) -> Result<(Project, Vec<Result<LogKey, StaleChoice>>), StaleChoice> {
        let copy = self.merged.read_only_at(reg, None, UserStateAt::Present);
        let mut result = copy.map_err(|_| StaleChoice)?;
        result.uuid = self.result.uuid;
        let settled = result.choose_all(reg, choices);
        Ok((result, settled))
    }

    /// Whether `project` still shows the open branch as this proposal has it. Changes on other
    /// branches, the source among them, change nothing here: the source stays as it was taken.
    #[must_use]
    pub fn is_current(&self, project: &Project) -> bool {
        let Some(later) = project.log.get(self.read..) else {
            return false;
        };
        if project.branch != self.into {
            return false;
        }
        if later.is_empty() {
            return true;
        }
        let into: HashSet<SessionId> = project
            .log
            .iter()
            .filter(|entry| {
                matches!(&entry.payload,
                    LogPayload::NewSession { branch, .. } if *branch == self.into)
            })
            .map(|entry| entry.session)
            .collect();
        let moves = |entry: &LogEntry| match &entry.payload {
            LogPayload::NewSession { .. } | LogPayload::UserState(_) => false,
            LogPayload::MergeBranch { into, .. } if *into == self.into => true,
            _ => into.contains(&entry.session),
        };
        !later.iter().any(moves)
    }

    /// Works the merge out again on the open branch as `project` shows it now, with the source as
    /// it was taken. Choices for items that are still the same stay, the others are given back.
    ///
    /// # Errors
    /// Returns an error like [`Project::propose_merge`] and leaves the proposal as it was.
    pub fn refresh(
        &mut self,
        project: &Project,
        reg: &ModuleRegistry,
    ) -> Result<Vec<ReviewItem>, ProposeMergeError> {
        if project.branch != self.into {
            return Err(MergeBranchError::NotOpen.into());
        }
        let (before, merged, items) = project.merge_apart(reg, self.from, &self.taken)?;
        let mut kept = Vec::new();
        let mut dropped = Vec::new();
        for (item, value) in std::mem::take(&mut self.choices) {
            let same = |now: &&ReviewItem| {
                (now.data, &now.target, &now.keys) == (item.data, &item.target, &item.keys)
            };
            match items.iter().find(same) {
                Some(now) => kept.push((now.clone(), value)),
                None => dropped.push(item),
            }
        }
        let mut result = merged.read_only_at(reg, None, UserStateAt::Present)?;
        let uuids = [self.before.uuid, self.merged.uuid, self.result.uuid];
        let settled = result.choose_all(reg, &kept);
        for ((item, value), settled) in kept.into_iter().zip(settled) {
            if settled.is_ok() {
                self.choices.push((item, value));
            } else {
                dropped.push(item);
            }
        }
        (self.before, self.merged, self.result) = (before, merged, result);
        [self.before.uuid, self.merged.uuid, self.result.uuid] = uuids;
        self.items = items;
        self.read = project.log.len();
        Ok(dropped)
    }

    /// Writes the merge to `project` as one step of its Undo, then each choice as a change of the
    /// data holding its field.
    ///
    /// # Errors
    /// Returns [`AcceptMergeError::Moved`] when the open branch changed since, before
    /// [`MergeProposal::refresh`], and writes nothing then.
    pub fn accept(
        &self,
        project: &mut Project,
        reg: &ModuleRegistry,
    ) -> Result<Merged, AcceptMergeError> {
        if let Some(refusal) = project.write_refusal() {
            return Err(MergeBranchError::Refused(refusal).into());
        }
        if !self.is_current(project) {
            return Err(AcceptMergeError::Moved);
        }
        project.merge_branch_at(self.from, self.into, self.taken.clone())?;
        let settled = project.choose_all(reg, &self.choices);
        Ok(Merged {
            settled: settled.iter().filter(|s| s.is_ok()).count(),
        })
    }
}
