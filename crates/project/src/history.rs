//! What each entry of the log did, which entries the history of one data shows, and where a
//! wall clock time falls in the log, see [`History`].

mod marks;

pub use marks::{Mark, Relation};

use crate::branch::BranchId;
use crate::checkpoint::CheckpointId;
use crate::document::Document;
use crate::module_data::{ModuleId, ModuleRegistry, ModuleRegistryEntry};
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::references::ReferenceFns;
use crate::replay::{Replay, Upto};
use crate::snapshots::Line;
use crate::user::{SessionId, UserId};
use crate::{resolve, DataId, DocumentId, Project, ProjectView, ProjectViewError};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The key of a log entry, which orders the log. Stored as the pair `[lamport, session]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LogKey {
    /// The Lamport clock of the entry, compared first.
    pub lamport: u64,
    /// The session that wrote the entry, which orders entries of equal clocks.
    pub session: SessionId,
}

impl serde::Serialize for LogKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (self.lamport, self.session).serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for LogKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (lamport, session) = <(u64, SessionId)>::deserialize(deserializer)?;
        Ok(Self { lamport, session })
    }
}

/// The entries of a project's log in log order, described, made by [`Project::history`].
///
/// A position is the index of an entry in log order, the order of `(lamport, session)` keys
/// that replay uses, and stands for the project right after that entry. Positions shift when
/// an entry with a lower key arrives, keys never do.
///
/// One entry is one step of an undo history: an Undo or a Redo reaches exactly one `Changes`
/// or `MergeBranch` entry of its session and scope.
///
/// Log order and the entries' clocks can disagree: two sessions working at the same time
/// interleave in the log by their Lamport clocks, and a device's clock can be wrong. Each
/// entry keeps its own clock in [`EntryDescription::time`], and only
/// [`History::position_at`] reads the clocks of several entries.
///
/// A history is built whole and does not grow with the log. Its cost is one replay of the
/// log per branch that applies the changes of documents and data and only the transactions
/// of modules with references, plus a full such replay at each merge, at each Undo or Redo of a
/// merge, and at each one by a session of another branch that reaches a change of documents or
/// data or a transaction of a module with references (every Assembly edit).
#[derive(Debug, Clone)]
pub struct History {
    entries: Vec<EntryDescription>,
    /// The log in log order.
    log: Vec<LogEntry>,
    /// The latest wall clock of the entries up to each position, in milliseconds.
    latest: Vec<u64>,
    /// Who reads whom and which documents exist after each position, replayed per branch.
    shapes: HashMap<BranchId, Vec<Arc<Shape>>>,
    /// The positions of the edits each merge brought, by the merge's position.
    brought: HashMap<usize, Vec<usize>>,
    branch: BranchId,
}

/// Error of [`Project::history`].
#[derive(thiserror::Error, Debug)]
pub enum HistoryError {
    #[error("The module {0} is used, but not registered in the registry.")]
    UnknownModule(ModuleId),
}

impl From<ProjectViewError> for HistoryError {
    fn from(error: ProjectViewError) -> Self {
        match error {
            ProjectViewError::UnknownModule(module) => Self::UnknownModule(module),
        }
    }
}

/// One entry of the log as a history can show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryDescription {
    pub key: LogKey,
    /// The wall clock of the device that wrote the entry.
    pub time: SystemTime,
    /// `None` when the log lacks the session's `NewSession` entry.
    pub user: Option<UserId>,
    /// The branch of the session that wrote the entry, `None` like [`EntryDescription::user`].
    pub branch: Option<BranchId>,
    /// The data whose undo history holds the entry, `None` for the project's own.
    pub scope: Option<DataId>,
    pub kind: EntryKind,
    /// What the entry did in the module's undo words, for an Undo or a Redo the entry it
    /// reached.
    pub label: String,
    /// The data the entry changed, for an Undo or a Redo those of the entry it reached, none
    /// for a merge.
    ///
    /// Creating, renaming, moving and deleting a document change its primary data, and
    /// deleting it changes all its data.
    pub data: BTreeSet<DataId>,
    /// The documents holding [`EntryDescription::data`] right before or after the entry, or
    /// named by its changes. For an Undo or a Redo whose data no document holds then, those
    /// of the entry it reached.
    pub documents: BTreeSet<DocumentId>,
}

/// What kind of entry an [`EntryDescription`] describes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKind {
    /// Changes that one Undo cancels together.
    Edit {
        changes: Vec<ChangeDescription>,
        /// Whether an Undo cancels it at the end of the log.
        undone: bool,
    },
    /// Per-user state such as the camera, outside every undo history.
    UserState {
        changes: Vec<ChangeDescription>,
    },
    /// The position of the entry it cancelled, `None` when there was nothing to undo.
    Undo {
        target: Option<usize>,
    },
    /// The position of the entry it reinstated, `None` when there was nothing to redo.
    Redo {
        target: Option<usize>,
    },
    Merge {
        from: BranchId,
        into: BranchId,
        undone: bool,
    },
    NewSession,
    Checkpoint(CheckpointId),
}

/// One change of an entry in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeDescription {
    pub label: String,
    /// The data it changed, the primary data for a change of a document.
    pub data: Option<DataId>,
    /// The document it changed or that holds its data.
    pub document: Option<DocumentId>,
}

/// The documents of a project and the data each data reads, after a position.
#[derive(Debug, Default, PartialEq)]
struct Shape {
    references: HashMap<DataId, Vec<DataId>>,
    documents: HashMap<DocumentId, Document>,
}

impl Shape {
    fn owner(&self, data: DataId) -> Option<DocumentId> {
        self.documents
            .iter()
            .find(|(_, document)| document.data.contains(&data))
            .map(|(id, _)| *id)
    }

    fn name(&self, document: DocumentId) -> Option<String> {
        let path = self.documents.get(&document)?.path.as_ref()?;
        Some(path.get_name().into_owned())
    }
}

/// The replay [`shapes`] builds on, with only the transactions of modules with references
/// applied, and a snapshot line of its own: the light registry keeps the module ids a
/// snapshot's fingerprint checks, so a view must never start from one of its snapshots. The
/// only code here that reads [`Replay`].
struct LightReplay(Replay, Line);

impl LightReplay {
    fn full(
        prefix: &[LogEntry],
        light: &ModuleRegistry,
        viewer: UserId,
        branch: BranchId,
        mut line: Line,
    ) -> Result<Self, ProjectViewError> {
        let replay = Replay::full(prefix, light, viewer, branch, Upto::Tip, &mut line)?;
        Ok(Self(replay, line))
    }

    /// Whether [`LightReplay::extend`] can replay the entry `prefix` holds past this replay.
    /// `passes` says that it changes nothing this replay applies.
    fn follow(
        &mut self,
        prefix: &[LogEntry],
        branch: BranchId,
        light: &ModuleRegistry,
        passes: bool,
    ) -> bool {
        if !passes {
            return self.0.follow(prefix, branch, light);
        }
        self.0.pass(prefix);
        true
    }

    /// Whether `entry` goes on by the rules this replay followed.
    fn follows_rules_of(&self, entry: &LogEntry) -> bool {
        self.0.follows_rules_of(entry)
    }

    /// Replays the entry `prefix` holds past this replay, which [`LightReplay::follow`] took.
    fn extend(
        &mut self,
        prefix: &[LogEntry],
        light: &ModuleRegistry,
        viewer: UserId,
    ) -> Result<(), ProjectViewError> {
        self.0.extend(prefix, light, viewer, &mut self.1)
    }

    fn shape(&self, fns: &ReferenceFns) -> Shape {
        Shape {
            references: self
                .0
                .state
                .data
                .iter()
                .filter_map(|(id, data)| Some((*id, fns.get(&data.module)?(data))))
                .collect(),
            documents: self.0.state.documents.clone(),
        }
    }
}

impl Project {
    /// Describes every entry of the log, for the branch this project is on.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub fn history(&self, reg: &ModuleRegistry) -> Result<History, HistoryError> {
        self.history_from(reg, true)
    }

    /// [`Project::history`] replaying the whole log up to each position, for tests of the one
    /// that goes on from the position before.
    #[doc(hidden)]
    pub fn history_by_whole_replays(&self, reg: &ModuleRegistry) -> Result<History, HistoryError> {
        self.history_from(reg, false)
    }

    fn history_from(&self, reg: &ModuleRegistry, go_on: bool) -> Result<History, HistoryError> {
        let mut log: Vec<LogEntry> = self.log.clone();
        log.sort_by_key(|entry| (entry.lamport, entry.session));
        let sessions: HashMap<SessionId, (UserId, BranchId)> = log
            .iter()
            .filter_map(|entry| match entry.payload {
                LogPayload::NewSession { user, branch, .. } => {
                    Some((entry.session, (user, branch)))
                }
                _ => None,
            })
            .collect();
        let branch_of = |session: SessionId| sessions.get(&session).map(|(_, branch)| *branch);
        let (active, reached) = resolve_sessions(&log);
        let branches = sessions.values().map(|(_, branch)| *branch);
        let shapes = branch_shapes(
            &log,
            reg,
            &reached,
            self.user,
            branches.chain([self.branch]),
            go_on,
        )?;
        let empty = Arc::new(Shape::default());
        let mut entries: Vec<EntryDescription> = Vec::with_capacity(log.len());
        for (position, entry) in log.iter().enumerate() {
            let own = &shapes[&branch_of(entry.session).unwrap_or(self.branch)];
            let before = position.checked_sub(1).map_or(&empty, |p| &own[p]);
            let after = &own[position];
            let described = |changes: &[Change]| {
                changes
                    .iter()
                    .map(|change| describe(change, reg, before, after))
                    .collect::<Vec<_>>()
            };
            let undone = !active.contains(&position);
            let target = reached.get(&position).copied();
            let kind = match &entry.payload {
                LogPayload::Changes(changes) => EntryKind::Edit {
                    changes: described(changes),
                    undone,
                },
                LogPayload::UserState(changes) => EntryKind::UserState {
                    changes: described(changes),
                },
                LogPayload::Undo => EntryKind::Undo { target },
                LogPayload::Redo => EntryKind::Redo { target },
                LogPayload::MergeBranch { from, into, .. } => EntryKind::Merge {
                    from: *from,
                    into: *into,
                    undone,
                },
                LogPayload::NewSession { .. } => EntryKind::NewSession,
                LogPayload::Checkpoint(id) => EntryKind::Checkpoint(*id),
            };
            let (label, data, documents) =
                summarize_entry(&kind, &entry.payload, &entries, before, after);
            let session = sessions.get(&entry.session);
            entries.push(EntryDescription {
                key: LogKey {
                    lamport: entry.lamport,
                    session: entry.session,
                },
                time: UNIX_EPOCH + Duration::from_millis(entry.wall_clock),
                user: session.map(|(user, _)| *user),
                branch: session.map(|(_, branch)| *branch),
                scope: entry.scope,
                kind,
                label,
                data,
                documents,
            });
        }
        let latest = log
            .iter()
            .scan(0, |latest: &mut u64, entry| {
                *latest = (*latest).max(entry.wall_clock);
                Some(*latest)
            })
            .collect();
        let brought = (0..log.len())
            .filter_map(|position| match log[position].payload {
                LogPayload::MergeBranch { into, .. } => {
                    Some((position, marks::brought(&log, position, into, branch_of)))
                }
                _ => None,
            })
            .collect();
        Ok(History {
            entries,
            log,
            latest,
            shapes,
            brought,
            branch: self.branch,
        })
    }
}

impl History {
    /// Every entry of the log, in log order.
    #[must_use]
    pub fn entries(&self) -> &[EntryDescription] {
        &self.entries
    }

    /// The entry at `position`, `None` past the end of the log.
    #[must_use]
    pub fn entry(&self, position: usize) -> Option<&EntryDescription> {
        self.entries.get(position)
    }

    /// The changes of the entry at `position`, the kind [`Project::history_changes_in`] gives
    /// an Undo tip for the next Undo.
    #[must_use]
    pub fn changes(&self, position: usize) -> &[Change] {
        match self.log.get(position).map(|entry| &entry.payload) {
            Some(LogPayload::Changes(changes) | LogPayload::UserState(changes)) => changes,
            _ => &[],
        }
    }

    /// Whether a document held `data` right after the entry at `position`, on the branch the
    /// project is on.
    #[must_use]
    pub fn holds(&self, position: usize, data: DataId) -> bool {
        self.shapes
            .get(&self.branch)
            .and_then(|shapes| shapes.get(position))
            .is_some_and(|shape| shape.owner(data).is_some())
    }

    /// The position of the entry with `key`.
    #[must_use]
    pub fn position_of(&self, key: LogKey) -> Option<usize> {
        self.entries
            .binary_search_by_key(&key, |entry| entry.key)
            .ok()
    }

    /// The last position of the longest run of entries from the start of the log of which none
    /// was made after `time` by its own clock, `None` before the first entry and before 1970.
    ///
    /// The state there holds no entry made after `time` by its own clock, so an entry from a
    /// clock that ran behind can be in it though it was made later. It can lack entries made
    /// before `time` that the log orders after one made later: work of another session at the
    /// same time, or anything after an entry from a clock that ran ahead. Equal clocks keep
    /// log order, and a later time never maps to an earlier position. The history row there
    /// is named by the full key of its entry, `entry(position).key`, never by its Lamport
    /// clock alone, which entries of other sessions can share.
    #[must_use]
    pub fn position_at(&self, time: SystemTime) -> Option<usize> {
        let since = time.duration_since(UNIX_EPOCH).ok()?;
        let millis = u64::try_from(since.as_millis()).unwrap_or(u64::MAX);
        self.latest
            .partition_point(|&latest| latest <= millis)
            .checked_sub(1)
    }
}

/// The shapes of [`shapes`] for each of `branches`.
fn branch_shapes(
    log: &[LogEntry],
    reg: &ModuleRegistry,
    reached: &HashMap<usize, usize>,
    viewer: UserId,
    branches: impl Iterator<Item = BranchId>,
    go_on: bool,
) -> Result<HashMap<BranchId, Vec<Arc<Shape>>>, ProjectViewError> {
    let fns = reg.reference_fns();
    let mut light = reg.clone();
    for (module, entry) in &mut light.0 {
        if !fns.contains_key(module) {
            entry.apply_data_transaction = |_, _| Ok(());
        }
        entry.apply_user_data_transaction = |_, _| Ok(());
    }
    let mut out = HashMap::new();
    for branch in branches {
        if let std::collections::hash_map::Entry::Vacant(vacant) = out.entry(branch) {
            vacant.insert(shapes(log, &light, &fns, reached, viewer, branch, go_on)?);
        }
    }
    Ok(out)
}

/// The shape after each position of `log`, sorted, replayed for `viewer` on `branch` through
/// `light`, the registry applying only the transactions of modules with references. Each position
/// goes on from the replay before when it can and `go_on` allows it.
fn shapes(
    log: &[LogEntry],
    light: &ModuleRegistry,
    fns: &ReferenceFns,
    reached: &HashMap<usize, usize>,
    viewer: UserId,
    branch: BranchId,
    go_on: bool,
) -> Result<Vec<Arc<Shape>>, ProjectViewError> {
    let mut shapes = Vec::with_capacity(log.len());
    let mut replay: Option<LightReplay> = None;
    let mut shape = Arc::new(Shape::default());
    for position in 0..log.len() {
        let prefix = &log[..=position];
        let entry = &log[position];
        let steps = matches!(entry.payload, LogPayload::Undo | LogPayload::Redo);
        let steps_light = match entry.payload {
            LogPayload::Undo | LogPayload::Redo => reached.get(&position).is_none_or(|&target| {
                matches!(log[target].payload, LogPayload::Changes(_))
                    && !reshapes(&log[target], fns)
            }),
            LogPayload::Changes(_) | LogPayload::UserState(_) => !reshapes(entry, fns),
            _ => false,
        };
        let followed = go_on
            && replay.as_mut().is_some_and(|replay| {
                let passes = steps_light && replay.follows_rules_of(entry);
                replay.follow(prefix, branch, light, passes)
            });
        match replay.as_mut() {
            Some(replay) if followed => {
                replay.extend(prefix, light, viewer)?;
                if steps && !steps_light || reshapes(entry, fns) {
                    shape = Arc::new(replay.shape(fns));
                }
            }
            _ => {
                let line = replay.take().map_or_else(Line::default, |replay| replay.1);
                let full = LightReplay::full(prefix, light, viewer, branch, line)?;
                shape = Arc::new(full.shape(fns));
                replay = Some(full);
            }
        }
        shapes.push(Arc::clone(&shape));
    }
    Ok(shapes)
}

/// Whether `entry` can change which documents exist, which data they hold or which data reads
/// which.
fn reshapes(entry: &LogEntry, fns: &ReferenceFns) -> bool {
    let LogPayload::Changes(changes) = &entry.payload else {
        return false;
    };
    changes.iter().any(|change| match change {
        Change::Transaction { args, .. } => fns.contains_key(&args.module),
        Change::UserTransaction { .. } | Change::AddAttachment(_) => false,
        _ => true,
    })
}

/// The positions of `log`, sorted, whose `Changes` or `MergeBranch` is active at its end, and
/// the position each Undo and Redo reached.
fn resolve_sessions(log: &[LogEntry]) -> (BTreeSet<usize>, HashMap<usize, usize>) {
    let mut by_session: HashMap<SessionId, Vec<usize>> = HashMap::new();
    for (position, entry) in log.iter().enumerate() {
        by_session.entry(entry.session).or_default().push(position);
    }
    let mut active = BTreeSet::new();
    let mut reached = HashMap::new();
    for positions in by_session.values() {
        let entries: Vec<&LogEntry> = positions.iter().map(|&p| &log[p]).collect();
        let (session_active, session_reached) = resolve::per_session_reached(&entries);
        active.extend(session_active.into_iter().map(|i| positions[i]));
        reached.extend(
            session_reached
                .into_iter()
                .map(|(from, to)| (positions[from], positions[to])),
        );
    }
    (active, reached)
}

fn describe(
    change: &Change,
    reg: &ModuleRegistry,
    before: &Shape,
    after: &Shape,
) -> ChangeDescription {
    let owner = |data: DataId| after.owner(data).or_else(|| before.owner(data));
    let label = change_label(change, reg, &|document| {
        let name = after.name(document).or_else(|| before.name(document));
        name.unwrap_or_else(|| "Untitled".into())
    });
    let (data, document) = match change {
        Change::CreateDocument { id, primary, .. } => (Some(*primary), Some(*id)),
        Change::DeleteDocument(id)
        | Change::RenameDocument { id, .. }
        | Change::MoveDocument { id, .. } => {
            (before.documents.get(id).map(|d| d.primary), Some(*id))
        }
        Change::CreateFolder(_)
        | Change::DeleteFolder(_)
        | Change::MoveFolder { .. }
        | Change::AddAttachment(_) => (None, None),
        Change::CreateData { id, .. }
        | Change::EnsureData { id, .. }
        | Change::DeleteData(id)
        | Change::MoveData { id, .. }
        | Change::Transaction { id, .. }
        | Change::UserTransaction { id, .. } => (Some(*id), owner(*id)),
        Change::Resolve { id, .. } => (*id, id.and_then(owner)),
        Change::DuplicateDocument { document, .. } => (None, Some(*document)),
    };
    ChangeDescription {
        label,
        data,
        document,
    }
}

/// What `change` did, `name` telling what a document is called.
fn change_label(
    change: &Change,
    reg: &ModuleRegistry,
    name: &dyn Fn(DocumentId) -> String,
) -> String {
    let named = |module, name: &dyn Fn(&ModuleRegistryEntry) -> Option<String>| {
        reg.0
            .get(module)
            .and_then(name)
            .filter(|name| !name.is_empty())
    };
    match change {
        Change::CreateDocument { path, .. } => format!("Create {}", path.get_name()),
        Change::DeleteDocument(id) => format!("Delete {}", name(*id)),
        Change::RenameDocument { new_name, .. } => format!("Rename to {new_name}"),
        Change::MoveDocument { id, .. } => format!("Move {}", name(*id)),
        Change::CreateFolder(path) => format!("Create folder {}", path.get_name()),
        Change::DeleteFolder(path) => format!("Delete folder {}", path.get_name()),
        Change::MoveFolder { old_path, .. } => format!("Move folder {}", old_path.get_name()),
        Change::CreateData { .. } | Change::EnsureData { .. } => "Create data".into(),
        Change::DeleteData(_) => "Delete data".into(),
        Change::MoveData { .. } => "Move data".into(),
        Change::Transaction { args, .. } => {
            named(&args.module, &|entry| (entry.history_name)(args))
                .unwrap_or_else(|| "Edit".into())
        }
        Change::UserTransaction { args, .. } => {
            named(&args.module, &|entry| (entry.user_history_name)(args))
                .unwrap_or_else(|| "Edit view".into())
        }
        Change::AddAttachment(_) => "Add attachment".into(),
        Change::Resolve { args, .. } => args
            .as_ref()
            .and_then(|args| named(&args.module, &|entry| (entry.history_name)(args)))
            .unwrap_or_else(|| "Resolve".into()),
        Change::DuplicateDocument { source, .. } => format!("Duplicate {}", name(*source)),
    }
}

/// What `entry` of `project` did, like [`EntryDescription::label`] says it.
///
/// The names are those `view` has, or the last one the log gave a document that is gone. It replays
/// nothing, so of an Undo or a Redo it says no more.
#[must_use]
pub fn entry_label(
    entry: &LogEntry,
    project: &Project,
    view: &ProjectView,
    reg: &ModuleRegistry,
) -> String {
    let changes = match &entry.payload {
        LogPayload::Changes(changes) | LogPayload::UserState(changes) => changes,
        LogPayload::Undo => return "Undo".into(),
        LogPayload::Redo => return "Redo".into(),
        LogPayload::MergeBranch { .. } => return "Merge".into(),
        LogPayload::NewSession { .. } => return "Start session".into(),
        LogPayload::Checkpoint(_) => return "Checkpoint".into(),
    };
    let name = |id| {
        let shown = view.open_document(id);
        let shown = shown.map(|document| document.name().into_owned());
        shown
            .or_else(|| last_name(project, id, entry.key()))
            .unwrap_or_else(|| "document".into())
    };
    let Some(change) = changes.iter().min_by_key(|change| rank(change)) else {
        return String::new();
    };
    change_label(change, reg, &name)
}

/// The name `document` got last before the entry at `before`.
fn last_name(project: &Project, document: DocumentId, before: LogKey) -> Option<String> {
    let given = |change: &Change| match change {
        Change::CreateDocument { id, path, .. } if *id == document => {
            Some(path.get_name().into_owned())
        }
        Change::RenameDocument { id, new_name } if *id == document => Some(new_name.clone()),
        Change::DuplicateDocument {
            document: id, path, ..
        } if *id == document => Some(path.get_name().into_owned()),
        _ => None,
    };
    let entries = project.log.iter().filter(|entry| entry.key() < before);
    let names = entries.filter_map(|entry| {
        let LogPayload::Changes(changes) = &entry.payload else {
            return None;
        };
        Some((entry.key(), changes.iter().rev().find_map(given)?))
    });
    names.max_by_key(|(key, _)| *key).map(|(_, name)| name)
}

/// Which change of an entry names it, the lowest first.
const fn rank(change: &Change) -> u8 {
    match change {
        Change::CreateDocument { .. }
        | Change::DeleteDocument(_)
        | Change::RenameDocument { .. }
        | Change::MoveDocument { .. }
        | Change::DuplicateDocument { .. } => 0,
        Change::Transaction { .. } | Change::UserTransaction { .. } | Change::Resolve { .. } => 1,
        Change::CreateFolder(_) | Change::DeleteFolder(_) | Change::MoveFolder { .. } => 2,
        Change::CreateData { .. }
        | Change::EnsureData { .. }
        | Change::DeleteData(_)
        | Change::MoveData { .. } => 3,
        Change::AddAttachment(_) => 4,
    }
}

/// The label, data and documents of an entry of `kind`, after the descriptions of the entries
/// before it.
fn summarize_entry(
    kind: &EntryKind,
    payload: &LogPayload,
    entries: &[EntryDescription],
    before: &Shape,
    after: &Shape,
) -> (String, BTreeSet<DataId>, BTreeSet<DocumentId>) {
    let target = match kind {
        EntryKind::Undo { target } | EntryKind::Redo { target } => *target,
        _ => None,
    };
    match (kind, target) {
        (EntryKind::Undo { .. } | EntryKind::Redo { .. }, Some(target)) => {
            let reached = &entries[target];
            let verb = if matches!(kind, EntryKind::Undo { .. }) {
                "Undo"
            } else {
                "Redo"
            };
            let documents: BTreeSet<DocumentId> = reached
                .data
                .iter()
                .filter_map(|d| after.owner(*d).or_else(|| before.owner(*d)))
                .collect();
            (
                format!("{verb} {}", lowercase_first(&reached.label)),
                reached.data.clone(),
                if documents.is_empty() {
                    reached.documents.clone()
                } else {
                    documents
                },
            )
        }
        _ => summarize(kind, payload, before, after),
    }
}

/// The label, data and documents of an entry other than an Undo or a Redo that reached one.
fn summarize(
    kind: &EntryKind,
    payload: &LogPayload,
    before: &Shape,
    after: &Shape,
) -> (String, BTreeSet<DataId>, BTreeSet<DocumentId>) {
    let changes = match kind {
        EntryKind::Edit { changes, .. } | EntryKind::UserState { changes } => changes.as_slice(),
        EntryKind::Undo { .. } => return ("Undo".into(), BTreeSet::new(), BTreeSet::new()),
        EntryKind::Redo { .. } => return ("Redo".into(), BTreeSet::new(), BTreeSet::new()),
        EntryKind::Merge { .. } => return ("Merge".into(), BTreeSet::new(), BTreeSet::new()),
        EntryKind::NewSession => return ("Start session".into(), BTreeSet::new(), BTreeSet::new()),
        EntryKind::Checkpoint(_) => return ("Checkpoint".into(), BTreeSet::new(), BTreeSet::new()),
    };
    let (LogPayload::Changes(raw) | LogPayload::UserState(raw)) = payload else {
        unreachable!("an edit or user state holds changes");
    };
    let mut data: BTreeSet<DataId> = changes.iter().filter_map(|c| c.data).collect();
    for change in raw {
        if let Change::DeleteDocument(id) = change {
            data.extend(before.documents.get(id).into_iter().flat_map(|d| &d.data));
        }
    }
    let documents = changes
        .iter()
        .filter_map(|c| c.document)
        .chain(
            data.iter()
                .filter_map(|d| after.owner(*d).or_else(|| before.owner(*d))),
        )
        .collect();
    let label = raw
        .iter()
        .zip(changes)
        .min_by_key(|(change, _)| rank(change))
        .map_or_else(String::new, |(_, described)| described.label.clone());
    (label, data, documents)
}

fn lowercase_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}
