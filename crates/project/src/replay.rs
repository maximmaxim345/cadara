//! Replaying the log into the state of a [`ProjectView`](crate::ProjectView) before its session
//! and shared data.

use crate::branch::BranchId;
use crate::document::Document;
use crate::history::LogKey;
use crate::module_data::{self, ModuleId, ModuleRegistry};
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::snapshots::{Key, Line, Trail};
use crate::user::{SessionId, UserId};
use crate::{folder, resolve, DataId, DocumentId, Path, ProjectViewError};
use log::error;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// Documents, folders and data with their persistent and user data, as the log leaves them.
///
/// Clones share each data until one of them changes it.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub data: HashMap<DataId, Arc<module_data::ErasedData>>,
    pub documents: HashMap<DocumentId, Document>,
    pub folders: BTreeSet<Path>,
}

/// The data, documents and folders of a [`ProjectView`](crate::ProjectView).
pub type ViewParts = (
    HashMap<DataId, module_data::ErasedData>,
    HashMap<DocumentId, Document>,
    BTreeSet<Path>,
);

impl State {
    /// A copy of every data, document and folder for a view.
    pub fn to_view(&self) -> ViewParts {
        let data = self
            .data
            .iter()
            .map(|(id, data)| (*id, data.as_ref().clone()))
            .collect();
        (data, self.documents.clone(), self.folders.clone())
    }

    /// The data, documents and folders for a view, copying only data shared with another state.
    pub fn into_view(self) -> ViewParts {
        let data = self
            .data
            .into_iter()
            .map(|(id, data)| (id, Arc::unwrap_or_clone(data)))
            .collect();
        (data, self.documents, self.folders)
    }
}

/// Which entries of the log a replay reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Upto {
    /// Every entry.
    Tip,
    /// The entries with a Lamport clock at or below this one.
    Clock(u64),
    /// The entries with a key at or below this one.
    Key(Key),
}

impl Upto {
    fn admits(self, entry: &LogEntry) -> bool {
        self.admits_key(entry.key())
    }

    /// Whether the entry at `key` is read.
    pub fn admits_key(self, key: LogKey) -> bool {
        match self {
            Self::Tip => true,
            Self::Clock(as_of) => key.lamport <= as_of,
            Self::Key(upto) => (key.lamport, key.session) <= upto,
        }
    }

    /// The Lamport clock the merges that branch visibility follows reach at most.
    const fn clock(self) -> u64 {
        match self {
            Self::Tip => u64::MAX,
            Self::Clock(as_of) => as_of,
            Self::Key((lamport, _)) => lamport,
        }
    }
}

/// The [`State`] a replay of the log leaves, with what it needs to replay entries appended later.
///
/// [`Replay::extend`] relies on a replay of the whole log, built up to [`Upto::Tip`], or on one
/// up to [`Upto::Key`] standing for a log of exactly the entries it read, in key order.
#[derive(Debug)]
pub struct Replay {
    pub state: State,
    branch: BranchId,
    /// Entries of the log replayed, from its start.
    len: usize,
    /// The largest `(lamport, session)` key replayed.
    last: Option<(u64, SessionId)>,
    sessions: HashMap<SessionId, UserId>,
    session_branch: HashMap<SessionId, BranchId>,
    /// Sessions with any entry replayed.
    seen: HashSet<SessionId>,
    merges: HashMap<BranchId, Vec<(BranchId, u64)>>,
    /// The modules of the registry, sorted.
    modules: Vec<ModuleId>,
    /// What this replay applied.
    trail: Trail,
}

impl Replay {
    /// Replays the entries of `log` `upto` allows that `branch` sees, for the user `viewer`,
    /// starting from the newest snapshot of `line` it can, and offering it snapshots on the way.
    pub fn full(
        log: &[LogEntry],
        reg: &ModuleRegistry,
        viewer: UserId,
        branch: BranchId,
        upto: Upto,
        line: &mut Line,
    ) -> Result<Self, ProjectViewError> {
        let as_of = upto.clock();
        let mut sessions: HashMap<SessionId, UserId> = HashMap::new();
        let mut session_branch: HashMap<SessionId, BranchId> = HashMap::new();

        // TODO: keep self.log sorted on write so views can skip this O(N log N) sort.
        // merge_remote could use a 2-pointer merge between sorted halves.
        let mut ordered: Vec<&LogEntry> = log.iter().filter(|e| upto.admits(e)).collect();
        ordered.sort_by_key(|e| (e.lamport, e.session));

        // First pass: register sessions so apply_change can resolve UserTransaction.
        for entry in &ordered {
            if let LogPayload::NewSession { user, branch: b, .. } = entry.payload {
                sessions.insert(entry.session, user);
                session_branch.insert(entry.session, b);
            }
        }

        // Second pass: per-session active set via the resolver.
        let active_key = compute_active_keys(&ordered);

        // Build the live MergeBranch adjacency for branch visibility.
        let live_merges: Vec<&LogEntry> = ordered
            .iter()
            .copied()
            .filter(|e| {
                matches!(e.payload, LogPayload::MergeBranch { .. })
                    && active_key.contains(&(e.lamport, e.session))
            })
            .collect();
        let merges_idx = resolve::live_merges_index(&live_merges);

        // Third pass: active+visible Changes and all visible UserState apply.
        let keys: Vec<Key> = ordered.iter().map(|e| (e.lamport, e.session)).collect();
        let applies: Vec<bool> = ordered
            .iter()
            .zip(&keys)
            .map(|(entry, key)| {
                let applies = match &entry.payload {
                    LogPayload::Changes(_) => active_key.contains(key),
                    LogPayload::UserState(_) => true,
                    _ => false,
                };
                applies
                    && session_branch.get(&entry.session).is_some_and(|op_branch| {
                        resolve::op_is_visible(
                            entry.lamport,
                            *op_branch,
                            branch,
                            as_of,
                            &merges_idx,
                        )
                    })
            })
            .collect();

        // Walk them in global order from the newest snapshot this walk can start from.
        if upto != Upto::Tip {
            line.viewed(ordered.len());
        }
        let (start, mut state, mut trail) = line.base(&keys, &applies);
        for (index, entry) in ordered.iter().enumerate().skip(start) {
            if let (true, LogPayload::Changes(changes) | LogPayload::UserState(changes)) =
                (applies[index], &entry.payload)
            {
                trail.push(keys[index]);
                for change in changes {
                    apply_change(change, &mut state, &sessions, viewer, entry.session, reg)?;
                }
            }
            // The entries `upto` admits come first in key order, so this is also the number of
            // entries of the whole log at or below this one.
            let count = index + 1;
            if line.keeps(count, log.len()) {
                line.offer(keys[index], count, trail.fingerprint(), &state);
            }
        }
        line.thin(log.len());

        Ok(Self {
            state,
            branch,
            len: if matches!(upto, Upto::Key(_)) {
                ordered.len()
            } else {
                log.len()
            },
            last: keys.last().copied(),
            sessions,
            session_branch,
            seen: ordered.iter().map(|e| e.session).collect(),
            merges: merges_idx,
            modules: modules(reg),
            trail,
        })
    }

    /// Whether the entries `log` holds past this replay sort after it and change nothing it replayed.
    pub fn continues(&self, log: &[LogEntry], branch: BranchId, reg: &ModuleRegistry) -> bool {
        let Some(appended) = log.get(self.len..) else {
            return false;
        };
        if self.branch != branch || self.modules != modules(reg) {
            return false;
        }
        let mut last = self.last;
        let mut seen = HashSet::new();
        for entry in appended {
            let key = (entry.lamport, entry.session);
            if last.is_some_and(|last| key <= last) {
                return false;
            }
            last = Some(key);
            match entry.payload {
                LogPayload::Undo | LogPayload::Redo | LogPayload::MergeBranch { .. } => {
                    return false;
                }
                LogPayload::NewSession { .. }
                    if self.seen.contains(&entry.session) || seen.contains(&entry.session) =>
                {
                    return false;
                }
                _ => {}
            }
            seen.insert(entry.session);
        }
        true
    }

    /// Replays the entries `log` holds past this replay, which [`Replay::continues`] accepts,
    /// offering `line` snapshots on the way.
    pub fn extend(
        &mut self,
        log: &[LogEntry],
        reg: &ModuleRegistry,
        viewer: UserId,
        line: &mut Line,
    ) -> Result<(), ProjectViewError> {
        for (index, entry) in log.iter().enumerate().skip(self.len) {
            let key = (entry.lamport, entry.session);
            self.last = Some(key);
            self.seen.insert(entry.session);
            match &entry.payload {
                LogPayload::NewSession { user, branch, .. } => {
                    self.sessions.insert(entry.session, *user);
                    self.session_branch.insert(entry.session, *branch);
                }
                LogPayload::Changes(changes) | LogPayload::UserState(changes)
                    if self.session_branch.get(&entry.session).is_some_and(|b| {
                        resolve::op_is_visible(
                            entry.lamport,
                            *b,
                            self.branch,
                            u64::MAX,
                            &self.merges,
                        )
                    }) =>
                {
                    self.trail.push(key);
                    for change in changes {
                        apply_change(
                            change,
                            &mut self.state,
                            &self.sessions,
                            viewer,
                            entry.session,
                            reg,
                        )?;
                    }
                }
                _ => {}
            }
            let count = index + 1;
            if line.keeps(count, log.len()) {
                line.offer(key, count, self.trail.fingerprint(), &self.state);
            }
        }
        self.len = log.len();
        line.thin(log.len());
        Ok(())
    }
}

/// The modules of `reg`, sorted.
pub fn modules(reg: &ModuleRegistry) -> Vec<ModuleId> {
    let mut modules: Vec<ModuleId> = reg.0.keys().copied().collect();
    modules.sort_unstable();
    modules
}

/// Group entries by session and union their per-session active sets into a
/// global `(lamport, session)` key set.
fn compute_active_keys(ordered: &[&LogEntry]) -> HashSet<(u64, SessionId)> {
    let mut by_session: HashMap<SessionId, Vec<&LogEntry>> = HashMap::new();
    for entry in ordered {
        by_session.entry(entry.session).or_default().push(entry);
    }
    let mut active_key = HashSet::new();
    for session_entries in by_session.values() {
        for i in resolve::per_session_active_set(session_entries) {
            let e = session_entries[i];
            active_key.insert((e.lamport, e.session));
        }
    }
    active_key
}

/// Apply a single `Change` to the in-progress view state.
///
/// `session_user_map` maps a `SessionId` to the `UserId` that
/// owns it (populated from `NewSession` entries). `viewer` is the user
/// the view is being constructed for; this gates `UserTransaction`.
#[allow(
    clippy::too_many_lines,
    reason = "one arm per change kind, the folder arms already live in `folder`"
)]
fn apply_change(
    change: &Change,
    state: &mut State,
    session_user_map: &HashMap<SessionId, UserId>,
    viewer: UserId,
    issuing_session: SessionId,
    reg: &ModuleRegistry,
) -> Result<(), ProjectViewError> {
    let State {
        data,
        documents,
        folders,
    } = state;
    match change {
        Change::CreateDocument { id, path, primary } => {
            documents.insert(
                *id,
                Document {
                    primary: *primary,
                    data: Vec::new(),
                    path: Some(path.clone()),
                },
            );
        }
        Change::DeleteDocument(document_id) => {
            if let Some((_, document)) = documents.remove_entry(document_id) {
                for data_id in &document.data {
                    data.remove(data_id);
                }
            }
        }
        Change::RenameDocument { id, new_name } => {
            if let Some(document) = documents.get_mut(id) {
                document.path = document
                    .path
                    .as_ref()
                    .map(|path| path.with_name(new_name))
                    .or_else(|| Path::new(format!("/{}", Path::escape(new_name))).ok());
            }
        }
        Change::MoveDocument { .. }
        | Change::MoveFolder { .. }
        | Change::CreateFolder(_)
        | Change::DeleteFolder(_) => {
            folder::apply_folder_change(change, documents, folders);
        }
        Change::CreateData { id, module, owner } => {
            data.insert(
                *id,
                Arc::new((reg
                    .0
                    .get(module)
                    .ok_or(ProjectViewError::UnknownModule(*module))?
                    .init_data)()),
            );
            if let Some(document) = owner.and_then(|owner| documents.get_mut(&owner)) {
                document.data.push(*id);
            }
        }
        Change::DeleteData(id) => {
            data.remove(id);
            for document in documents.values_mut() {
                document.data.retain(|data_id| data_id != id);
            }
        }
        Change::AddAttachment(_) => {}
        // Nothing writes these yet.
        Change::EnsureData { .. } | Change::Resolve { .. } | Change::DuplicateDocument { .. } => {}
        Change::MoveData { id, new_owner } => {
            if !data.contains_key(id) {
                return Ok(());
            }
            for document in documents.values_mut() {
                document.data.retain(|data_id| data_id != id);
            }
            if let Some(document) = new_owner.and_then(|owner| documents.get_mut(&owner)) {
                document.data.push(*id);
            }
        }
        Change::Transaction { id, args } => {
            let entry = reg
                .0
                .get(&args.module)
                .ok_or(ProjectViewError::UnknownModule(args.module))?;
            match data.get_mut(id) {
                Some(d) if d.module == args.module => {
                    if let Err(err) = (entry.apply_data_transaction)(Arc::make_mut(d), args) {
                        error!("Failed to apply Transaction: {err}");
                    }
                }
                Some(_) => {
                    error!("Data and DataArgs of {id} do not have the same Module type");
                }
                None => {}
            }
        }
        Change::UserTransaction { id, args } => {
            if let Some(user) = session_user_map.get(&issuing_session) {
                if viewer == *user {
                    let entry = reg
                        .0
                        .get(&args.module)
                        .ok_or(ProjectViewError::UnknownModule(args.module))?;
                    match data.get_mut(id) {
                        Some(d) if d.module == args.module => {
                            if let Err(err) =
                                (entry.apply_user_data_transaction)(Arc::make_mut(d), args)
                            {
                                error!("Failed to apply Transaction: {err}");
                            }
                        }
                        Some(_) => {
                            error!(
                                "UserData and UserDataArgs of {id} do not have the same Module type"
                            );
                        }
                        None => {}
                    }
                }
            }
        }
    }
    Ok(())
}
