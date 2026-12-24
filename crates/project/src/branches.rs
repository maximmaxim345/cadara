//! The Branches module: the project wide branch list and the branch each user has open.

use crate::branch::BranchId;
use module::{DataSection, Module};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
        1
    }
}

/// The branches of the project other than Main, keyed by branch id. Main is implicit, named
/// "Main", until a [`BranchListArgs::RenameBranch`] names it.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchList {
    pub lines: BTreeMap<BranchId, BranchLine>,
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

/// Version 1 of the persistent args of the branch list.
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
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            BranchListArgs::AddBranch { name, .. } => format!("Create branch {name}"),
            BranchListArgs::RenameBranch { name, .. } => format!("Rename branch to {name}"),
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
        let id = self.fixed_id(None, crate::fixed::BRANCH_LIST);
        let view = self.create_view(reg)?;
        Ok(view
            .open_data_by_id::<BranchesModule>(id)
            .map(|list| list.persistent.clone()))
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
    /// user state. The open drafts stay on the branch they were made on.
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
        if name.is_empty()
            || branches
                .iter()
                .any(|b| b.name.to_lowercase() == name.to_lowercase())
        {
            return Err(CreateBranchError::Name);
        }
        let taken = self.check_taken(from, taken)?;
        let list = self.fixed_id(None, crate::fixed::BRANCH_LIST);
        let exists = self.create_view(reg)?.module_of(list).is_some();
        self.switch_branch(branch);
        self.merge_branch_in(from, branch, taken, Some(crate::FORKS_SCOPE));
        let mut changes = Vec::new();
        if !exists {
            changes.push(crate::Change::EnsureData {
                id: list,
                module: crate::fixed::BRANCHES_MODULE,
                owner: None,
                purpose: crate::fixed::BRANCH_LIST.to_string(),
            });
        }
        changes.push(crate::Change::new_transaction::<BranchesModule>(
            list,
            BranchListArgs::AddBranch {
                id: branch,
                name: name.to_string(),
                parent: from,
            },
        ));
        self.write_entry(Some(list), crate::LogPayload::Changes(changes));
        self.open_branch(branch);
        Ok(())
    }

    /// Every branch of the project, Main first, then a line without a fork, then in the order
    /// their forks were written (clock, then session), each with the user who made it: the
    /// writer of its fork.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub fn branches(
        &self,
        reg: &crate::ModuleRegistry,
    ) -> Result<Vec<Branch>, crate::ProjectViewError> {
        let list = self.branch_list(reg)?.unwrap_or_default();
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
            .collect())
    }

    /// The branch the user of this project last opened, Main when none or when the list holds
    /// no such branch.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub fn open_branch_of_user(
        &self,
        reg: &crate::ModuleRegistry,
    ) -> Result<BranchId, crate::ProjectViewError> {
        let id = self.fixed_id(None, crate::fixed::BRANCH_LIST);
        let view = self.create_view(reg)?;
        Ok(view
            .open_data_by_id::<BranchesModule>(id)
            .and_then(|list| {
                let open = list.persistent_user.branch?;
                list.persistent.lines.contains_key(&open).then_some(open)
            })
            .unwrap_or(BranchId::main()))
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
