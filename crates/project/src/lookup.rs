//! What judging an entry looks up in the log and among the entries waiting aside, so no entry
//! makes the host of a session read all of them.

use crate::fixed::{fixed_id, PROJECT_PURPOSES};
use crate::history::LogKey;
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::receive::changes;
use crate::rules::target;
use crate::user::{SessionId, UserId};
use crate::{Access, BranchId, DataId, ModuleId, ModuleRegistry, Project, WriteRefusal};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// What the first [`Project::indexed`] entries of the log hold, and the entries put aside. One of
/// those can be gone since, so a key found here still has to be looked for.
#[derive(Clone, Debug, Default)]
pub struct Lookup {
    /// The start of each session, that with the lowest key.
    starts: HashMap<SessionId, LogKey>,
    /// An entry that writes into each branch, the first noted that is still there, its fork.
    branches: HashMap<BranchId, LogKey>,
    /// The data created, with the module it was created as.
    data: HashSet<(DataId, ModuleId)>,
    /// What the changes of each session wrote in each scope, for an undo or redo there.
    written: HashMap<(SessionId, Option<DataId>), HashSet<Written>>,
    /// The root the log records, with the lowest entry that does.
    root: Option<(LogKey, Uuid)>,
}

/// The data a change writes and the module it claims for it.
type Written = (Option<DataId>, Option<ModuleId>);

fn written(change: &Change) -> Vec<Written> {
    match change {
        Change::UserTransaction { .. } => Vec::new(),
        Change::DuplicateDocument { data, .. } => {
            data.iter().map(|(_, copy)| (Some(*copy), None)).collect()
        }
        change => match (target(change), change.module()) {
            (None, None) => Vec::new(),
            written => vec![written],
        },
    }
}

impl Lookup {
    /// Notes an entry of the log. `there` tells whether the project still holds the one at a key.
    pub fn note(&mut self, entry: &LogEntry, there: impl Fn(&LogKey) -> bool) {
        self.note_aside(entry, there);
        if let LogPayload::NewSession {
            root: Some(root), ..
        } = &entry.payload
        {
            let root = (entry.key(), *root);
            let lowest = self.root.filter(|(key, _)| *key <= root.0);
            self.root = lowest.or(Some(root));
        }
    }

    /// Notes an entry that waits aside.
    pub fn note_aside(&mut self, entry: &LogEntry, there: impl Fn(&LogKey) -> bool) {
        let key = entry.key();
        match &entry.payload {
            LogPayload::NewSession { .. } => {
                let start = self.starts.entry(entry.session).or_insert(key);
                *start = key.min(*start);
            }
            LogPayload::MergeBranch { into, .. } => {
                let fork = self.branches.entry(*into).or_insert(key);
                if !there(fork) {
                    *fork = key;
                }
            }
            LogPayload::Changes(changes) => {
                let scope = (entry.session, entry.scope);
                let all = self.written.entry(scope).or_default();
                all.extend(changes.iter().flat_map(written));
            }
            _ => {}
        }
        for change in changes(entry) {
            if let Change::CreateData { id, module, .. } | Change::EnsureData { id, module, .. } =
                change
            {
                self.data.insert((*id, *module));
            }
        }
    }
}

impl Project {
    /// The user `session` belongs to, `None` for a session the log doesn't start.
    #[must_use]
    pub fn user_of(&self, session: SessionId) -> Option<UserId> {
        self.session_start(session).map(|(_, user, _)| user)
    }

    /// The branch `session` writes on, `None` for a session the log doesn't start.
    #[must_use]
    pub fn branch_of(&self, session: SessionId) -> Option<BranchId> {
        self.session_start(session).map(|(.., branch)| branch)
    }

    /// The entry at `key` in the log, as far as it is indexed, or waiting aside.
    pub(crate) fn entry_at(&self, key: &LogKey) -> Option<&LogEntry> {
        let logged = self.positions.get(key).map(|&at| &self.log[at]);
        logged.or_else(|| Some(&self.received.aside.get(key)?.entry))
    }

    /// The start of `session` with its user and branch, in the log as far as that is indexed, or
    /// waiting aside.
    pub(crate) fn session_start(&self, session: SessionId) -> Option<(LogKey, UserId, BranchId)> {
        let key = *self.lookup.starts.get(&session)?;
        match &self.entry_at(&key)?.payload {
            LogPayload::NewSession { user, branch, .. } => Some((key, *user, *branch)),
            _ => None,
        }
    }

    /// Whether `branch` is there without the entry at `fork`. Main always is.
    pub(crate) fn has_branch(&self, branch: BranchId, fork: &LogKey) -> bool {
        let there = self.lookup.branches.get(&branch);
        branch == BranchId::main()
            || there.is_some_and(|key| key != fork && self.entry_at(key).is_some())
    }

    /// [`Project::root`] as far as the log is indexed.
    pub(crate) fn indexed_root(&self) -> Uuid {
        let recorded = self.lookup.root.map(|(_, root)| root);
        recorded.unwrap_or_else(|| self.unrecorded_root())
    }

    /// Whether one of `written` writes data that belongs to the project as a whole: what every
    /// branch shows alike, such as the branch list, or the material library, of which each branch
    /// holds its own content.
    ///
    /// Replay tells it by the id, whatever module a change claims, so this does too. The fixed ids
    /// of such data count before it is there, or something else could take its place.
    pub(crate) fn writes_shared<'a>(
        &self,
        changes: impl IntoIterator<Item = &'a Change>,
        reg: &ModuleRegistry,
    ) -> bool {
        self.any_shared(changes.into_iter().flat_map(written), reg)
    }

    /// Why this project takes none of `changes` on its own branch: they write what every branch
    /// shares, which the host refuses from someone who can only edit theirs. What a review of a
    /// merge writes has no exception for the material library ([`Project::refuses_shared`]).
    pub(crate) fn shared_refusal<'a>(
        &mut self,
        changes: impl IntoIterator<Item = &'a Change>,
        reg: &ModuleRegistry,
    ) -> Option<WriteRefusal> {
        self.index_log();
        let own = matches!(self.private.access, Access::OwnBranch(_));
        (own && self.writes_shared(changes, reg)).then_some(WriteRefusal::SharedByBranches)
    }

    /// Whether an undo or redo of `session` in `scope` can take back or bring back a change that
    /// [`Project::writes_shared`]. Replay lets it reach every branch.
    pub(crate) fn undoes_shared(
        &self,
        session: SessionId,
        scope: Option<DataId>,
        reg: &ModuleRegistry,
    ) -> bool {
        let written = self.lookup.written.get(&(session, scope));
        self.any_shared(written.into_iter().flatten().copied(), reg)
    }

    fn any_shared(&self, written: impl IntoIterator<Item = Written>, reg: &ModuleRegistry) -> bool {
        let wide: Vec<ModuleId> = reg.project_wide().collect();
        let root = self.indexed_root();
        let fixed = PROJECT_PURPOSES.map(|purpose| fixed_id(root, None, purpose));
        let shared = |id: DataId| {
            fixed.contains(&id)
                || wide
                    .iter()
                    .any(|module| self.lookup.data.contains(&(id, *module)))
        };
        written.into_iter().any(|(id, module)| {
            module.is_some_and(|module| wide.contains(&module)) || id.is_some_and(shared)
        })
    }
}
