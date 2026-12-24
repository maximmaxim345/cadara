//! A merge worked out on copies of the project before anything is written
//! (`docs/specs/branches.md` section 6), see [`MergeProposal`].

use crate::branch::BranchId;
use crate::history::LogKey;
use crate::module_data::ModuleRegistry;
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::replay::Upto;
use crate::review::{Choice, Reviewed};
use crate::rules::Rules;
use crate::user::SessionId;
use crate::{ChooseError, MergeBranchError, Project, ProjectViewError, ReviewItem, UserStateAt};
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use uuid::Uuid;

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
    before: Arc<Project>,
    source: Arc<Project>,
    /// The merge without a choice.
    merged: Merge,
    result: Arc<Project>,
    items: Vec<ReviewItem>,
    choices: Vec<Choice>,
    /// The entries of the project the open branch was read from.
    read: usize,
}

/// A merge without a choice, on a copy of the project.
#[derive(Debug)]
struct Merge {
    project: Project,
    /// What its branch has open.
    reviewed: Reviewed,
    /// The items the open branch had before it.
    earlier: Vec<ReviewItem>,
}

/// A [`Merge`] with choices.
struct Chosen {
    result: Project,
    /// The items the merge or a choice brought, those with a choice among them.
    items: Vec<ReviewItem>,
    choices: Vec<Choice>,
    dropped: Vec<(ReviewItem, ChooseError)>,
}

impl Merge {
    /// The merge with those of `choices` that have an item, under the id `uuid`, so what was
    /// built of a result before stays valid where the choices change nothing.
    fn with(
        &self,
        reg: &ModuleRegistry,
        choices: Vec<Choice>,
        uuid: Option<Uuid>,
    ) -> Result<Chosen, ProjectViewError> {
        let mut result = self.project.read_only_at(reg, None, UserStateAt::Present)?;
        result.uuid = uuid.unwrap_or(result.uuid);
        let settled = result.settle(reg, self.reviewed.clone(), choices)?;
        let open = match settled.open {
            Some(open) => open,
            None => result.review_items(reg, result.branch)?,
        };
        let mut items: Vec<ReviewItem> = settled.kept.iter().map(|(i, _)| i.clone()).collect();
        let known = |item: &ReviewItem| {
            let mut known = self.earlier.iter().chain(&items);
            known.any(|known| known.is_same_as(item))
        };
        let open: Vec<ReviewItem> = open.into_iter().filter(|item| !known(item)).collect();
        items.extend(open);
        items.sort_by_cached_key(|item| (item.data, item.target.to_string()));
        Ok(Chosen {
            result,
            items,
            choices: settled.kept,
            dropped: settled.dropped,
        })
    }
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

/// The source of the first merge into `branch` that brought each of `keys`, `None` for one no merge
/// did.
fn brought_by(rules: &Rules, branch: BranchId, keys: &[LogKey]) -> Vec<Option<BranchId>> {
    let mut brought = vec![None; keys.len()];
    for (merge, entry) in &rules.index.entries {
        let LogPayload::MergeBranch {
            from,
            into,
            taken: Some(_),
        } = &entry.payload
        else {
            continue;
        };
        if *into != branch || entry.scope == Some(crate::FORKS_SCOPE) {
            continue;
        }
        let after = rules.effective(branch, &rules.reached(&[*merge]));
        let before = rules.effective(branch, &rules.reached(&rules.index.names(entry)));
        for (source, key) in brought.iter_mut().zip(keys) {
            if source.is_none() && after.contains(key) && !before.contains(key) {
                *source = Some(*from);
            }
        }
    }
    brought
}

/// Whether every branch shows what `entry` changes alike, as the name of a branch.
fn is_project_wide(entry: &LogEntry, reg: &ModuleRegistry) -> bool {
    let wide = |change: &Change| {
        let module = change.module();
        module.is_some_and(|module| reg.hooks(module).project_wide)
    };
    matches!(&entry.payload, LogPayload::Changes(changes) if changes.iter().all(wide))
}

/// The changes `after` a merge into `into` adds to what `before` applies, and those it takes back.
fn brought(before: &Project, after: &Project, reg: &ModuleRegistry, into: BranchId) -> Vec<LogKey> {
    let entries = after.log.iter();
    let everywhere: BTreeSet<LogKey> = entries
        .filter(|entry| is_project_wide(entry, reg))
        .map(LogEntry::key)
        .collect();
    let (before, after) = (
        before.applied_changes(reg, into),
        after.applied_changes(reg, into),
    );
    let brought = before.symmetric_difference(&after);
    brought
        .filter(|key| !everywhere.contains(key))
        .copied()
        .collect()
}

impl Project {
    /// What a merge of `from` into the open branch brings, like [`MergeProposal::brings`], read
    /// from the log alone: it replays nothing.
    ///
    /// # Errors
    /// Returns an error when [`Project::merge_branch_at`] would refuse the merge.
    pub fn unmerged_changes(
        &self,
        reg: &ModuleRegistry,
        from: BranchId,
    ) -> Result<Vec<LogKey>, MergeBranchError> {
        let mut merged = Self {
            user: self.user,
            branch: self.branch,
            lamport_clock: self.lamport_clock,
            log: self.log.clone(),
            heads: self.heads.clone(),
            given_root: Some(self.root()),
            ..Self::default()
        };
        merged.merge_branch_at(from, self.branch, self.heads())?;
        Ok(brought(self, &merged, reg, self.branch))
    }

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

    /// The branch each competing change of `item` came from: the source of the merge that brought
    /// it, or the branch it was made on. Looks into a branch that was merged with the item open.
    /// `None` when no merge brought the changes together.
    #[must_use]
    pub fn branches_behind(
        &self,
        reg: &ModuleRegistry,
        item: &ReviewItem,
    ) -> Option<Vec<BranchId>> {
        let rules = Rules::new(&self.log, reg);
        let mut branch = item.branch;
        let mut visited = BTreeSet::new();
        loop {
            visited.insert(branch);
            let from = brought_by(&rules, branch, &item.keys);
            let source = (*from.first()?).filter(|_| from.iter().all(|other| *other == from[0]));
            match source {
                Some(source) if !visited.contains(&source) => branch = source,
                None if from.iter().all(Option::is_none) => return None,
                _ => return Some(from.into_iter().map(|f| f.unwrap_or(branch)).collect()),
            }
        }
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
        let (before, merged) = self.merge_apart(reg, from, &taken)?;
        let chosen = merged.with(reg, Vec::new(), None)?;
        Ok(MergeProposal {
            from,
            into: self.branch,
            taken,
            before: Arc::new(before),
            source: Arc::new(source),
            merged,
            result: Arc::new(chosen.result),
            items: chosen.items,
            choices: Vec::new(),
            read: self.log.len(),
        })
    }

    /// A copy of the open branch and the merge of `from` at `taken` into another one.
    fn merge_apart(
        &self,
        reg: &ModuleRegistry,
        from: BranchId,
        taken: &[LogKey],
    ) -> Result<(Self, Merge), ProposeMergeError> {
        let before = self.read_only_at(reg, None, UserStateAt::Present)?;
        let mut project = self.read_only_at(reg, None, UserStateAt::Present)?;
        project.merge_branch_at(from, self.branch, taken.to_vec())?;
        let merge = Merge {
            earlier: before.review_items(reg, self.branch)?,
            reviewed: project.review(reg, self.branch)?,
            project,
        };
        Ok((before, merge))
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
    pub const fn before(&self) -> &Arc<Project> {
        &self.before
    }

    /// The source as the merge takes it.
    #[must_use]
    pub const fn source(&self) -> &Arc<Project> {
        &self.source
    }

    /// The open branch after the merge and the choices made so far.
    #[must_use]
    pub const fn result(&self) -> &Arc<Project> {
        &self.result
    }

    /// The items the merge brings: what the result has open, and those with a choice as they
    /// were before it. A choice can open an item, such as the depth of an extent the merge alone
    /// has none of, and close one, whose field is gone.
    #[must_use]
    pub fn items(&self) -> &[ReviewItem] {
        &self.items
    }

    /// The value chosen for `item`.
    #[must_use]
    pub fn chosen(&self, item: &ReviewItem) -> Option<&Value> {
        let choice = self.choices.iter().find(|(i, _)| i.is_same_as(item));
        choice.map(|(_, value)| value)
    }

    /// The items without a choice, which a merge now leaves open.
    pub fn left(&self) -> impl Iterator<Item = &ReviewItem> {
        self.items.iter().filter(|item| self.chosen(item).is_none())
    }

    /// Whether the source has nothing the open branch lacks, so the merge changes nothing.
    #[must_use]
    pub fn brings_nothing(&self, reg: &ModuleRegistry) -> bool {
        self.brings(reg).is_empty()
    }

    /// The changes the merge adds to the open branch and those it takes back, as the source undid
    /// them since an earlier merge, in key order. Changes every branch shows anyway, such as the
    /// name of the source in the branch list, are none.
    #[must_use]
    pub fn brings(&self, reg: &ModuleRegistry) -> Vec<LogKey> {
        brought(&self.before, &self.merged.project, reg, self.into)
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
    /// `None`. The result and the items show it at once. Gives back the items this closed though
    /// they had a choice, which goes with them.
    ///
    /// # Errors
    /// Returns an error when the review lists no such item or the value can't be written, and
    /// leaves the proposal as it was.
    pub fn choose(
        &mut self,
        reg: &ModuleRegistry,
        item: &ReviewItem,
        value: Option<Value>,
    ) -> Result<Vec<ReviewItem>, ChooseError> {
        if !self.items.iter().any(|listed| listed.is_same_as(item)) {
            return Err(ChooseError::Stale);
        }
        let mut choices = self.choices.clone();
        let at = choices.iter().position(|(i, _)| i.is_same_as(item));
        match (at, value) {
            (Some(at), Some(value)) => choices[at].1 = value,
            (Some(at), None) => {
                choices.remove(at);
            }
            (None, Some(value)) => choices.push((item.clone(), value)),
            (None, None) => return Ok(Vec::new()),
        }
        let chosen = self.merged.with(reg, choices, Some(self.result.uuid))?;
        if let Some((_, error)) = chosen.dropped.iter().find(|(i, _)| i.is_same_as(item)) {
            return Err(*error);
        }
        Ok(self.show(chosen))
    }

    /// Shows `chosen`, giving back the items whose choice it dropped.
    fn show(&mut self, chosen: Chosen) -> Vec<ReviewItem> {
        self.result = Arc::new(chosen.result);
        self.items = chosen.items;
        self.choices = chosen.choices;
        chosen.dropped.into_iter().map(|(item, _)| item).collect()
    }

    /// Whether `project` still shows the open branch as this proposal has it. Changes on other
    /// branches, the source among them, change nothing here: the source stays as it was taken.
    /// Neither does project wide data, such as the name of a branch.
    #[must_use]
    pub fn is_current(&self, project: &Project, reg: &ModuleRegistry) -> bool {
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
            _ => into.contains(&entry.session) && !is_project_wide(entry, reg),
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
        let (mut before, mut merged) = project.merge_apart(reg, self.from, &self.taken)?;
        let choices = self.choices.clone();
        let chosen = merged.with(reg, choices, Some(self.result.uuid))?;
        before.uuid = self.before.uuid;
        merged.project.uuid = self.merged.project.uuid;
        (self.before, self.merged) = (Arc::new(before), merged);
        self.read = project.log.len();
        Ok(self.show(chosen))
    }

    /// Writes the merge to `project` as one step of its Undo, then each choice as a change of the
    /// data holding its field. The changes are those the result was made with, so nothing is
    /// replayed.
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
        if !self.is_current(project, reg) {
            return Err(AcceptMergeError::Moved);
        }
        project.merge_branch_at(self.from, self.into, self.taken.clone())?;
        for entry in &self.result.log[self.merged.project.log.len()..] {
            if matches!(entry.payload, LogPayload::Changes(_)) {
                project.write_entry(entry.scope, entry.payload.clone());
            }
        }
        Ok(Merged {
            settled: self.choices.len(),
        })
    }
}
