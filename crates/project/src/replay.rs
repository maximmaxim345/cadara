//! Replaying the log into the state of a [`ProjectView`](crate::ProjectView) before its session
//! and shared data.
//!
//! A log without any entry of format version 2 replays by the rules of version 1, unchanged. A
//! log with one replays by the rules of `docs/specs/history-semantics.md` ([`Rules`]), which
//! give the same result for the entries of version 1 a branch shows without merges.

use crate::branch::BranchId;
use crate::document::Document;
use crate::history::LogKey;
use crate::hooks::ReplayHooks;
use crate::module_data::{
    self, ErasedDataTransactionArgs, ErasedUserDataTransactionArgs, ModuleId, ModuleRegistry,
};
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::rules::{self, History, Rules};
use crate::snapshots::{Key, Line, Trail};
use crate::user::{SessionId, UserId};
use crate::{folder, resolve, DataId, DocumentId, Path, ProjectViewError};
use log::error;
use serde::{Deserialize, Serialize};
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// Something a view could not apply as its entry wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewReport {
    /// An `EnsureData` named data that exists as other data, which it leaves alone.
    OtherData { entry: LogKey, id: DataId },
    /// A copy whose source document is missing at the history it took.
    MissingSource { entry: LogKey, document: DocumentId },
    /// A copy that does not name the copy of every data of its source.
    IncompleteCopy { entry: LogKey, document: DocumentId },
    /// A choice of a kind this version does not know, which applies nothing.
    UnknownKind { entry: LogKey, kind: String },
}

/// Documents, folders and data with their persistent and user data, as the log leaves them.
///
/// Clones share each data until one of them changes it.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub data: HashMap<DataId, Arc<module_data::ErasedData>>,
    pub documents: HashMap<DocumentId, Document>,
    pub folders: BTreeSet<Path>,
    /// The user state the viewer wrote, in key order, applied after all user state written as
    /// the `local` user.
    pub own_user: Vec<(DataId, ErasedUserDataTransactionArgs)>,
    /// The owner and purpose of each data an `EnsureData` created.
    pub fixed: HashMap<DataId, (Option<DocumentId>, String)>,
    pub reports: Vec<ViewReport>,
}

/// The data, documents and folders of a [`ProjectView`](crate::ProjectView), with what it could
/// not apply and the owner and purpose of fixed data.
pub type ViewParts = (
    HashMap<DataId, module_data::ErasedData>,
    HashMap<DocumentId, Document>,
    BTreeSet<Path>,
    Vec<ViewReport>,
    HashMap<DataId, (Option<DocumentId>, String)>,
);

impl State {
    /// A copy of every data, document and folder for a view.
    pub fn to_view(&self, reg: &ModuleRegistry) -> ViewParts {
        let mut data = self
            .data
            .iter()
            .map(|(id, data)| (*id, data.as_ref().clone()))
            .collect();
        apply_own_user(&mut data, &self.own_user, reg);
        (
            data,
            self.documents.clone(),
            self.folders.clone(),
            self.reports.clone(),
            self.fixed.clone(),
        )
    }

    /// The data, documents and folders for a view, copying only data shared with another state.
    pub fn into_view(self, reg: &ModuleRegistry) -> ViewParts {
        let mut data = self
            .data
            .into_iter()
            .map(|(id, data)| (id, Arc::unwrap_or_clone(data)))
            .collect();
        apply_own_user(&mut data, &self.own_user, reg);
        (data, self.documents, self.folders, self.reports, self.fixed)
    }

    /// Forgets the viewer's user state of `id`, which is removed or replaced.
    fn forget_user(&mut self, id: DataId) {
        self.own_user.retain(|(data, _)| *data != id);
        self.fixed.remove(&id);
    }
}

/// Applies the viewer's own user state on top of the user state written as `local`.
fn apply_own_user(
    data: &mut HashMap<DataId, module_data::ErasedData>,
    own: &[(DataId, ErasedUserDataTransactionArgs)],
    reg: &ModuleRegistry,
) {
    for (id, args) in own {
        let (Some(d), Some(entry)) = (data.get_mut(id), reg.0.get(&args.module)) else {
            continue;
        };
        if d.module != args.module {
            continue;
        }
        if let Err(err) = (entry.apply_user_data_transaction)(d, args) {
            error!("Failed to apply Transaction: {err}");
        }
    }
}

/// Marks in a trail key of the rules of version 2, above every clock (section 14.11 of
/// `docs/specs/saved-format.md` bounds clocks by 2^53). An entry of a branch applies its changes
/// to project wide data, its other changes or both.
const BY_RULES: u64 = 1 << 63;
const APPLIES_OTHER: u64 = 1 << 62;
const APPLIES_WIDE: u64 = 1 << 61;

/// Whether `log` replays by the rules of version 2.
pub fn by_rules(log: &[LogEntry]) -> bool {
    log.iter().any(|entry| {
        entry.seen.is_some()
            || matches!(&entry.payload, LogPayload::Changes(changes)
                if changes.iter().any(|c| matches!(c, Change::DuplicateDocument { .. })))
    })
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
    /// What the branch applies of the entries [`Replay::follow`] went over, those replayed first.
    plan: Plan,
    /// Whether the mark in `plan` of an entry replayed changed since.
    changed: bool,
    /// The positions in the log of the entries of `plan`, once an Undo or a Redo asked.
    order: Vec<usize>,
    /// The walks of the sessions that wrote an Undo or a Redo since the whole replay.
    walks: HashMap<SessionId, resolve::Walk>,
    sessions: HashMap<SessionId, UserId>,
    session_branch: HashMap<SessionId, BranchId>,
    /// Sessions with any entry in `plan`.
    seen: HashSet<SessionId>,
    merges: HashMap<BranchId, Vec<(BranchId, u64)>>,
    /// What the registry replayed with.
    registered: Registered,
    /// What this replay applied.
    trail: Trail,
    /// Whether this replay followed the rules of version 2.
    by_rules: bool,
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
        if by_rules(log) {
            return Self::full_by_rules(log, reg, viewer, branch, upto, line);
        }
        let as_of = upto.clock();
        let mut sessions: HashMap<SessionId, UserId> = HashMap::new();
        let mut session_branch: HashMap<SessionId, BranchId> = HashMap::new();

        let mut ordered: Vec<&LogEntry> = log.iter().filter(|e| upto.admits(e)).collect();
        ordered.sort_by_key(|e| (e.lamport, e.session));

        // First pass: register sessions so apply_change can resolve UserTransaction.
        for entry in &ordered {
            if let LogPayload::NewSession {
                user, branch: b, ..
            } = entry.payload
            {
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
        let marks: Vec<Option<Key>> = ordered
            .iter()
            .zip(&keys)
            .map(|(entry, key)| {
                let applies = match &entry.payload {
                    LogPayload::Changes(_) => active_key.contains(key),
                    LogPayload::UserState(_) => true,
                    _ => false,
                };
                let applies = applies
                    && session_branch.get(&entry.session).is_some_and(|op_branch| {
                        resolve::op_is_visible(
                            entry.lamport,
                            *op_branch,
                            branch,
                            as_of,
                            &merges_idx,
                        )
                    });
                applies.then_some(*key)
            })
            .collect();

        // Walk them in global order from the newest snapshot this walk can start from.
        if upto != Upto::Tip {
            line.viewed(ordered.len());
        }
        let ctx = Apply::new(reg, viewer, log);
        let (start, mut state, mut trail) = line.base(&keys, &marks);
        for (index, entry) in ordered.iter().enumerate().skip(start) {
            if let (Some(mark), LogPayload::Changes(changes) | LogPayload::UserState(changes)) =
                (marks[index], &entry.payload)
            {
                trail.push(mark);
                let user = sessions.get(&entry.session).copied();
                for change in changes {
                    apply_change(change, &mut state, &ctx, entry.key(), user)?;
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
            plan: Plan {
                keys,
                marks,
                wide: HashSet::new(),
            },
            changed: false,
            order: Vec::new(),
            walks: HashMap::new(),
            sessions,
            session_branch,
            seen: ordered.iter().map(|e| e.session).collect(),
            merges: merges_idx,
            registered: registered(reg),
            trail,
            by_rules: false,
        })
    }

    /// [`Replay::full`] by the rules of version 2.
    fn full_by_rules(
        log: &[LogEntry],
        reg: &ModuleRegistry,
        viewer: UserId,
        branch: BranchId,
        upto: Upto,
        line: &mut Line,
    ) -> Result<Self, ProjectViewError> {
        let rules = Rc::new(Rules::new(log, reg));
        let history = rules.up_to(upto);
        let plan = plan(&rules, branch, &history);
        if upto != Upto::Tip {
            line.viewed(plan.keys.len());
        }
        let ctx = Apply::by_rules(reg, viewer, log, &rules);
        let (start, mut state, mut trail) = line.base(&plan.keys, &plan.marks);
        for (index, key) in history.keys.iter().enumerate().skip(start) {
            if let Some(mark) = plan.marks[index] {
                if index > 0 && makes_copy(rules.entry(key)) {
                    ctx.keep(branch, plan.keys[index - 1], index, &mut trail, &state);
                }
                trail.push(mark);
                let user = rules.user_of(key.session);
                plan.apply(mark, rules.entry(key), user, &mut state, &ctx)?;
            }
            let count = index + 1;
            if line.keeps(count, log.len()) {
                line.offer(plan.keys[index], count, trail.fingerprint(), &state);
            }
        }
        line.thin(log.len());

        let sessions: HashMap<SessionId, UserId> = history
            .sessions
            .keys()
            .filter_map(|s| Some((*s, rules.user_of(*s)?)))
            .collect();
        let session_branch = history
            .sessions
            .keys()
            .filter_map(|s| Some((*s, rules.branch_of(*s)?)))
            .collect();
        Ok(Self {
            state,
            branch,
            len: if matches!(upto, Upto::Key(_)) {
                history.keys.len()
            } else {
                log.len()
            },
            plan,
            changed: false,
            order: Vec::new(),
            walks: HashMap::new(),
            sessions,
            session_branch,
            seen: history.sessions.keys().copied().collect(),
            merges: HashMap::new(),
            registered: registered(reg),
            trail,
            by_rules: true,
        })
    }

    /// Goes over the entries `log` holds past those in the plan. `false` at the first that sorts
    /// before one of them or may change the marks of more than one. The replay must be dropped
    /// then, unless the caller lets that entry [`Replay::pass`].
    pub fn follow(&mut self, log: &[LogEntry], branch: BranchId, reg: &ModuleRegistry) -> bool {
        self.plan.keys.len() <= log.len()
            && self.branch == branch
            && self.registered == registered(reg)
            && (self.plan.keys.len()..log.len()).all(|at| self.follow_entry(log, at, reg))
    }

    fn follow_entry(&mut self, log: &[LogEntry], at: usize, reg: &ModuleRegistry) -> bool {
        let entry = &log[at];
        let key = (entry.lamport, entry.session);
        if self.plan.keys.last().is_some_and(|last| key <= *last)
            || !self.by_rules && by_rules(std::slice::from_ref(entry))
        {
            return false;
        }
        // An entry appended by a session of the branch applies all its changes, since its walk
        // keeps it and every branch shows project wide data. Entries of
        // other sessions can reach the branch through an import, so the view replays them from
        // the start.
        let own = self.session_branch.get(&entry.session) == Some(&self.branch);
        let mark = match &entry.payload {
            LogPayload::MergeBranch { .. } => return false,
            LogPayload::NewSession { .. } if self.seen.contains(&entry.session) => return false,
            LogPayload::NewSession { user, branch, .. } => {
                self.sessions.insert(entry.session, *user);
                self.session_branch.insert(entry.session, *branch);
                None
            }
            LogPayload::Checkpoint(_) => None,
            LogPayload::Undo | LogPayload::Redo => {
                // Only the entry it reaches changes: a session of the branch counts there with
                // all its entries, and no other session or import reads its walk while that entry
                // is no import.
                if !own {
                    return false;
                }
                let undo = matches!(entry.payload, LogPayload::Undo);
                if let Some(reached) = self.walk(log, entry.session).push(at, entry) {
                    if !matches!(log[self.order[reached]].payload, LogPayload::Changes(_)) {
                        return false;
                    }
                    let mark = self.own_mark(self.plan.keys[reached]);
                    self.plan.marks[reached] = (!undo).then_some(mark);
                    self.changed |= reached < self.len;
                }
                None
            }
            LogPayload::Changes(changes) | LogPayload::UserState(changes) if self.by_rules => {
                if !own
                    || changes
                        .iter()
                        .any(|c| matches!(c, Change::DuplicateDocument { .. }))
                {
                    return false;
                }
                if let Some(walk) = self.walks.get_mut(&entry.session) {
                    walk.push(at, entry);
                }
                self.plan.wide.extend(rules::wide_created(changes, reg));
                Some(self.own_mark(key))
            }
            LogPayload::Changes(_) | LogPayload::UserState(_) => {
                if let Some(walk) = self.walks.get_mut(&entry.session) {
                    walk.push(at, entry);
                }
                let visible = self.session_branch.get(&entry.session).is_some_and(|b| {
                    resolve::op_is_visible(entry.lamport, *b, self.branch, u64::MAX, &self.merges)
                });
                visible.then_some(key)
            }
        };
        self.push(at, entry, mark);
        true
    }

    /// The mark of the entry at `key`, written by a session of the branch, when it applies.
    const fn own_mark(&self, key: Key) -> Key {
        if self.by_rules {
            (key.0 | BY_RULES | APPLIES_OTHER | APPLIES_WIDE, key.1)
        } else {
            key
        }
    }

    fn push(&mut self, at: usize, entry: &LogEntry, mark: Option<Key>) {
        self.seen.insert(entry.session);
        self.plan.keys.push((entry.lamport, entry.session));
        self.plan.marks.push(mark);
        if !self.order.is_empty() {
            self.order.push(at);
        }
    }

    /// Takes the next entry of `log`, an Undo or a Redo [`Replay::follow`] refused, as one that
    /// changes nothing. The caller knows that what it reaches leaves the state as it is.
    pub fn pass(&mut self, log: &[LogEntry]) {
        let at = self.plan.keys.len();
        let entry = &log[at];
        if let Some(walk) = self.walks.get_mut(&entry.session) {
            walk.push(at, entry);
        }
        self.push(at, entry, None);
    }

    /// The walk of `session` through the entries in the plan, by their positions there.
    fn walk(&mut self, log: &[LogEntry], session: SessionId) -> &mut resolve::Walk {
        if self.order.is_empty() {
            self.order = (0..self.plan.keys.len()).collect();
            self.order
                .sort_by_key(|&i| (log[i].lamport, log[i].session));
        }
        let (keys, order) = (&self.plan.keys, &self.order);
        self.walks.entry(session).or_insert_with(|| {
            let mut walk = resolve::Walk::default();
            for (at, _) in keys.iter().enumerate().filter(|(_, k)| k.1 == session) {
                walk.push(at, &log[order[at]]);
            }
            walk
        })
    }

    /// Replays the entries of `log` [`Replay::follow`] went over since the last call, from the
    /// newest snapshot below the first entry whose mark changed, and offers `line` snapshots on
    /// the way.
    pub fn extend(
        &mut self,
        log: &[LogEntry],
        reg: &ModuleRegistry,
        viewer: UserId,
        line: &mut Line,
    ) -> Result<(), ProjectViewError> {
        let ctx = Apply::new(reg, viewer, log);
        let mut start = self.len;
        if std::mem::take(&mut self.changed) {
            (start, self.state, self.trail) = line.base(&self.plan.keys, &self.plan.marks);
        }
        for index in start..self.plan.keys.len() {
            // Appended entries sort after the others, so they lie where they sort.
            let entry = &log[self.order.get(index).copied().unwrap_or(index)];
            if let Some(mark) = self.plan.marks[index] {
                if index > 0 && makes_copy(entry) {
                    let last = self.plan.keys[index - 1];
                    ctx.keep(self.branch, last, index, &mut self.trail, &self.state);
                }
                self.trail.push(mark);
                let user = self.sessions.get(&entry.session).copied();
                self.plan.apply(mark, entry, user, &mut self.state, &ctx)?;
            }
            let count = index + 1;
            if line.keeps(count, log.len()) {
                line.offer(
                    self.plan.keys[index],
                    count,
                    self.trail.fingerprint(),
                    &self.state,
                );
            }
        }
        self.len = self.plan.keys.len();
        line.thin(log.len());
        Ok(())
    }
}

/// What a branch applies at a history: the keys of the history in order, with the trail key of
/// each entry that applies changes, and by the rules of version 2 the project wide data.
#[derive(Debug)]
struct Plan {
    keys: Vec<Key>,
    marks: Vec<Option<Key>>,
    wide: HashSet<DataId>,
}

fn plan(rules: &Rules, branch: BranchId, history: &Rc<History>) -> Plan {
    let effective = rules.effective(branch, history);
    let wide_active = rules.wide_active(history);
    let keys: Vec<Key> = history
        .keys
        .iter()
        .map(|k| (k.lamport, k.session))
        .collect();
    let marks = history
        .keys
        .iter()
        .map(|k| {
            let other = effective.contains(k);
            let wide = wide_active.contains(k);
            (other || wide).then(|| {
                let mut mark = k.lamport | BY_RULES;
                if other {
                    mark |= APPLIES_OTHER;
                }
                if wide {
                    mark |= APPLIES_WIDE;
                }
                (mark, k.session)
            })
        })
        .collect();
    Plan {
        keys,
        marks,
        wide: rules.wide_ids(history),
    }
}

impl Plan {
    /// Applies the changes of `entry`, written by `user`, that its `mark` says the branch
    /// applies: those to project wide data, the others or both.
    ///
    /// Which data is project wide depends on the history, but a change to data created later in
    /// the history applies nothing either way, so a snapshot at the entry holds the same state.
    fn apply(
        &self,
        mark: Key,
        entry: &LogEntry,
        user: Option<UserId>,
        state: &mut State,
        ctx: &Apply,
    ) -> Result<(), ProjectViewError> {
        let (LogPayload::Changes(changes) | LogPayload::UserState(changes)) = &entry.payload else {
            return Ok(());
        };
        for change in changes {
            let wide = rules::target(change).is_some_and(|id| self.wide.contains(&id));
            let part = if wide { APPLIES_WIDE } else { APPLIES_OTHER };
            if mark.0 & BY_RULES == 0 || mark.0 & part != 0 {
                apply_change(change, state, ctx, entry.key(), user)?;
            }
        }
        Ok(())
    }
}

/// What `branch` shows at `history` by the rules of version 2.
pub fn state_at(
    rules: &Rc<Rules>,
    reg: &ModuleRegistry,
    viewer: UserId,
    branch: BranchId,
    history: &Rc<History>,
) -> Result<State, ProjectViewError> {
    let ctx = Apply::by_rules(reg, viewer, &[], rules);
    replay_history(rules, &ctx, branch, history)
}

/// Whether `entry` copies a document.
fn makes_copy(entry: &LogEntry) -> bool {
    matches!(&entry.payload, LogPayload::Changes(changes)
        if changes.iter().any(|c| matches!(c, Change::DuplicateDocument { .. })))
}

/// [`state_at`] starting from the states `ctx` holds.
fn replay_history(
    rules: &Rules,
    ctx: &Apply,
    branch: BranchId,
    history: &Rc<History>,
) -> Result<State, ProjectViewError> {
    let plan = plan(rules, branch, history);
    let (start, mut state, mut trail) = ctx
        .sources
        .borrow_mut()
        .entry(branch)
        .or_default()
        .base(&plan.keys, &plan.marks);
    for (index, key) in history.keys.iter().enumerate().skip(start) {
        if let Some(mark) = plan.marks[index] {
            if index > 0 && makes_copy(rules.entry(key)) {
                ctx.keep(branch, plan.keys[index - 1], index, &mut trail, &state);
            }
            trail.push(mark);
            let user = rules.user_of(key.session);
            plan.apply(mark, rules.entry(key), user, &mut state, ctx)?;
        }
    }
    if let Some(last) = plan.keys.last() {
        ctx.keep(branch, *last, plan.keys.len(), &mut trail, &state);
    }
    Ok(state)
}

/// What a replay reads of a registry: its modules, sorted, with the hooks replay calls.
pub type Registered = Vec<(ModuleId, ReplayHooks)>;

/// What a replay with `reg` reads of it. A replay goes on, or starts from a snapshot, only where
/// this is the same.
pub fn registered(reg: &ModuleRegistry) -> Registered {
    let mut registered: Registered = reg
        .0
        .iter()
        .map(|(id, entry)| (*id, entry.hooks.of_replay()))
        .collect();
    registered.sort_unstable_by_key(|(id, _)| *id);
    registered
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

/// What applying a change reads besides the state.
struct Apply<'a> {
    reg: &'a ModuleRegistry,
    /// The user the view is built for, whose user state applies after that of `local`.
    viewer: UserId,
    log: &'a [LogEntry],
    /// The rules of `log`, which a copy reads its source with, made for the first copy.
    rules: OnceCell<Rc<Rules<'a>>>,
    /// The states of each branch the replay had just before each copy, which the source of a copy
    /// starts from: a copy takes what its branch showed then. Dropped with the replay.
    sources: RefCell<HashMap<BranchId, Line>>,
}

impl<'a> Apply<'a> {
    fn new(reg: &'a ModuleRegistry, viewer: UserId, log: &'a [LogEntry]) -> Self {
        Self {
            reg,
            viewer,
            log,
            rules: OnceCell::new(),
            sources: RefCell::default(),
        }
    }

    /// [`Apply::new`] with the rules of `log` at hand.
    fn by_rules(
        reg: &'a ModuleRegistry,
        viewer: UserId,
        log: &'a [LogEntry],
        rules: &Rc<Rules<'a>>,
    ) -> Self {
        Self {
            rules: OnceCell::from(Rc::clone(rules)),
            ..Self::new(reg, viewer, log)
        }
    }

    fn rules(&self) -> &Rc<Rules<'a>> {
        self.rules
            .get_or_init(|| Rc::new(Rules::new(self.log, self.reg)))
    }

    /// Keeps `state`, which `branch` showed after `count` entries, the last at `key`.
    fn keep(&self, branch: BranchId, key: Key, count: usize, trail: &mut Trail, state: &State) {
        self.sources.borrow_mut().entry(branch).or_default().offer(
            key,
            count,
            trail.fingerprint(),
            state,
        );
    }
}

/// Applies `args` to the persistent data `id`.
fn apply_transaction(
    data: &mut HashMap<DataId, Arc<module_data::ErasedData>>,
    id: DataId,
    args: &ErasedDataTransactionArgs,
    reg: &ModuleRegistry,
) -> Result<(), ProjectViewError> {
    let entry = reg
        .0
        .get(&args.module)
        .ok_or(ProjectViewError::UnknownModule(args.module))?;
    match data.get_mut(&id) {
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
    Ok(())
}

/// Applies a single `Change` of the entry at `key`, written by `user`, to the in-progress view
/// state.
///
/// User state written as the `local` user applies at once, that of the viewer after all of it
/// (`docs/specs/saved-format.md` section 6), that of other users not at all.
#[allow(
    clippy::too_many_lines,
    reason = "one arm per change kind, the folder arms already live in `folder`"
)]
fn apply_change(
    change: &Change,
    state: &mut State,
    ctx: &Apply,
    key: LogKey,
    user: Option<UserId>,
) -> Result<(), ProjectViewError> {
    let reg = ctx.reg;
    match change {
        Change::CreateDocument { id, path, primary } => {
            state.documents.insert(
                *id,
                Document {
                    primary: *primary,
                    data: Vec::new(),
                    path: Some(path.clone()),
                },
            );
        }
        Change::DeleteDocument(document_id) => {
            if let Some((_, document)) = state.documents.remove_entry(document_id) {
                for data_id in &document.data {
                    state.data.remove(data_id);
                    state.forget_user(*data_id);
                }
            }
        }
        Change::RenameDocument { id, new_name } => {
            if let Some(document) = state.documents.get_mut(id) {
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
            folder::apply_folder_change(change, &mut state.documents, &mut state.folders);
        }
        Change::CreateData { id, module, owner } => {
            state.data.insert(
                *id,
                Arc::new((reg
                    .0
                    .get(module)
                    .ok_or(ProjectViewError::UnknownModule(*module))?
                    .init_data)()),
            );
            state.forget_user(*id);
            if let Some(document) = owner.and_then(|owner| state.documents.get_mut(&owner)) {
                document.data.push(*id);
            }
        }
        Change::EnsureData {
            id,
            module,
            owner,
            purpose,
        } => match state.data.get(id) {
            Some(d)
                if d.module != *module
                    || state
                        .fixed
                        .get(id)
                        .is_none_or(|(o, p)| o != owner || p != purpose) =>
            {
                state.reports.push(ViewReport::OtherData {
                    entry: key,
                    id: *id,
                });
            }
            Some(_) => {}
            None => {
                state.data.insert(
                    *id,
                    Arc::new((reg
                        .0
                        .get(module)
                        .ok_or(ProjectViewError::UnknownModule(*module))?
                        .init_data)()),
                );
                state.forget_user(*id);
                state.fixed.insert(*id, (*owner, purpose.clone()));
                if let Some(document) = owner.and_then(|owner| state.documents.get_mut(&owner)) {
                    if !document.data.contains(id) {
                        document.data.push(*id);
                    }
                }
            }
        },
        Change::DeleteData(id) => {
            state.data.remove(id);
            state.forget_user(*id);
            for document in state.documents.values_mut() {
                document.data.retain(|data_id| data_id != id);
            }
        }
        Change::AddAttachment(_) => {}
        Change::MoveData { id, new_owner } => {
            if !state.data.contains_key(id) {
                return Ok(());
            }
            for document in state.documents.values_mut() {
                document.data.retain(|data_id| data_id != id);
            }
            if let Some(document) = new_owner.and_then(|owner| state.documents.get_mut(&owner)) {
                document.data.push(*id);
            }
        }
        Change::Transaction { id, args } => {
            apply_transaction(&mut state.data, *id, args, reg)?;
        }
        Change::Resolve { kind, id, args, .. } => {
            if kind != crate::oplog::FIELD {
                state.reports.push(ViewReport::UnknownKind {
                    entry: key,
                    kind: kind.clone(),
                });
            } else if let (Some(id), Some(args)) = (id, args) {
                apply_transaction(&mut state.data, *id, args, reg)?;
            }
        }
        Change::UserTransaction { id, args } => {
            let Some(user) = user else {
                return Ok(());
            };
            let own = user == ctx.viewer && user != UserId::local();
            if user != UserId::local() && !own {
                return Ok(());
            }
            let entry = reg
                .0
                .get(&args.module)
                .ok_or(ProjectViewError::UnknownModule(args.module))?;
            match state.data.get_mut(id) {
                Some(d) if d.module == args.module => {
                    if own {
                        state.own_user.push((*id, args.clone()));
                    } else if let Err(err) =
                        (entry.apply_user_data_transaction)(Arc::make_mut(d), args)
                    {
                        error!("Failed to apply Transaction: {err}");
                    }
                }
                Some(_) => {
                    error!("UserData and UserDataArgs of {id} do not have the same Module type");
                }
                None => {}
            }
        }
        Change::DuplicateDocument {
            source,
            branch,
            taken,
            document,
            path,
            data,
        } => duplicate(
            state,
            ctx,
            key,
            &Copy {
                source: *source,
                branch: *branch,
                taken,
                document: *document,
                path,
                named: data,
            },
        )?,
    }
    Ok(())
}

/// A `DuplicateDocument` change.
struct Copy<'a> {
    source: DocumentId,
    branch: BranchId,
    taken: &'a [LogKey],
    document: DocumentId,
    path: &'a Path,
    named: &'a [(DataId, DataId)],
}

/// Adds the copy of the document `copy.source` as its branch showed it at the history it took
/// (`docs/specs/history-semantics.md` section 9). Data with an id fixed by its purpose and the
/// source takes the id fixed for the copy, the rest the id the change names. The copy starts
/// without user state.
fn duplicate(
    state: &mut State,
    ctx: &Apply,
    key: LogKey,
    copy: &Copy,
) -> Result<(), ProjectViewError> {
    let rules = ctx.rules();
    let history = rules.reached(copy.taken);
    let src = replay_history(rules, ctx, copy.branch, &history)?;
    let Some(src_doc) = src.documents.get(&copy.source) else {
        state.reports.push(ViewReport::MissingSource {
            entry: key,
            document: copy.source,
        });
        return Ok(());
    };
    let named: HashMap<DataId, DataId> = copy.named.iter().copied().collect();
    let root = rules.index.root_among(&history.keys).or(rules.root);
    let mut ids: HashMap<DataId, DataId> = HashMap::new();
    for id in &src_doc.data {
        let new = match src.fixed.get(id) {
            Some((owner, purpose)) => (*owner == Some(copy.source) && !named.contains_key(id))
                .then_some(root)
                .flatten()
                .map(|root| crate::fixed::fixed_id(root, Some(copy.document), purpose)),
            None => named.get(id).copied(),
        };
        let Some(new) = new else {
            state.reports.push(ViewReport::IncompleteCopy {
                entry: key,
                document: copy.source,
            });
            return Ok(());
        };
        ids.insert(*id, new);
    }
    for old in &src_doc.data {
        let Some(d) = src.data.get(old) else {
            continue;
        };
        let mut d = d.as_ref().clone();
        if let Some(entry) = ctx.reg.0.get(&d.module) {
            (entry.reset_user)(&mut d);
            if let Some(remap) = entry.hooks.remap {
                remap(&mut d, &ids);
            }
        }
        let new = ids[old];
        state.forget_user(new);
        if let Some((_, purpose)) = src.fixed.get(old) {
            state
                .fixed
                .insert(new, (Some(copy.document), purpose.clone()));
        }
        state.data.insert(new, Arc::new(d));
    }
    state.documents.insert(
        copy.document,
        Document {
            primary: ids
                .get(&src_doc.primary)
                .copied()
                .unwrap_or(src_doc.primary),
            data: src_doc.data.iter().map(|id| ids[id]).collect(),
            path: Some(copy.path.clone()),
        },
    );
    Ok(())
}
