//! The Branches module: the project wide branch list and the branch each user has open.

use crate::branch::BranchId;
use crate::replay::Upto;
use crate::rules::Rules;
use crate::user::UserId;
use module::{DataSection, Module};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// The module of the branch list, registered in every [`crate::ModuleRegistry`].
#[derive(Clone, Default, Debug)]
pub struct BranchesModule;

impl Module for BranchesModule {
    type PersistentData = BranchList;
    type PersistentUserData = OpenBranch;
    type SessionData = NoBranchState;
    type SharedData = NoBranchState;

    fn name() -> String {
        "Branches".to_string()
    }

    fn uuid() -> Uuid {
        crate::fixed::BRANCHES_MODULE.uuid()
    }

    fn version() -> u32 {
        2
    }
}

/// The branches of the project other than Main, keyed by branch id. Main is implicit, named
/// "Main", until a [`BranchListArgs::RenameBranch`] names it.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchList {
    pub lines: BTreeMap<BranchId, BranchLine>,
    /// The branches a [`BranchListArgs::DeleteBranch`] named, which keep their lines, so a merge
    /// can still name them. [`crate::Project::branches`] tells which of them are gone.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub deleted: BTreeSet<BranchId>,
}

/// One branch of the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchLine {
    pub name: String,
    /// The branch it started from, `None` only for a line naming Main.
    pub parent: Option<BranchId>,
}

impl BranchList {
    /// The name of `branch`, `None` for a branch without a line other than Main.
    #[must_use]
    pub fn name(&self, branch: BranchId) -> Option<&str> {
        match self.lines.get(&branch) {
            Some(line) => Some(&line.name),
            None if branch == BranchId::main() => Some("Main"),
            None => None,
        }
    }
}

/// Version 2 of the persistent args of the branch list.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BranchListArgs {
    /// Adds a line, nothing when the branch has one.
    AddBranch {
        id: BranchId,
        name: String,
        parent: BranchId,
    },
    /// Renames a branch with a line, or Main, nothing otherwise.
    RenameBranch { id: BranchId, name: String },
    /// Takes a branch or Main off the list, since version 2. Its entries stay in the log.
    DeleteBranch { id: BranchId },
}

impl DataSection for BranchList {
    type Args = BranchListArgs;

    fn apply(&mut self, args: Self::Args) {
        match args {
            BranchListArgs::AddBranch { id, name, parent } => {
                self.lines.entry(id).or_insert(BranchLine {
                    name,
                    parent: Some(parent),
                });
            }
            BranchListArgs::RenameBranch { id, name } => {
                if let Some(line) = self.lines.get_mut(&id) {
                    line.name = name;
                } else if id == BranchId::main() {
                    self.lines.insert(id, BranchLine { name, parent: None });
                }
            }
            BranchListArgs::DeleteBranch { id } => {
                self.deleted.insert(id);
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            BranchListArgs::AddBranch { name, .. } => format!("Create branch {name}"),
            BranchListArgs::RenameBranch { name, .. } => format!("Rename branch to {name}"),
            BranchListArgs::DeleteBranch { .. } => "Delete branch".to_string(),
        }
    }
}

/// The branch a user has open, `None` for Main.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenBranch {
    pub branch: Option<BranchId>,
}

/// Version 1 of the user args of the branch list.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OpenBranchArgs {
    Open(BranchId),
}

impl DataSection for OpenBranch {
    type Args = OpenBranchArgs;

    fn apply(&mut self, args: Self::Args) {
        let OpenBranchArgs::Open(branch) = args;
        self.branch = (branch != BranchId::main()).then_some(branch);
    }

    fn undo_history_name(_args: &Self::Args) -> String {
        "Switch branch".to_string()
    }
}

/// A branch as [`crate::Project::branches`] lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub id: BranchId,
    pub name: String,
    /// The branch it started from, `None` for Main.
    pub parent: Option<BranchId>,
    /// The user who made it, `None` for Main and for a line without its fork.
    pub author: Option<crate::UserId>,
    /// The display name that user's session recorded.
    pub author_name: Option<String>,
}

/// Error of [`crate::Project::create_branch_at`].
#[derive(Debug, thiserror::Error)]
pub enum CreateBranchError {
    #[error("Enter a name no other branch of this project has.")]
    Name,
    #[error("A branch with this id exists already.")]
    Exists,
    #[error(transparent)]
    Taken(#[from] crate::TakenError),
    #[error(transparent)]
    Refused(#[from] crate::WriteRefusal),
    #[error(transparent)]
    View(#[from] crate::ProjectViewError),
}

/// Error of [`crate::Project::rename_branch`].
#[derive(Debug, thiserror::Error)]
pub enum RenameBranchError {
    #[error("Enter a name no other branch of this project has.")]
    Name,
    #[error("This branch does not exist.")]
    Missing,
    #[error(transparent)]
    Refused(#[from] crate::WriteRefusal),
    #[error(transparent)]
    View(#[from] crate::ProjectViewError),
}

/// Error of [`crate::Project::delete_branch`].
#[derive(Debug, thiserror::Error)]
pub enum DeleteBranchError {
    #[error("The open branch can not be deleted. Switch to another branch first.")]
    Open,
    #[error("This branch does not exist.")]
    Missing,
    #[error(transparent)]
    Refused(#[from] crate::WriteRefusal),
    #[error(transparent)]
    View(#[from] crate::ProjectViewError),
}

/// Whether `name` is empty or a branch of `branches` other than `own` has it, ignoring case.
fn name_refused(branches: &[Branch], name: &str, own: Option<BranchId>) -> bool {
    let lower = name.to_lowercase();
    name.is_empty()
        || branches
            .iter()
            .any(|b| Some(b.id) != own && b.name.to_lowercase() == lower)
}

/// The session and shared data of the branch list, which hold nothing.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoBranchState;

impl DataSection for NoBranchState {
    type Args = ();

    fn apply(&mut self, (): Self::Args) {}

    fn undo_history_name((): &Self::Args) -> String {
        String::new()
    }
}

impl crate::Project {
    /// The branch list of this project, `None` before a branch was created.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub fn branch_list(
        &self,
        reg: &crate::ModuleRegistry,
    ) -> Result<Option<BranchList>, crate::ProjectViewError> {
        Ok(self.branch_list_in(&self.create_view(reg)?))
    }

    /// The branch list as `view`, one of this project, holds it.
    #[must_use]
    pub fn branch_list_in(&self, view: &crate::ProjectView) -> Option<BranchList> {
        let id = self.fixed_id(None, crate::fixed::BRANCH_LIST);
        view.open_data_by_id::<BranchesModule>(id)
            .map(|list| list.persistent.clone())
    }

    /// Whether a new branch, or the branch `own`, can take `name`: it isn't empty and no other
    /// branch has it, ignoring case.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub fn branch_name_free(
        &self,
        name: &str,
        own: Option<BranchId>,
        reg: &crate::ModuleRegistry,
    ) -> Result<bool, crate::ProjectViewError> {
        Ok(!name_refused(&self.branches(reg)?, name.trim(), own))
    }

    /// Creates `branch` named `name` from the open branch at its newest point and opens it
    /// (`docs/specs/branches.md` section 4), as [`crate::Project::create_branch_at`] does.
    ///
    /// # Errors
    /// Returns [`CreateBranchError`] as [`crate::Project::create_branch_at`] does.
    pub fn create_branch(
        &mut self,
        branch: BranchId,
        name: &str,
        reg: &crate::ModuleRegistry,
    ) -> Result<(), CreateBranchError> {
        let taken = self.heads();
        self.create_branch_at(branch, name, self.current_branch(), taken, reg)
    }

    /// Creates `branch` named `name` from `from` at the history `taken` and opens it
    /// (`docs/specs/branches.md` section 4): the first entry of the branch's session after its
    /// start is the fork, an import of `from` at `taken`, in the forks scope no tab undoes.
    /// Then the branch's line in the branch list, in the list's scope, and the open branch in
    /// user state, after what this user's state on `from` got since `taken`, so the branch shows
    /// what `from` shows now. The open drafts stay on the branch they were made on.
    ///
    /// # Errors
    /// Returns [`CreateBranchError`] when the name is empty or another branch has it ignoring
    /// case, the branch exists, `taken` names an entry this project does not hold or `from`
    /// does not exist at `taken`, the project takes no change now, or a module the log uses is
    /// not registered.
    pub fn create_branch_at(
        &mut self,
        branch: BranchId,
        name: &str,
        from: BranchId,
        taken: Vec<crate::LogKey>,
        reg: &crate::ModuleRegistry,
    ) -> Result<(), CreateBranchError> {
        if let Some(refusal) = self.write_refusal_on(branch) {
            return Err(refusal.into());
        }
        let name = name.trim();
        let branches = self.branches(reg)?;
        if branches.iter().any(|b| b.id == branch) {
            return Err(CreateBranchError::Exists);
        }
        if name_refused(&branches, name, None) {
            return Err(CreateBranchError::Name);
        }
        let taken = self.check_taken(from, taken)?;
        let exists = self.has_branch_list(reg)?;
        let user_state = self.user_state_since(from, &taken, reg);
        self.switch_branch(branch);
        self.merge_branch_in(from, branch, taken, Some(crate::FORKS_SCOPE));
        self.write_list(
            exists,
            BranchListArgs::AddBranch {
                id: branch,
                name: name.to_string(),
                parent: from,
            },
        );
        if self.keeps_private() {
            for change in user_state {
                self.keep_private_on(Some(branch), change);
            }
        } else if !user_state.is_empty() {
            self.write_entry(None, crate::LogPayload::UserState(user_state));
        }
        self.open_branch(branch);
        Ok(())
    }

    /// The user transactions that bring this user's state of a fork of `from` at `taken` to the
    /// one `from` shows now, in the order a view applies them: those written as the `local` user,
    /// this user's and those kept beside the log. The branch a user has open is no part of it.
    fn user_state_since(
        &self,
        from: BranchId,
        taken: &[crate::LogKey],
        reg: &crate::ModuleRegistry,
    ) -> Vec<crate::Change> {
        let rules = Rules::new(&self.log, reg);
        let written = |history: &_| {
            let effective = rules.effective(from, history);
            let by = |user| {
                let keys = effective.iter().filter(|key| {
                    matches!(rules.entry(key).payload, crate::LogPayload::UserState(_))
                        && rules.user_of(key.session) == Some(user)
                });
                keys.copied().collect::<Vec<_>>()
            };
            let mut keys = by(UserId::local());
            if self.user != UserId::local() {
                keys.extend(by(self.user));
            }
            keys
        };
        let now = written(&rules.up_to(Upto::Tip));
        let held = written(&rules.reached(taken));
        // The fork replays what it holds first, so everything from the first entry it lacks on
        // comes again.
        let alike = now.iter().zip(&held).take_while(|(a, b)| a == b).count();
        let since = now[alike..].iter().flat_map(|key| {
            let crate::LogPayload::UserState(changes) = &rules.entry(key).payload else {
                unreachable!("only user state was kept above");
            };
            changes
        });
        let beside = self.private.changes.iter();
        let beside = beside.filter(|private| private.branch == Some(from));
        since
            .chain(beside.map(|private| &private.change))
            .filter(|change| {
                let module = change.module();
                module.is_some_and(|module| !reg.hooks(module).project_wide)
            })
            .cloned()
            .collect()
    }

    fn has_branch_list(
        &self,
        reg: &crate::ModuleRegistry,
    ) -> Result<bool, crate::ProjectViewError> {
        let list = self.fixed_id(None, crate::fixed::BRANCH_LIST);
        Ok(self.create_view(reg)?.module_of(list).is_some())
    }

    /// Writes a change of the branch list in its scope, creating the list unless it `exists`.
    fn write_list(&mut self, exists: bool, args: BranchListArgs) {
        let list = self.fixed_id(None, crate::fixed::BRANCH_LIST);
        let mut changes = Vec::new();
        if !exists {
            changes.push(crate::Change::EnsureData {
                id: list,
                module: crate::fixed::BRANCHES_MODULE,
                owner: None,
                purpose: crate::fixed::BRANCH_LIST.to_string(),
            });
        }
        changes.push(crate::Change::new_transaction::<BranchesModule>(list, args));
        self.write_entry(Some(list), crate::LogPayload::Changes(changes));
    }

    /// Names `branch` `name`, nothing when it has that name. No Undo takes it back.
    ///
    /// # Errors
    /// Returns [`RenameBranchError`] when the name is empty or another branch has it ignoring
    /// case, the list lacks `branch`, the project takes no change now, or a module the log uses
    /// is not registered.
    pub fn rename_branch(
        &mut self,
        branch: BranchId,
        name: &str,
        reg: &crate::ModuleRegistry,
    ) -> Result<(), RenameBranchError> {
        if let Some(refusal) = self.write_refusal() {
            return Err(refusal.into());
        }
        let name = name.trim();
        let branches = self.branches(reg)?;
        let Some(own) = branches.iter().find(|b| b.id == branch) else {
            return Err(RenameBranchError::Missing);
        };
        if name_refused(&branches, name, Some(branch)) {
            return Err(RenameBranchError::Name);
        }
        if own.name != name {
            let exists = self.has_branch_list(reg)?;
            let name = name.to_string();
            self.write_list(exists, BranchListArgs::RenameBranch { id: branch, name });
        }
        Ok(())
    }

    /// Takes `branch` off the list and drops its parked drafts and session here. Its entries
    /// stay in the log, since other branches may hold them, and a change made on it without
    /// knowing of this brings it back ([`crate::Project::branches`]). No Undo takes it back.
    ///
    /// # Errors
    /// Returns [`DeleteBranchError`] when `branch` is the open one, the list lacks it, the
    /// project takes no change now, or a module the log uses is not registered.
    pub fn delete_branch(
        &mut self,
        branch: BranchId,
        reg: &crate::ModuleRegistry,
    ) -> Result<(), DeleteBranchError> {
        if let Some(refusal) = self.write_refusal() {
            return Err(refusal.into());
        }
        if branch == self.current_branch() {
            return Err(DeleteBranchError::Open);
        }
        if !self.branches(reg)?.iter().any(|b| b.id == branch) {
            return Err(DeleteBranchError::Missing);
        }
        let exists = self.has_branch_list(reg)?;
        self.write_list(exists, BranchListArgs::DeleteBranch { id: branch });
        self.keep_parked(|kept| kept != branch);
        Ok(())
    }

    /// Drops the drafts and sessions parked on the branches `keep` refuses, after they were
    /// deleted.
    pub fn keep_parked(&mut self, keep: impl Fn(BranchId) -> bool) {
        self.parked.retain(|branch, _| keep(*branch));
        self.parked_data.retain(|branch, _| keep(*branch));
    }

    /// Brings `branch` back on the list after another window or peer deleted it, by a change
    /// made on it that knows of the deletion. Nothing while the list holds it. The open branch
    /// stays open. Returns its name, with the next free number behind it when another branch took
    /// the name since.
    ///
    /// # Errors
    /// Returns [`RenameBranchError`] when the project takes no change now or a module the log
    /// uses is not registered.
    pub fn keep_branch(
        &mut self,
        branch: BranchId,
        reg: &crate::ModuleRegistry,
    ) -> Result<String, RenameBranchError> {
        if let Some(refusal) = self.write_refusal() {
            return Err(refusal.into());
        }
        let branches = self.branches(reg)?;
        if let Some(listed) = branches.iter().find(|b| b.id == branch) {
            return Ok(listed.name.clone());
        }
        let list = self.branch_list(reg)?.unwrap_or_default();
        let known = list.name(branch).ok_or(RenameBranchError::Missing)?;
        let mut name = known.to_string();
        let mut number = 1;
        while name_refused(&branches, &name, None) {
            number += 1;
            name = format!("{known} {number}");
        }
        let open = self.current_branch();
        // Only a change in a session of the branch itself brings it back.
        self.switch_branch(branch);
        self.write_list(
            true,
            BranchListArgs::RenameBranch {
                id: branch,
                name: name.clone(),
            },
        );
        self.switch_branch(open);
        Ok(name)
    }

    /// The heads of the history a view at `point` holds: every entry up to it in key order,
    /// whatever its branch. A fork at them shows what the view showed, and an entry that arrives
    /// later with a lower key stays out of it.
    #[must_use]
    pub fn heads_at(&self, point: crate::LogKey) -> Vec<crate::LogKey> {
        let upto: Vec<crate::LogEntry> = self
            .log
            .iter()
            .filter(|entry| entry.key() <= point)
            .cloned()
            .collect();
        crate::graph::heads(&upto).into_iter().collect()
    }

    /// Those of `deleted` that are gone: some deletion of the branch had every change made on it
    /// in its writer's history. A change made apart from the deletion or after it keeps the
    /// branch, so nobody's work leaves the list unseen. A deletion is a change on the branch its
    /// writer had open, so the list never empties.
    fn gone(&self, deleted: &BTreeSet<BranchId>) -> BTreeSet<BranchId> {
        if deleted.is_empty() {
            return BTreeSet::new();
        }
        let index = crate::graph::Index::new(&self.log);
        let mut branch_of = std::collections::HashMap::new();
        for (key, entry) in &index.entries {
            if let crate::LogPayload::NewSession { branch, .. } = entry.payload() {
                branch_of.entry(key.session).or_insert(*branch);
            }
        }
        let mut last: BTreeMap<BranchId, Vec<crate::LogKey>> = BTreeMap::new();
        let mut deletions: Vec<(BranchId, crate::LogKey)> = Vec::new();
        for (key, entry) in &index.entries {
            let (crate::LogPayload::Changes(_)
            | crate::LogPayload::Undo
            | crate::LogPayload::Redo
            | crate::LogPayload::MergeBranch { .. }) = entry.payload()
            else {
                continue;
            };
            if let Some(branch) = branch_of.get(&key.session) {
                last.entry(*branch).or_default().push(*key);
            }
            if let crate::LogPayload::Changes(changes) = entry.payload() {
                deletions.extend(changes.iter().filter_map(|change| {
                    let crate::Change::Transaction { args, .. } = change else {
                        return None;
                    };
                    match &args.downcast_ref::<BranchesModule>()?.0 {
                        BranchListArgs::DeleteBranch { id } => Some((*id, *key)),
                        _ => None,
                    }
                }));
            }
        }
        deletions
            .into_iter()
            .filter(|(branch, _)| deleted.contains(branch))
            .filter(|(branch, key)| {
                let had = index.reached(&index.names(index.entries[key]));
                last.get(branch)
                    .is_none_or(|changes| changes.iter().all(|change| had.contains(change)))
            })
            .map(|(branch, _)| branch)
            .collect()
    }

    /// Every branch of the project but the deleted ones, Main first, then a line without a fork,
    /// then in the order their forks were written (clock, then session), each with the user who
    /// made it: the writer of its fork.
    ///
    /// A deleted branch lists again once a change was made on it that its deletion did not know.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub fn branches(
        &self,
        reg: &crate::ModuleRegistry,
    ) -> Result<Vec<Branch>, crate::ProjectViewError> {
        let list = self.branch_list(reg)?.unwrap_or_default();
        let gone = self.gone(&list.deleted);
        let mut starts = std::collections::HashMap::new();
        let mut forks = std::collections::HashMap::new();
        for entry in &self.log {
            match entry.payload() {
                crate::LogPayload::NewSession { user, name, .. } => {
                    starts
                        .entry(entry.key().session)
                        .or_insert_with(|| (*user, name.clone()));
                }
                crate::LogPayload::MergeBranch {
                    into,
                    taken: Some(_),
                    ..
                } if entry.scope() == Some(crate::FORKS_SCOPE) => {
                    forks.entry(*into).or_insert_with(|| entry.key());
                }
                _ => {}
            }
        }
        let main = Branch {
            id: BranchId::main(),
            name: list.name(BranchId::main()).unwrap_or("Main").to_string(),
            parent: None,
            author: None,
            author_name: None,
        };
        let mut others: Vec<(Option<crate::LogKey>, Branch)> = list
            .lines
            .iter()
            .filter(|(id, _)| **id != BranchId::main())
            .map(|(id, line)| {
                let fork = forks.get(id).copied();
                let (author, author_name) = fork
                    .and_then(|key| starts.get(&key.session).cloned())
                    .map_or((None, None), |(user, name)| (Some(user), name));
                let branch = Branch {
                    id: *id,
                    name: line.name.clone(),
                    parent: line.parent,
                    author,
                    author_name,
                };
                (fork, branch)
            })
            .collect();
        others.sort_by_key(|(fork, branch)| (*fork, branch.id));
        Ok(std::iter::once(main)
            .chain(others.into_iter().map(|(_, b)| b))
            .filter(|b| !gone.contains(&b.id))
            .collect())
    }

    /// The branch the user of this project last opened, the first of the list when none or when
    /// the list holds no such branch.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub fn open_branch_of_user(
        &self,
        reg: &crate::ModuleRegistry,
    ) -> Result<BranchId, crate::ProjectViewError> {
        let id = self.fixed_id(None, crate::fixed::BRANCH_LIST);
        let view = self.create_view(reg)?;
        let Some(list) = view.open_data_by_id::<BranchesModule>(id) else {
            return Ok(BranchId::main());
        };
        let open = list.persistent_user.branch.unwrap_or(BranchId::main());
        let branches = self.branches(reg)?;
        Ok(branches
            .iter()
            .find(|b| b.id == open)
            .or_else(|| branches.first())
            .map_or(BranchId::main(), |b| b.id))
    }

    /// Opens `branch` as [`crate::Project::switch_branch`] does and records it as the branch this
    /// user has open, beside the log while the project takes no change or user state is held.
    pub fn open_branch(&mut self, branch: BranchId) {
        self.switch_branch(branch);
        let list = self.fixed_id(None, crate::fixed::BRANCH_LIST);
        let open = crate::Change::new_user_transaction::<BranchesModule>(
            list,
            OpenBranchArgs::Open(branch),
        );
        if self.keeps_private() {
            self.keep_private_on(None, open);
        } else {
            self.write_entry(None, crate::LogPayload::UserState(vec![open]));
        }
    }
}
