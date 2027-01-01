//! Replaying the log into the state of a [`ProjectView`](crate::ProjectView) before its session
//! and shared data.
//!
//! A log without any entry of format version 2 replays by the rules of version 1, unchanged. A
//! log with one replays by the rules of `docs/specs/history-semantics.md` ([`Rules`]), which
//! give the same result for the entries of version 1 a branch shows without merges.

use crate::branch::BranchId;
use crate::document::Document;
use crate::history::LogKey;
use crate::hooks::{Naming, ObjectHooks, Put, ReplayHooks, TakenObject, Went};
use crate::module_data::{
    self, ErasedDataTransactionArgs, ErasedUserDataTransactionArgs, ModuleId, ModuleRegistry,
};
use crate::names::ChangeKey;
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::places::{self, FolderEvent, Way};
use crate::repairs::{Repaired, Repairs, Taken, TakenBy};
use crate::rules::{self, History, Rules};
use crate::snapshots::{Key, Line, Trail, LINES};
use crate::user::{SessionId, UserId};
use crate::{folder, resolve, DataId, DocumentId, Path, ProjectViewError};
use log::error;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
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
    /// A document put in the parent of `folder`, which another writer deleted without having
    /// seen the document there: at the delete's entry, or at the entry that put it down.
    FolderDeleted {
        entry: LogKey,
        document: DocumentId,
        folder: Path,
    },
    /// A document given a number after its name, since another document had the path `asked`
    /// its entry put it at.
    NameTaken {
        entry: LogKey,
        document: DocumentId,
        asked: Path,
    },
    /// An object inside `data`, such as a parameter, added as `asked` and given the next free name
    /// `now`, since another one had the name by then.
    NameNumbered {
        entry: LogKey,
        data: DataId,
        asked: Value,
        now: Value,
    },
    /// A folder that is gone, since another writer deleted it under its old name or deleted the
    /// folder `deleted` it was put in, without having seen it there.
    FolderGone {
        entry: LogKey,
        folder: Path,
        deleted: Path,
    },
    /// A move of `folder` into itself, since another writer moved its new parent inside it. The
    /// move applies nothing.
    FolderIntoItself { entry: LogKey, folder: Path },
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
    /// What entries of version 2 did to folders, in key order.
    pub folder_events: Vec<FolderEvent>,
    /// How entries of version 2 brought each document where it is.
    pub ways: HashMap<DocumentId, Way>,
    /// How entries of version 2 brought each folder where it is, several for folders that
    /// became one.
    pub folder_ways: Vec<(Path, Way)>,
    /// The places entries of version 2 moved and the sketch patterns, polygons and fillets they
    /// removed in each data, in key order, which `Repairs::repair` follows or keeps gone.
    pub taken: HashMap<DataId, Vec<Taken>>,
    /// The objects entries set without effect, since they were gone. `Repairs::undone_maker`
    /// doesn't take such an entry for the one that made the object.
    pub unset: Vec<(DataId, Value, LogKey)>,
    /// What the entry being applied set or built on though it is gone, for `remove_gone` after it.
    pub gone: Vec<Gone>,
    /// The names data was copied with and the entry that copied it, which `Names` starts from.
    pub copied: HashMap<DataId, (LogKey, Vec<String>)>,
}

/// An object that is gone, which an entry written apart set or built on.
#[derive(Debug, Clone)]
pub struct Gone {
    data: DataId,
    object: Value,
    removal: Vec<ErasedDataTransactionArgs>,
    /// The entry that removed it, `None` when its making was undone.
    by: Option<LogKey>,
    /// Whether the entry built something on it, which goes too, and did not set it.
    built_on: bool,
    /// Whether the object went alone, and what the entry gave it stays.
    alone: bool,
}

/// The data, documents and folders of a [`ProjectView`](crate::ProjectView), with what it could
/// not apply and the owner and purpose of fixed data.
pub type ViewParts = (
    HashMap<DataId, Arc<module_data::ErasedData>>,
    HashMap<DocumentId, Document>,
    BTreeSet<Path>,
    Vec<ViewReport>,
    HashMap<DataId, (Option<DocumentId>, String)>,
);

impl State {
    /// The data, documents and folders for a view, which shares each data with this state but those
    /// the viewer's own user state changes.
    pub fn into_view(self, reg: &ModuleRegistry) -> ViewParts {
        let mut data = self.data;
        apply_own_user(&mut data, &self.own_user, reg);
        (data, self.documents, self.folders, self.reports, self.fixed)
    }

    /// Whether the entry being applied has an object of `data` back that went alone.
    pub fn has_back(&self, data: DataId) -> bool {
        let mut gone = self.gone.iter();
        gone.any(|gone| gone.data == data && gone.alone)
    }

    /// Notes that what went to `from` by standing in for an object goes to `to` from the entry at
    /// `key` on.
    fn shift(&mut self, data: DataId, key: LogKey, shift: Option<(Value, Value)>) {
        let Some((from, to)) = shift else {
            return;
        };
        let Some(taken) = self.taken.get_mut(&data) else {
            return;
        };
        if taken.iter().any(|taken| taken.now.as_ref() == Some(&from)) {
            taken.push(Taken {
                object: from,
                now: Some(to),
                back: None,
                entry: key,
                by: TakenBy::Shift,
            });
        }
    }

    /// Forgets the viewer's user state of `id`, which is removed or replaced.
    fn forget_user(&mut self, id: DataId) {
        self.own_user.retain(|(data, _)| *data != id);
        self.fixed.remove(&id);
    }
}

/// Applies the viewer's own user state on top of the user state written as `local`.
fn apply_own_user(
    data: &mut HashMap<DataId, Arc<module_data::ErasedData>>,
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
        if let Err(err) = (entry.apply_user_data_transaction)(Arc::make_mut(d), args) {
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
#[derive(Debug, Clone)]
pub struct Replay {
    pub state: State,
    branch: BranchId,
    /// Entries of the log replayed, from its start.
    len: usize,
    /// What the branch applies of the entries [`Replay::follow`] went over, those replayed first.
    plan: Plan,
    /// Whether the mark in `plan` of an entry replayed changed since.
    changed: bool,
    turns: Turns,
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
    /// The entries it read that none of the others names, by the rules of version 2.
    heads: BTreeSet<LogKey>,
    /// Whether an entry names one with no lower key, as no writer does, so a later entry can
    /// join a history taken before it.
    names_ahead: bool,
}

/// The replays of the whole log the next views go on from, one per branch, the least recently used
/// first and dropped past [`LINES`].
///
/// The log only grows while they are kept, so [`Replay::follow`] takes one of a branch left a while
/// ago over what was written on the others since.
#[derive(Debug, Default)]
pub struct Replays {
    tips: Vec<Replay>,
    /// The replay up to the last point of the history looked at, of a log in key order.
    browsed: Option<Replay>,
}

impl Replays {
    /// Takes out the replay of `branch`.
    pub fn take(&mut self, branch: BranchId) -> Option<Replay> {
        let at = self
            .tips
            .iter()
            .position(|replay| replay.branch == branch)?;
        Some(self.tips.remove(at))
    }

    /// Keeps `replay` as the most recently used, in place of the one of its branch.
    pub fn put(&mut self, replay: Replay) {
        self.tips.retain(|kept| kept.branch != replay.branch);
        self.tips.push(replay);
        if self.tips.len() > LINES {
            self.tips.remove(0);
        }
    }

    /// The replay to go on from for `branch` right after the first `len` entries of a log in key
    /// order: the one looked at last or a copy of the one of the whole log, whichever goes further.
    pub fn below(&mut self, branch: BranchId, len: usize) -> Option<Replay> {
        let fits = |replay: &&Replay| replay.branch == branch && replay.plan.keys.len() <= len;
        let reach = |replay: &Replay| replay.plan.keys.len();
        let tip = self.tips.iter().find(fits);
        let browsed = self.browsed.as_ref().filter(fits).map(reach);
        if browsed >= tip.map(reach) {
            self.browsed.take_if(|_| browsed.is_some())
        } else {
            tip.cloned()
        }
    }

    /// Keeps `replay` as the one looked at last.
    pub fn browse(&mut self, replay: Replay) {
        self.browsed = Some(replay);
    }
}

impl Replays {
    /// Copies of the replays of the whole log made for `viewer`, for a fork of the project that
    /// shows it to `user`. One whose state `user` wrote is left out, as it lacks that.
    ///
    /// A copy shares each data with the replay here until one of them changes it, and nothing it
    /// replays later reaches this one.
    pub fn for_fork(&self, viewer: UserId, user: UserId) -> Self {
        let tips = self.tips.iter();
        let tips = tips.filter_map(|replay| replay.shown_to(viewer, user));
        Self {
            tips: tips.collect(),
            browsed: None,
        }
    }
}

impl FromIterator<Replay> for Replays {
    fn from_iter<I: IntoIterator<Item = Replay>>(replays: I) -> Self {
        let mut kept = Self::default();
        for replay in replays {
            kept.put(replay);
        }
        kept
    }
}

/// What tells whether `Plan::knew` still holds for an entry an Undo took, by places in the plan.
#[derive(Debug, Clone)]
struct Turns {
    /// The number of entries the whole replay went over, which found `Plan::knew` for them.
    whole: usize,
    /// The entry each Undo and Redo since the whole replay reached, and its own place.
    turned: Vec<(usize, usize)>,
    /// The number of entries up to the last one [`Replay::pass`] took.
    passed: usize,
}

impl Turns {
    const fn since(whole: usize) -> Self {
        Self {
            whole,
            turned: Vec::new(),
            passed: 0,
        }
    }

    /// Whether the branch applies the same entries before the one at `index` as when
    /// `Plan::knew` was found for it: at the whole replay, or when it was appended.
    fn settled(&self, index: usize) -> bool {
        let found = index.max(self.whole);
        let mut odd = HashSet::new();
        for (reached, by) in &self.turned {
            if *reached < index && *by >= found && !odd.insert(*reached) {
                odd.remove(reached);
            }
        }
        index >= self.passed && odd.is_empty()
    }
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

        // TODO: keep self.log sorted on write so views can skip this O(N log N) sort.
        // merge_remote could use a 2-pointer merge between sorted halves.
        let mut ordered: Vec<&LogEntry> = log.iter().filter(|e| upto.admits(e)).collect();
        ordered.sort_by_key(|e| (e.lamport, e.session));

        // First pass: register sessions so apply_change can resolve UserTransaction.
        for entry in &ordered {
            if let LogPayload::NewSession { user, branch, .. } = entry.payload {
                sessions.insert(entry.session, user);
                session_branch.insert(entry.session, branch);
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
        let sources = Sources::default();
        let rules = LateRules::new(log, reg);
        let ctx = Apply::new(reg, viewer, &rules, &sources);
        line.declare(&sessions);
        let (start, mut state, mut trail) = line.base(&keys, &marks);
        for (index, entry) in ordered.iter().enumerate().skip(start) {
            if let (Some(mark), LogPayload::Changes(changes) | LogPayload::UserState(changes)) =
                (marks[index], &entry.payload)
            {
                trail.push(mark);
                let user = sessions.get(&entry.session).copied();
                for (i, change) in changes.iter().enumerate() {
                    apply_change(change, &mut state, &ctx, (entry.key(), i), user)?;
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
                knew: vec![true; keys.len()],
                keys,
                marks,
                wide: HashSet::new(),
                unnamed_import: false,
            },
            changed: false,
            turns: Turns::since(ordered.len()),
            order: Vec::new(),
            walks: HashMap::new(),
            sessions,
            session_branch,
            seen: ordered.iter().map(|e| e.session).collect(),
            merges: merges_idx,
            registered: registered(reg),
            trail,
            by_rules: false,
            heads: BTreeSet::new(),
            names_ahead: false,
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
        let rules = Rules::new(log, reg);
        let history = rules.up_to(upto);
        let plan = plan(&rules, branch, &history);
        if upto != Upto::Tip {
            line.viewed(plan.keys.len());
        }
        let sources = Sources::default();
        let effective = rules.effective(branch, &history);
        let ctx = Apply {
            by: Some(Repairs {
                reg,
                rules: &rules,
                branch,
                history: &history,
                effective: &effective,
            }),
            ..Apply::new(reg, viewer, &rules, &sources)
        };
        let sessions: HashMap<SessionId, UserId> = history
            .sessions
            .keys()
            .filter_map(|s| Some((*s, rules.user_of(*s)?)))
            .collect();
        line.declare(&sessions);
        let (start, mut state, mut trail) = line.base(&plan.keys, &plan.marks);
        for (index, key) in history.keys.iter().enumerate().skip(start) {
            if let Some(mark) = plan.marks[index] {
                if index > 0 && makes_copy(rules.entry(key)) {
                    ctx.keep(branch, plan.keys[index - 1], index, &mut trail, &state);
                }
                trail.push(mark);
                let user = rules.user_of(key.session);
                let entry = rules.entry(key);
                plan.apply(index, mark, entry, user, &mut state, &ctx, &mut |_, _| {})?;
            }
            let count = index + 1;
            if line.keeps(count, log.len()) {
                line.offer(plan.keys[index], count, trail.fingerprint(), &state);
            }
        }
        line.thin(log.len());

        let mut heads = BTreeSet::new();
        let mut ahead = false;
        for key in &history.keys {
            pass(&mut heads, rules.entry(key));
            ahead |= names_ahead(rules.entry(key));
        }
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
            turns: Turns::since(history.keys.len()),
            order: Vec::new(),
            walks: HashMap::new(),
            sessions,
            session_branch,
            seen: history.sessions.keys().copied().collect(),
            merges: HashMap::new(),
            registered: registered(reg),
            trail,
            by_rules: true,
            heads,
            names_ahead: ahead,
        })
    }

    /// The number of entries of the log it replayed, from its start.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether this replay followed the rules of version 2.
    pub const fn is_by_rules(&self) -> bool {
        self.by_rules
    }

    /// Whether the branch applies the entry at `key`, but for what it writes to project wide data,
    /// by the rules of version 2.
    pub fn applies(&self, key: &LogKey) -> bool {
        let at = self.plan.keys.binary_search(&(key.lamport, key.session));
        let mark = at.ok().and_then(|at| self.plan.marks[at]);
        mark.is_some_and(|mark| mark.0 & APPLIES_OTHER != 0)
    }

    /// The state of a replay by the rules of version 2.
    pub fn state_by_rules(&self) -> Option<&State> {
        self.by_rules.then_some(&self.state)
    }

    /// This replay for `branch`, which shows the same.
    pub fn on(&self, branch: BranchId) -> Self {
        Self {
            branch,
            ..self.clone()
        }
    }

    /// This replay made for `viewer` as one for `user`, `None` when `user` wrote entries. The
    /// viewer only matters for their own user state ([`State::own_user`]).
    fn shown_to(&self, viewer: UserId, user: UserId) -> Option<Self> {
        if user == viewer {
            return Some(self.clone());
        }
        let wrote = self.sessions.values().any(|writer| *writer == user);
        // What the `local` user wrote every viewer sees.
        if wrote && user != UserId::local() {
            return None;
        }
        let mut replay = self.clone();
        replay.state.own_user.clear();
        Some(replay)
    }

    /// This replay for a log that holds the same entries in another order.
    pub fn reordered(mut self) -> Self {
        self.order.clear();
        self.walks.clear();
        self
    }

    /// Whether a history taken at `taken` holds every entry of this replay, by the rules of
    /// version 2.
    pub fn is_all_of(&self, taken: &[LogKey]) -> bool {
        self.by_rules && self.heads.iter().all(|head| taken.contains(head))
    }

    /// Whether `entry` needs no rules of version 2, or this replay followed them.
    pub fn follows_rules_of(&self, entry: &LogEntry) -> bool {
        self.by_rules || !by_rules(std::slice::from_ref(entry))
    }

    /// Goes over the entries `log` holds past those in the plan. `false` at the first that sorts
    /// before one of them, is the first of version 2 or may change the marks of more than one. The
    /// replay must be dropped then, unless the caller lets the entries from there on
    /// [`Replay::pass`].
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
            || !self.follows_rules_of(entry)
            || self.names_ahead
            || names_ahead(entry)
        {
            return false;
        }
        let own = self.session_branch.get(&entry.session) == Some(&self.branch);
        let mark = match &entry.payload {
            // What a branch took from others stays as it was then, so a merge into another
            // branch shows nothing new here.
            LogPayload::MergeBranch { into, .. } if self.by_rules && *into != self.branch => None,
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
                    if !(self.by_rules && self.turn_elsewhere(log, at)) {
                        return false;
                    }
                    self.push(at, entry, None);
                    return true;
                }
                let undo = matches!(entry.payload, LogPayload::Undo);
                if let Some(reached) = self.walk(log, entry.session).push(at, entry) {
                    if !matches!(log[self.order[reached]].payload, LogPayload::Changes(_)) {
                        return false;
                    }
                    let mark = self.own_mark(self.plan.keys[reached]);
                    self.plan.marks[reached] = (!undo).then_some(mark);
                    self.changed |= reached < self.len;
                    if self.by_rules {
                        self.turn(reached, at);
                    }
                }
                // The walk took it already.
                self.push(at, entry, None);
                return true;
            }
            // By the rules of version 2 an entry appended by a session of the branch applies all
            // its changes, since its walk keeps it, and one of another session only those to
            // project wide data, since no import took it.
            LogPayload::Changes(changes) | LogPayload::UserState(changes) if self.by_rules => {
                self.plan.wide.extend(rules::wide_created(changes, reg));
                let mark = if own {
                    self.own_mark(key)
                } else {
                    (key.0 | BY_RULES | APPLIES_WIDE, key.1)
                };
                Some(mark)
            }
            LogPayload::Changes(_) | LogPayload::UserState(_) => {
                let visible = self.session_branch.get(&entry.session).is_some_and(|b| {
                    resolve::op_is_visible(entry.lamport, *b, self.branch, u64::MAX, &self.merges)
                });
                visible.then_some(key)
            }
        };
        if let Some(walk) = self.walks.get_mut(&entry.session) {
            walk.push(at, entry);
        }
        self.push(at, entry, mark);
        true
    }

    /// Notes that the Undo or Redo at `by` took or brought back the entry at `reached`, so who
    /// wrote the entries applied after it saw something else than the branch shows now. Those
    /// undone themselves are judged by [`Turns::settled`] once a Redo brings them back, which
    /// keeps a run of Undos and Redos from needing the rules.
    fn turn(&mut self, reached: usize, by: usize) {
        self.plan.knew[reached] &= self.turns.settled(reached);
        self.turns.turned.push((reached, by));
        let passed = self.turns.passed;
        for at in reached + 1..self.plan.knew.len() {
            self.plan.knew[at] &= at >= passed && self.plan.marks[at].is_none();
        }
    }

    /// Marks what the Undo or Redo at `at` in the log, written on another branch, reaches, by the
    /// rules of version 2. What this branch took from that session stays as it was then, so the
    /// entry only goes from or comes back to those applied to project wide data. `false` where that
    /// changes what the branch shows: the entry writes such data or is an import, or an import of
    /// format version 1 took what that session leaves of its entries, now and later.
    fn turn_elsewhere(&mut self, log: &[LogEntry], at: usize) -> bool {
        if self.plan.unnamed_import {
            return false;
        }
        let entry = &log[at];
        let Some(reached) = self.walk(log, entry.session).push(at, entry) else {
            return true;
        };
        let LogPayload::Changes(changes) = &log[self.order[reached]].payload else {
            return false;
        };
        let mut targets = changes.iter().filter_map(rules::target);
        if targets.any(|id| self.plan.wide.contains(&id)) {
            return false;
        }
        let (clock, session) = self.plan.keys[reached];
        let bits = self.plan.marks[reached].map_or(clock | BY_RULES, |mark| mark.0);
        let bits = match entry.payload {
            LogPayload::Undo => bits & !APPLIES_WIDE,
            _ => bits | APPLIES_WIDE,
        };
        let applies = bits & (APPLIES_OTHER | APPLIES_WIDE) != 0;
        self.plan.marks[reached] = applies.then_some((bits, session));
        self.changed |= reached < self.len;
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
        // The branch of another writer can show something else of the entries they had.
        let own = self.session_branch.get(&entry.session) == Some(&self.branch);
        self.plan
            .knew
            .push(!self.by_rules || own && had(&self.heads, entry));
        if self.by_rules {
            pass(&mut self.heads, entry);
            self.names_ahead |= names_ahead(entry);
            self.plan.unnamed_import |= is_unnamed_import(entry);
        }
        if !self.order.is_empty() {
            self.order.push(at);
        }
    }

    /// Goes over the entries `log` holds past those in the plan, also those [`Replay::follow`]
    /// refuses, as ones that change nothing. The caller knows that they, or what an Undo or a
    /// Redo among them reaches, leave the state as it is, and that this replay
    /// [`Replay::follows_rules_of`] them.
    pub fn pass(&mut self, log: &[LogEntry], reg: &ModuleRegistry) {
        for at in self.plan.keys.len()..log.len() {
            let entry = &log[at];
            let steps = matches!(entry.payload, LogPayload::Undo | LogPayload::Redo);
            if steps || !self.follow_entry(log, at, reg) {
                if let Some(walk) = self.walks.get_mut(&entry.session) {
                    walk.push(at, entry);
                }
                self.push(at, entry, None);
                self.turns.passed = self.plan.keys.len();
            }
        }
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
        let sources = Sources::default();
        let rules = LateRules::new(log, reg);
        let ctx = Apply::new(reg, viewer, &rules, &sources);
        // Appended entries sort after the others, so they lie where they sort.
        let entry_at = |order: &[usize], index: usize| &log[*order.get(index).unwrap_or(&index)];
        line.declare(&self.sessions);
        let mut start = self.len;
        if std::mem::take(&mut self.changed) {
            (start, self.state, self.trail) = line.base(&self.plan.keys, &self.plan.marks);
        }
        for index in start..self.plan.keys.len() {
            let entry = entry_at(&self.order, index);
            if let Some(mark) = self.plan.marks[index] {
                if index > 0 && makes_copy(entry) {
                    let last = self.plan.keys[index - 1];
                    ctx.keep(self.branch, last, index, &mut self.trail, &self.state);
                }
                self.trail.push(mark);
                let user = self.sessions.get(&entry.session).copied();
                let state = &mut self.state;
                let apart = self.plan.needs_repairs(index, entry, reg);
                let ctx = Apply {
                    by: apart.then(|| rules.repairs(self.branch)),
                    ..ctx
                };
                self.plan
                    .apply(index, mark, entry, user, state, &ctx, &mut |_, _| {})?;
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

/// Whether the writer of `entry` had every entry `heads` reach.
fn had(heads: &BTreeSet<LogKey>, entry: &LogEntry) -> bool {
    let seen = entry.seen.as_ref();
    seen.is_some_and(|seen| heads.iter().all(|head| seen.contains(head)))
}

/// Goes on from the `heads` of the entries before `entry` to those with it.
fn pass(heads: &mut BTreeSet<LogKey>, entry: &LogEntry) {
    if let Some(seen) = &entry.seen {
        for key in seen {
            heads.remove(key);
        }
    } else {
        heads.retain(|head| head.session != entry.session);
    }
    heads.insert(entry.key());
}

/// Whether `entry` imports a branch as format version 1 does, without naming what it took.
const fn is_unnamed_import(entry: &LogEntry) -> bool {
    matches!(entry.payload, LogPayload::MergeBranch { taken: None, .. })
}

/// Whether `entry` names one with no lower key, as seen or as what a merge or a copy took.
pub fn names_ahead(entry: &LogEntry) -> bool {
    let ahead = |names: &Vec<LogKey>| names.iter().any(|name| *name >= entry.key());
    entry.seen.as_ref().is_some_and(ahead)
        || match &entry.payload {
            LogPayload::MergeBranch { taken, .. } => taken.as_ref().is_some_and(ahead),
            LogPayload::Changes(changes) | LogPayload::UserState(changes) => changes.iter().any(
                |change| matches!(change, Change::DuplicateDocument { taken, .. } if ahead(taken)),
            ),
            _ => false,
        }
}

/// What a branch applies at a history: the keys of the history in order, with the trail key of
/// each entry that applies changes, and by the rules of version 2 the project wide data.
#[derive(Debug, Clone)]
struct Plan {
    keys: Vec<Key>,
    marks: Vec<Option<Key>>,
    /// Whether the writer of each entry had just what the branch applies before it
    /// ([`Rules::knew`]).
    knew: Vec<bool>,
    wide: HashSet<DataId>,
    /// Whether an entry imports a branch as format version 1 does, without naming what it took,
    /// by the rules of version 2.
    unnamed_import: bool,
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
        knew: rules.knew(branch, history),
        wide: rules.wide_ids(history),
        unnamed_import: history
            .keys
            .iter()
            .any(|key| is_unnamed_import(rules.entry(key))),
    }
}

impl Plan {
    /// Whether the repairs of what others did apart can concern `entry`, the one at `index`.
    /// Judged by its changes, since a faulty writer can put any into a [`LogPayload::UserState`].
    fn needs_repairs(&self, index: usize, entry: &LogEntry, reg: &ModuleRegistry) -> bool {
        let (LogPayload::Changes(changes) | LogPayload::UserState(changes)) = &entry.payload else {
            return false;
        };
        entry.seen.is_some()
            && !self.knew[index]
            && changes.iter().filter_map(Change::applied).any(|(_, args)| {
                let hooks = reg.hooks(args.module);
                hooks.objects.is_some() || hooks.solves.is_some()
            })
    }

    /// Whether `change` writes to project wide data.
    fn is_wide(&self, change: &Change) -> bool {
        rules::target(change).is_some_and(|id| self.wide.contains(&id))
    }

    /// Applies the changes of `entry`, the one at `index`, written by `user`, that its `mark` says
    /// the branch applies: those to project wide data, the others or both.
    ///
    /// Which data is project wide depends on the history, but a change to data created later in
    /// the history applies nothing either way, so a snapshot at the entry holds the same state.
    #[allow(
        clippy::too_many_arguments,
        reason = "one entry of a replay, all of it"
    )]
    fn apply(
        &self,
        index: usize,
        mark: Key,
        entry: &LogEntry,
        user: Option<UserId>,
        state: &mut State,
        ctx: &Apply,
        observe: Observe<'_>,
    ) -> Result<(), ProjectViewError> {
        let (LogPayload::Changes(changes) | LogPayload::UserState(changes)) = &entry.payload else {
            return Ok(());
        };
        let seen = entry.seen.is_some();
        let ctx = &Apply {
            seen,
            by: ctx.by.filter(|_| seen && !self.knew[index]),
            ..*ctx
        };
        for (i, change) in changes.iter().enumerate() {
            let at = (entry.key(), i);
            let part = if self.is_wide(change) {
                APPLIES_WIDE
            } else {
                APPLIES_OTHER
            };
            if mark.0 & BY_RULES == 0 || mark.0 & part != 0 {
                observe(state, Observed::Before(at, change));
                apply_change(change, state, ctx, at, user)?;
                observe(state, Observed::After(at, change));
            }
        }
        remove_gone(state, ctx, entry.key(), observe)
    }
}

/// Removes what the entry at `key` set though it is gone, and what it built on something gone, as
/// the removal does after an entry before it. The rest stays.
fn remove_gone(
    state: &mut State,
    ctx: &Apply,
    key: LogKey,
    observe: Observe<'_>,
) -> Result<(), ProjectViewError> {
    let mut all = std::mem::take(&mut state.gone);
    // Removing a fillet gives the curves at its corner their points back.
    all.sort_by_key(|gone| gone.built_on);
    for gone in all {
        // The entry itself can have added what it built on.
        let there = |hooks: ObjectHooks| {
            let data = state.data.get(&gone.data);
            data.is_some_and(|data| (hooks.exists)(data, &gone.object))
        };
        let hooks = gone.removal.first().map(|args| ctx.reg.hooks(args.module));
        if gone.built_on && hooks.and_then(|hooks| hooks.objects).is_some_and(there) {
            continue;
        }
        for args in &gone.removal {
            let hooks = ctx.reg.hooks(args.module).objects;
            let (Some(hooks), Some(before)) = (hooks, state.data.get(&gone.data)) else {
                continue;
            };
            let mut takes = (hooks.takes)(before, args);
            takes.retain(|(object, _)| gone.alone || *object != gone.object);
            apply_transaction(&mut state.data, gone.data, args, ctx.reg)?;
            if let Some(by) = gone.by {
                note_taken(state, &hooks, gone.data, by, takes);
            }
        }
        observe(state, Observed::Removed(gone.data, key, &gone.object));
    }
    Ok(())
}

/// Notes the objects among `takes` that the entry at `key` took from `data`.
fn note_taken(
    state: &mut State,
    hooks: &ObjectHooks,
    data: DataId,
    key: LogKey,
    takes: Vec<TakenObject<ErasedDataTransactionArgs>>,
) {
    let after = &state.data[&data];
    let gone = takes
        .into_iter()
        .filter(|(object, went)| matches!(went, Went::To(_)) || !(hooks.exists)(after, object))
        .map(|(object, went)| {
            let (now, back) = match went {
                Went::To(now) => (Some(now), None),
                Went::Whole => (None, None),
                Went::Alone(back) => (None, Some(back)),
            };
            Taken {
                object,
                now,
                back,
                entry: key,
                by: TakenBy::Entry,
            }
        });
    let gone: Vec<Taken> = gone.collect();
    if !gone.is_empty() {
        state.taken.entry(data).or_default().extend(gone);
    }
}

/// What `branch` shows at `history` by the rules of version 2.
pub fn state_at(
    rules: &Rules,
    reg: &ModuleRegistry,
    viewer: UserId,
    branch: BranchId,
    history: &Rc<History>,
) -> Result<State, ProjectViewError> {
    observe(rules, reg, viewer, branch, history, &mut |_, _| {})
}

/// Whether `entry` copies a document.
fn makes_copy(entry: &LogEntry) -> bool {
    matches!(&entry.payload, LogPayload::Changes(changes)
        if changes.iter().any(|c| matches!(c, Change::DuplicateDocument { .. })))
}

/// What [`observe`] shows with the state.
pub enum Observed<'s> {
    /// The change about to apply.
    Before(ChangeKey, &'s Change),
    /// The change that applied.
    After(ChangeKey, &'s Change),
    /// What the entry set in this data though it is gone, or built on this object that is gone,
    /// was removed again.
    Removed(DataId, LogKey, &'s Value),
}

type Observe<'o> = &'o mut dyn FnMut(&State, Observed<'_>);

/// [`state_at`], showing `observe` each change that applies with the state before and after it.
pub fn observe(
    rules: &Rules,
    reg: &ModuleRegistry,
    viewer: UserId,
    branch: BranchId,
    history: &Rc<History>,
    observe: Observe<'_>,
) -> Result<State, ProjectViewError> {
    let sources = Sources::default();
    let ctx = Apply::new(reg, viewer, rules, &sources);
    replay_history(rules, &ctx, branch, history, observe)
}

/// [`observe`] starting from the states `ctx` holds.
fn replay_history(
    rules: &Rules,
    ctx: &Apply,
    branch: BranchId,
    history: &Rc<History>,
    observe: Observe<'_>,
) -> Result<State, ProjectViewError> {
    let plan = plan(rules, branch, history);
    let effective = rules.effective(branch, history);
    let ctx = Apply {
        by: Some(Repairs {
            reg: ctx.reg,
            rules,
            branch,
            history,
            effective: &effective,
        }),
        ..*ctx
    };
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
            let entry = rules.entry(key);
            plan.apply(index, mark, entry, user, &mut state, &ctx, observe)?;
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

/// The states of each branch the replay had just before each copy, which the source of a copy
/// starts from: a copy takes what its branch showed then. Dropped with the replay.
type Sources = RefCell<HashMap<BranchId, Line>>;

/// Something that has the [`Rules`] of a log at hand or makes them.
pub trait GivesRules {
    fn rules(&self) -> &Rules<'_>;
}

impl GivesRules for Rules<'_> {
    fn rules(&self) -> &Rules<'_> {
        self
    }
}

/// The rules of a log, which take a walk over all of it, made once something reads them.
struct LateRules<'l> {
    log: &'l [LogEntry],
    reg: &'l ModuleRegistry,
    rules: OnceCell<Rules<'l>>,
    /// The history at the tip with the entries a branch applies there.
    tip: OnceCell<(Rc<History>, Rc<BTreeSet<LogKey>>)>,
}

impl<'l> LateRules<'l> {
    const fn new(log: &'l [LogEntry], reg: &'l ModuleRegistry) -> Self {
        Self {
            log,
            reg,
            rules: OnceCell::new(),
            tip: OnceCell::new(),
        }
    }

    /// The repairs of `branch`, the same one at each call, at the end of the log.
    fn repairs(&self, branch: BranchId) -> Repairs<'_> {
        let rules = self.rules();
        let (history, effective) = self.tip.get_or_init(|| {
            let history = rules.up_to(Upto::Tip);
            let effective = rules.effective(branch, &history);
            (history, effective)
        });
        Repairs {
            reg: self.reg,
            rules,
            branch,
            history,
            effective,
        }
    }
}

impl GivesRules for LateRules<'_> {
    fn rules(&self) -> &Rules<'_> {
        self.rules.get_or_init(|| Rules::new(self.log, self.reg))
    }
}

/// What applying a change reads besides the state.
#[derive(Clone, Copy)]
struct Apply<'a> {
    reg: &'a ModuleRegistry,
    /// The user the view is built for, whose user state applies after that of `local`.
    viewer: UserId,
    /// The rules of the log, which places and copies of a log of version 2 read.
    rules: &'a dyn GivesRules,
    sources: &'a Sources,
    /// The repairs of what was written apart, `None` for an entry they don't concern.
    by: Option<Repairs<'a>>,
    /// Whether the entry records what its writer had seen, so the repairs act on it.
    seen: bool,
}

impl<'a> Apply<'a> {
    const fn new(
        reg: &'a ModuleRegistry,
        viewer: UserId,
        rules: &'a dyn GivesRules,
        sources: &'a Sources,
    ) -> Self {
        Self {
            reg,
            viewer,
            rules,
            sources,
            by: None,
            seen: false,
        }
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

/// Applies the transaction `args` of the change at `at` to the persistent data `id`, as the
/// repairs leave it.
fn transact(
    state: &mut State,
    ctx: &Apply,
    at: ChangeKey,
    id: DataId,
    args: &ErasedDataTransactionArgs,
) -> Result<(), ProjectViewError> {
    let Some(hooks) = ctx.reg.hooks(args.module).objects.filter(|_| ctx.seen) else {
        return apply_transaction(&mut state.data, id, args, ctx.reg);
    };
    let key = at.0;
    let Some(before) = state.data.get(&id) else {
        return Ok(());
    };
    let Some(by) = ctx.by else {
        let unknown = match (hooks.naming)(args) {
            Some(Naming::Renames { from: name, .. } | Naming::Drops { name, .. }) => {
                !(hooks.named)(before).contains(&name)
            }
            _ => false,
        };
        if unknown {
            return Ok(());
        }
        return apply_taking(state, ctx, &hooks, at, id, args, true);
    };
    // The entry itself can have put it there again.
    let again = |state: &State, object: &Value| {
        let mut gone = state.gone.iter();
        gone.any(|gone| gone.data == id && gone.object == *object)
    };
    let args = match by.repair(state, &hooks, at, id, args) {
        Repaired::Applies(repaired) => {
            if let Some((asked, now)) = by.numbered(state, &hooks, at, id, args) {
                state.reports.push(ViewReport::NameNumbered {
                    entry: key,
                    data: id,
                    asked,
                    now,
                });
            }
            repaired
        }
        Repaired::Several(all) => {
            for args in &all {
                apply_solving(state, ctx, &key, id, args, true)?;
            }
            return Ok(());
        }
        Repaired::Nothing => {
            // What goes to the same place later comes after the one that stands there.
            let put = (hooks.puts)(before, args);
            state.shift(id, key, put.map(|put| (put.object, put.next)));
            return Ok(());
        }
        Repaired::Around(args, object, entry, (first, after)) => {
            if !again(state, &object) {
                // One made again since is another one, which stays as it is.
                if (hooks.exists)(before, &object) {
                    return Ok(());
                }
                for args in &first {
                    apply_transaction(&mut state.data, id, args, ctx.reg)?;
                }
                if !after.is_empty() {
                    state.unset.push((id, object.clone(), key));
                    state.gone.push(Gone {
                        data: id,
                        object,
                        removal: after,
                        by: Some(entry),
                        built_on: false,
                        alone: true,
                    });
                }
            }
            args
        }
        Repaired::Gone(object, by, removal) => {
            if removal.is_empty() || ((hooks.exists)(before, &object) && !again(state, &object)) {
                return Ok(());
            }
            state.unset.push((id, object.clone(), key));
            state.gone.push(Gone {
                data: id,
                object,
                removal,
                by,
                built_on: false,
                alone: false,
            });
            Cow::Borrowed(args)
        }
    };
    let as_written = matches!(args, Cow::Borrowed(_));
    apply_taking(state, ctx, &hooks, at, id, &args, as_written)
}

/// Applies `args` to the data `id`, noting what it builds on and takes, and what it puts at a
/// place when it applies as written.
fn apply_taking(
    state: &mut State,
    ctx: &Apply,
    hooks: &ObjectHooks,
    at: ChangeKey,
    id: DataId,
    args: &ErasedDataTransactionArgs,
    as_written: bool,
) -> Result<(), ProjectViewError> {
    let key = at.0;
    let before = &state.data[&id];
    if let Some(by) = ctx.by {
        for (object, removal) in (hooks.builds_on)(args) {
            if !(hooks.exists)(before, &object) && by.is_gone(state, at, id, &object) {
                state.gone.push(Gone {
                    data: id,
                    by: by.removed_by(at, id, &object),
                    object,
                    removal,
                    built_on: true,
                    alone: false,
                });
            }
        }
    }
    let takes = (hooks.takes)(before, args);
    let place = (hooks.puts)(before, args);
    apply_solving(state, ctx, &key, id, args, !as_written)?;
    note_taken(state, hooks, id, key, takes);
    if let (Some(put), Some(by)) = (&place, ctx.by) {
        if let Some(vain) = by.moved_in_vain(state, hooks, &key, id, args, put) {
            state.taken.entry(id).or_default().push(vain);
        }
    }
    let stands = |put: &Put| (hooks.exists)(&state.data[&id], &put.object);
    let put = place.filter(|put| as_written && stands(put));
    state.shift(id, key, put.map(|put| (put.at, put.object)));
    Ok(())
}

/// Applies `args` of the entry at `key` to the data `id`, marking the parts it changes that were
/// solved for something else. `rewritten` tells that the entry holds other `args`.
fn apply_solving(
    state: &mut State,
    ctx: &Apply,
    key: &LogKey,
    id: DataId,
    args: &ErasedDataTransactionArgs,
    rewritten: bool,
) -> Result<(), ProjectViewError> {
    let solves = ctx
        .by
        .and_then(|by| Some((by, ctx.reg.hooks(args.module).solves?)));
    let apart = solves.map(|(by, hooks)| {
        let apart = by.solved_apart(state, &hooks, key, id, args, rewritten);
        (hooks, apart)
    });
    apply_transaction(&mut state.data, id, args, ctx.reg)?;
    if let (Some((hooks, apart)), Some(data)) = (apart, state.data.get_mut(&id)) {
        for part in &apart {
            (hooks.solve_again)(Arc::make_mut(data), part);
        }
    }
    Ok(())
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

/// Applies a single `Change`, the one at `at`, written by `user`, to the in-progress view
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
    at: ChangeKey,
    user: Option<UserId>,
) -> Result<(), ProjectViewError> {
    let (reg, key) = (ctx.reg, at.0);
    // The placement reads what the writer had seen, so only entries that record it take part.
    let placing = ctx.seen.then_some(ctx.rules);
    if placing.is_some_and(|rules| places::apply(state, rules, key, change)) {
        return Ok(());
    }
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
            if let Some(rules) = placing {
                places::place(state, rules, key, *id, path);
            }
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
            let new_name = if new_name.is_empty() && placing.is_some() {
                "Untitled"
            } else {
                new_name
            };
            if let Some(document) = state.documents.get_mut(id) {
                document.path = document
                    .path
                    .as_ref()
                    .map(|path| path.with_name(new_name))
                    .or_else(|| Path::new(format!("/{}", Path::escape(new_name))).ok());
            }
            let path = state.documents.get(id).and_then(|d| d.path.clone());
            if let Some(path) = path.filter(|_| placing.is_some()) {
                places::settle_name(state, key, *id, path);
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
        Change::Transaction { id, args } => transact(state, ctx, at, *id, args)?,
        Change::Resolve { kind, id, args, .. } => {
            if kind != crate::oplog::FIELD {
                state.reports.push(ViewReport::UnknownKind {
                    entry: key,
                    kind: kind.clone(),
                });
            } else if let (Some(id), Some(args)) = (id, args) {
                transact(state, ctx, at, *id, args)?;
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
    let rules = ctx.rules.rules();
    let history = rules.reached(copy.taken);
    let src = replay_history(rules, ctx, copy.branch, &history, &mut |_, _| {})?;
    let Some(src_doc) = src.documents.get(&copy.source) else {
        state.reports.push(ViewReport::MissingSource {
            entry: key,
            document: copy.source,
        });
        return Ok(());
    };
    let named: HashMap<DataId, DataId> = copy.named.iter().copied().collect();
    let root = rules.index.root_among(&history.keys).or(rules.root);
    let document = (copy.source, src_doc);
    let ids = crate::copying::ids_in_copy(document, copy.document, &named, &src.fixed, root);
    let Some(ids) = ids else {
        state.reports.push(ViewReport::IncompleteCopy {
            entry: key,
            document: copy.source,
        });
        return Ok(());
    };
    for old in &src_doc.data {
        let Some(d) = src.data.get(old) else {
            continue;
        };
        let d = crate::copying::copied(d, &ids, ctx.reg);
        let new = ids[old];
        state.forget_user(new);
        if let Some((_, purpose)) = src.fixed.get(old) {
            state
                .fixed
                .insert(new, (Some(copy.document), purpose.clone()));
        }
        if let Some(hooks) = ctx.reg.hooks(d.module).objects {
            state.copied.insert(new, (key, (hooks.named)(&d)));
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
    if ctx.seen {
        places::place(state, rules, key, copy.document, copy.path);
    }
    Ok(())
}
