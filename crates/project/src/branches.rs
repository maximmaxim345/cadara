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
