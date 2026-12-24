//! User state kept beside the log, which only the views of this project show.
//!
//! An entry written later names every entry its writer holds, so user state that may never be
//! shared or read again must not become one.

use crate::data::DataId;
use crate::module_data::{ErasedData, ModuleRegistry};
use crate::oplog::{Change, LogPayload};
use crate::user::SessionId;
use crate::{BranchId, Project, ProjectViewError};
use log::error;
use std::collections::HashMap;

/// User state kept beside the log.
#[derive(Clone, Debug, Default)]
pub struct Private {
    pub changes: Vec<PrivateChange>,
    /// Whether user state made now stays beside the log.
    pub held: bool,
    /// How many of `changes` a read only copy was made with.
    pub copied: usize,
}

/// A user transaction on the branch it was made on, `None` for project wide data, which every
/// branch shows.
#[derive(Clone, Debug)]
pub struct PrivateChange {
    pub branch: Option<BranchId>,
    pub change: Change,
}

impl PrivateChange {
    fn shows_on(&self, branch: BranchId) -> bool {
        self.branch.is_none_or(|b| b == branch)
    }
}

impl Project {
    /// Keeps user state made from now on beside the log while `held`, as before the user of this
    /// install is stored for the next start. Views of this project show it. Afterwards what was
    /// kept for the open branch is written, and what was kept for another with the next entry
    /// written on it, so it is lost when that branch is not opened again before closing.
    pub fn hold_user_state(&mut self, held: bool) {
        self.private.held = held;
        let open = self.branch;
        if !held && self.private.changes.iter().any(|p| p.shows_on(open)) {
            self.ensure_session();
        }
    }

    /// Whether user state waits beside the log to be written once it is no longer held.
    #[must_use]
    pub const fn holds_user_state(&self) -> bool {
        self.private.held && !self.private.changes.is_empty()
    }

    /// Whether user state made now stays beside the log.
    pub(crate) const fn keeps_private(&self) -> bool {
        self.private.held
    }

    /// Keeps the user transactions `changes`, made on the open branch, beside the log.
    pub(crate) fn keep_private(&mut self, changes: Vec<Change>, reg: &ModuleRegistry) {
        let open = self.branch;
        for change in changes {
            let project_wide = matches!(&change, Change::UserTransaction { args, .. }
                if reg.hooks(args.module).project_wide);
            self.keep_private_on((!project_wide).then_some(open), change);
        }
    }

    /// Keeps the user transaction `change` beside the log, for `branch` or every branch.
    pub(crate) fn keep_private_on(&mut self, branch: Option<BranchId>, change: Change) {
        self.private.changes.push(PrivateChange { branch, change });
    }

    /// Writes the user state kept beside the log that shows on the open branch as one entry of
    /// `session`, the open one, when there is any and it is no longer held.
    pub(crate) fn write_private(&mut self, session: SessionId) {
        if self.private.held || self.private.changes.is_empty() {
            return;
        }
        let open = self.branch;
        let (due, kept) = std::mem::take(&mut self.private.changes)
            .into_iter()
            .partition::<Vec<_>, _>(|private| private.shows_on(open));
        self.private.changes = kept;
        if !due.is_empty() {
            let due = due.into_iter().map(|private| private.change).collect();
            let entry = self.new_entry(session, None, LogPayload::UserState(due));
            self.expose(entry);
        }
    }

    /// Applies the user state kept beside the log to the `data` a view of `branch` shows.
    pub(crate) fn apply_private(
        &self,
        reg: &ModuleRegistry,
        branch: BranchId,
        data: &mut HashMap<DataId, ErasedData>,
    ) -> Result<(), ProjectViewError> {
        let shown = self.private.changes.iter().filter(|p| p.shows_on(branch));
        for private in shown {
            let Change::UserTransaction { id, args } = &private.change else {
                continue;
            };
            let entry = reg
                .0
                .get(&args.module)
                .ok_or(ProjectViewError::UnknownModule(args.module))?;
            if let Some(d) = data.get_mut(id).filter(|d| d.module == args.module) {
                if let Err(err) = (entry.apply_user_data_transaction)(d, args) {
                    error!("Failed to apply the user state kept beside the log: {err}");
                }
            }
        }
        Ok(())
    }
}
