//! What this project may write into its log, and what a viewer of a live session keeps to
//! themselves (`docs/specs/sessions.md` section 3).
//!
//! A viewer's camera, sections and hidden parts are no entries of the log: an entry written
//! later names every entry its writer holds, so one entry the host never takes would keep
//! everything the viewer writes after a promotion out of the shared project.

use crate::admission::{Grant, SessionKey};
use crate::data::DataId;
use crate::fixed::{fixed_id, MATERIALS_MODULE, MATERIAL_LIBRARY};
use crate::module_data::{ErasedData, ModuleRegistry};
use crate::oplog::{Change, LogPayload};
use crate::receive::MAX_CLOCK;
use crate::user::{SessionId, UserId};
use crate::{BranchId, Project, ProjectViewError};
use log::error;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// What a project may write into the log it shares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Access {
    /// Everything: a project of this install, or a guest's while the host lets them edit the
    /// shared branches.
    #[default]
    Edit,
    /// Nothing. User state is kept beside the log and only shows in the views of this project.
    View,
    /// Only this branch and nothing that belongs to the project as a whole, such as the names of
    /// branches and the material library. On the others user state is kept as for
    /// [`Access::View`].
    OwnBranch(BranchId),
}

/// Why a project takes no change now.
#[derive(thiserror::Error, Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteRefusal {
    #[error("You have view only access to this project.")]
    ViewOnly,
    #[error("You can only edit your own branch in this project.")]
    OtherBranch,
    #[error("Only someone who can edit every branch can change what all branches share.")]
    SharedByBranches,
    #[error("The history of this project is full, so it can't take another change. Save a copy of the project to go on working.")]
    ClocksUsedUp,
    /// The names in the change nest deeper than [`MAX_NESTED`](crate::deep::MAX_NESTED).
    #[error("This part is built on its own faces too many times in a row. Start from a plane or an earlier face instead.")]
    NestedTooDeep,
}

/// Clocks kept free below [`MAX_CLOCK`], more than one action writes entries.
const CLOCK_ROOM: u64 = 16;

/// User state kept beside the log.
#[derive(Clone, Debug, Default)]
pub struct Private {
    /// Moves with every change to the other fields.
    pub mark: u64,
    pub access: Access,
    /// What a guest makes the ids of its sessions from, given by the host.
    pub key: Option<SessionKey>,
    pub changes: Vec<PrivateChange>,
    /// Whether user state made now stays beside the log whatever the access.
    pub held: bool,
    /// What the file beside the log held for a user other than the one this project writes as while
    /// user state is held, since they may turn out to be the user of this install.
    pub stored: Option<(UserId, Vec<PrivateChange>)>,
    /// How many of `changes` a read only copy was made with.
    pub copied: usize,
    /// Whether [`Access::OwnBranch`] takes the material library of its branch in, see
    /// [`Project::allow_material_library`].
    pub material_library: bool,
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
    /// What this project may write into its log.
    #[must_use]
    pub const fn access(&self) -> Access {
        self.private.access
    }

    /// Lets this project write into its log or stops it, as the host raises or lowers a guest.
    ///
    /// Its sessions end either way, so what it writes from now on starts a session of its own
    /// and names only entries of the log, which a viewer never adds to. The user state kept
    /// while viewing still shows, and the first session a raised guest starts on a branch
    /// writes that branch's anew.
    pub fn set_access(&mut self, access: Access) {
        if access != self.private.access {
            self.reset_session();
            self.private.access = access;
            self.private.material_library = false;
            self.private.mark += 1;
        }
    }

    /// Lets this project, which may only write its own branch, also write the material library of
    /// that branch. Nothing else [`Access::OwnBranch`] refuses gets allowed, and a project with
    /// another access is left as it is.
    ///
    /// It is for the working copy of an assistant, which the app hands out to edit one branch.
    /// It ends with the next change of the access. No file, no copy of this project and no
    /// [`Grant`] holds it, so a host still refuses its guests the library.
    pub const fn allow_material_library(&mut self) {
        self.private.material_library = matches!(self.private.access, Access::OwnBranch(_));
    }

    /// Whether this project may write the material library, on a branch it may write at all.
    #[must_use]
    pub const fn writes_material_library(&self) -> bool {
        match self.private.access {
            Access::Edit => true,
            Access::View => false,
            Access::OwnBranch(_) => self.private.material_library,
        }
    }

    /// Whether this project, which may only write its own branch, refuses `change` as one of
    /// data the branches share.
    pub(crate) fn refuses_shared(&self, change: &Change, reg: &ModuleRegistry) -> bool {
        if !self.private.material_library {
            return self.writes_shared([change], reg);
        }
        // The id and the module both have to be those of the library.
        let library = fixed_id(self.indexed_root(), None, MATERIAL_LIBRARY);
        let is_library = match change {
            Change::EnsureData {
                id,
                module,
                owner,
                purpose,
            } => {
                *id == library
                    && *module == MATERIALS_MODULE
                    && owner.is_none()
                    && purpose == MATERIAL_LIBRARY
            }
            Change::Transaction { id, args } => *id == library && args.module == MATERIALS_MODULE,
            _ => false,
        };
        !is_library
            && (change.module() == Some(MATERIALS_MODULE) || self.writes_shared([change], reg))
    }

    /// Takes what the host lets this guest write and the key its session ids are made from, so
    /// the host knows them as this guest's. Like [`Project::set_access`] it ends the sessions when
    /// something changed.
    pub fn set_grant(&mut self, grant: Grant) {
        self.set_access(grant.access);
        if self.private.key != Some(grant.key) {
            self.reset_session();
            self.private.key = Some(grant.key);
            self.private.mark += 1;
        }
    }

    /// Why this project takes no change on the open branch now, `None` when it does.
    #[must_use]
    pub fn write_refusal(&self) -> Option<WriteRefusal> {
        self.write_refusal_on(self.branch)
    }

    /// Why this project takes no change on `branch` now, `None` when it does.
    #[must_use]
    pub fn write_refusal_on(&self, branch: BranchId) -> Option<WriteRefusal> {
        match self.private.access {
            Access::View => Some(WriteRefusal::ViewOnly),
            Access::OwnBranch(own) if own != branch => Some(WriteRefusal::OtherBranch),
            Access::OwnBranch(_) | Access::Edit => {
                (self.lamport_clock > MAX_CLOCK - CLOCK_ROOM).then_some(WriteRefusal::ClocksUsedUp)
            }
        }
    }

    /// Keeps user state made from now on beside the log while `held`, as before the user of this
    /// install is stored for the next start. Views of this project show it. Afterwards what was
    /// kept for the open branch is written, and what was kept for another with the next entry
    /// written on it, so it is lost when that branch is not opened again before closing.
    pub fn hold_user_state(&mut self, held: bool) {
        if held != self.private.held {
            self.private.held = held;
            self.private.mark += 1;
        }
        if !held {
            self.private.stored = None;
        }
        let open = self.branch;
        if !self.keeps_private() && self.private.changes.iter().any(|p| p.shows_on(open)) {
            let session = self.ensure_session();
            self.write_private(session);
        }
    }

    /// Hands the user state kept beside the log over to `user`, whom this project writes as from
    /// now on: what is held becomes theirs, on top of what the file beside the log held for them.
    pub(crate) fn take_private_of(&mut self, user: UserId) {
        if !self.private.held {
            self.private.changes.clear();
        }
        if let Some((_, stored)) = self.private.stored.take_if(|(of, _)| *of == user) {
            self.private.changes.splice(0..0, stored);
        }
        self.private.mark += 1;
    }

    /// Whether user state made now waits until [`Project::hold_user_state`] lets go of it.
    #[must_use]
    pub const fn user_state_held(&self) -> bool {
        self.private.held
    }

    /// Whether user state waits beside the log to be written once it is no longer held.
    #[must_use]
    pub const fn holds_user_state(&self) -> bool {
        self.private.held && !self.private.changes.is_empty()
    }

    /// Whether user state made now stays beside the log, as all of a read only copy's does.
    pub(crate) fn keeps_private(&self) -> bool {
        self.copy_of.is_some() || self.private.held || self.write_refusal().is_some()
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
        self.private.mark += 1;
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
        self.private.mark += 1;
        if !due.is_empty() {
            let due = due.into_iter().map(|private| private.change).collect();
            let entry = self.new_entry(session, None, LogPayload::UserState(due));
            self.expose(entry);
        }
    }

    /// Writes all user state kept beside the log, each branch's in a session of its own, or none
    /// while it is held.
    pub(crate) fn write_all_private(&mut self) {
        let open = self.branch;
        let held = self.private.held;
        while let Some(private) = self.private.changes.first().filter(|_| !held) {
            self.resume_branch(private.branch.unwrap_or(open));
            let session = self.ensure_session();
            self.write_private(session);
        }
        self.resume_branch(open);
        self.reset_session();
    }

    /// Applies the user state kept beside the log to the `data` a view of `branch` shows.
    pub(crate) fn apply_private(
        &self,
        reg: &ModuleRegistry,
        branch: BranchId,
        data: &mut HashMap<DataId, Arc<ErasedData>>,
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
                if let Err(err) = (entry.apply_user_data_transaction)(Arc::make_mut(d), args) {
                    error!("Failed to apply the user state kept beside the log: {err}");
                }
            }
        }
        Ok(())
    }
}
