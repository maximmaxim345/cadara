//! What a branch shows at a history, by the rules of `docs/specs/history-semantics.md`: the
//! routes by which each session reaches a branch, the walk of Undo and Redo in each session, the
//! effective entries and the project wide data.

use crate::branch::BranchId;
use crate::graph::Index;
use crate::history::LogKey;
use crate::module_data::ModuleRegistry;
use crate::names::{ChangeKey, Names};
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::reach::{Line, Marked, Marks, Reach, Seen};
use crate::replay::Upto;
use crate::user::{SessionId, UserId};
use crate::{resolve, DataId};
use serde_json::Value;
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// A history: a set of entries holding every entry its entries name.
#[derive(Debug)]
pub struct History {
    pub keys: BTreeSet<LogKey>,
    /// The clocks of each session's entries in it, sorted.
    pub sessions: BTreeMap<SessionId, Rc<Vec<u64>>>,
    pub id: blake3::Hash,
}

impl History {
    fn new(keys: BTreeSet<LogKey>) -> Rc<Self> {
        let mut sessions: BTreeMap<SessionId, Vec<u64>> = BTreeMap::new();
        let mut hasher = blake3::Hasher::new();
        for key in &keys {
            sessions.entry(key.session).or_default().push(key.lamport);
            hasher.update(&key.lamport.to_le_bytes());
            hasher.update(key.session.uuid().as_bytes());
        }
        Rc::new(Self {
            keys,
            sessions: sessions
                .into_iter()
                .map(|(s, clocks)| (s, Rc::new(clocks)))
                .collect(),
            id: hasher.finalize(),
        })
    }

    pub fn contains(&self, key: &LogKey) -> bool {
        self.keys.contains(key)
    }
}

/// How one route brings a session into a branch: its entries in `clocks`, below the clock
/// `bound` of a merge of format version 1 (`u64::MAX` for every other route).
#[derive(Clone, Debug)]
struct Route {
    clocks: Rc<Vec<u64>>,
    bound: u64,
}

type Routes = BTreeMap<SessionId, Vec<Route>>;

/// A branch at a history, as one import or the view reaches it, with the clock bound of a merge
/// of format version 1.
type Context = (BranchId, Rc<History>, u64);

/// The changes that touch an object, in key order.
type Touches = Rc<Vec<(ChangeKey, Touch)>>;

#[derive(Default)]
struct Memo {
    walk: HashMap<(SessionId, blake3::Hash), Rc<BTreeSet<u64>>>,
    effective: HashMap<(BranchId, blake3::Hash), Rc<BTreeSet<LogKey>>>,
    reached: HashMap<Vec<LogKey>, Rc<History>>,
    touches: HashMap<(DataId, String), Touches>,
    names: HashMap<(DataId, Option<LogKey>), Rc<Names>>,
    removals: HashMap<DataId, Rc<Vec<LogKey>>>,
    solving: HashMap<DataId, Rc<Solving>>,
    applied: HashMap<(BranchId, blake3::Hash), Rc<Vec<u32>>>,
}

/// The entries that change something a solve reads or places, by the text of what
/// [`SolvesParts::changes`](crate::SolvesParts::changes) names.
type Solving = HashMap<String, Changing>;

/// The entries that change one thing in key order, `marks` when [`Reach`] can tell what their
/// writers had.
struct Changing {
    keys: Vec<LogKey>,
    marks: Option<Marks>,
}

/// What an entry does to an object: adds it, sets it, which adds a missing one, drops it, or
/// moves the place it stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Adds,
    Sets,
    Drops,
    Moves,
}

/// The entries of a log with what the rules read of them. Every result is a function of these
/// entries alone.
pub struct Rules<'a> {
    pub index: Index<'a>,
    /// The starts of each session by clock, each with its user and branch. The lowest declares.
    starts: HashMap<SessionId, BTreeMap<u64, (UserId, BranchId)>>,
    merges_into: HashMap<BranchId, BTreeSet<LogKey>>,
    reg: &'a ModuleRegistry,
    /// The root of fixed ids the log records.
    pub root: Option<uuid::Uuid>,
    /// What each writer had, told from counts, `None` for a log that needs the whole histories.
    reach: OnceCell<Option<Reach>>,
    memo: RefCell<Memo>,
}

impl<'a> Rules<'a> {
    pub fn new(log: &'a [LogEntry], reg: &'a ModuleRegistry) -> Self {
        let mut starts: HashMap<SessionId, BTreeMap<u64, (UserId, BranchId)>> = HashMap::new();
        let mut merges_into: HashMap<BranchId, BTreeSet<LogKey>> = HashMap::new();
        for entry in log {
            match &entry.payload {
                LogPayload::NewSession { user, branch, .. } => {
                    starts
                        .entry(entry.session)
                        .or_default()
                        .insert(entry.lamport, (*user, *branch));
                }
                LogPayload::MergeBranch { into, .. } => {
                    merges_into.entry(*into).or_default().insert(entry.key());
                }
                _ => {}
            }
        }
        Self {
            index: Index::new(log),
            starts,
            merges_into,
            reg,
            root: crate::graph::recorded_root(log),
            reach: OnceCell::new(),
            memo: RefCell::default(),
        }
    }

    fn declared(&self, session: SessionId) -> Option<&(UserId, BranchId)> {
        self.starts.get(&session)?.values().next()
    }

    /// The branch a session declares: that of its start with the lowest key.
    pub fn branch_of(&self, session: SessionId) -> Option<BranchId> {
        self.declared(session).map(|(_, b)| *b)
    }

    /// The user a session declares: that of its start with the lowest key.
    pub fn user_of(&self, session: SessionId) -> Option<UserId> {
        self.declared(session).map(|(u, _)| *u)
    }

    pub fn entry(&self, key: &LogKey) -> &'a LogEntry {
        self.index.entries[key]
    }

    /// Every entry `upto` reads.
    pub fn up_to(&self, upto: Upto) -> Rc<History> {
        History::new(
            self.index
                .entries
                .keys()
                .filter(|k| upto.admits_key(**k))
                .copied()
                .collect(),
        )
    }

    /// The history `heads` reach.
    pub fn reached(&self, heads: &[LogKey]) -> Rc<History> {
        if let Some(h) = self.memo.borrow().reached.get(heads) {
            return Rc::clone(h);
        }
        let counted = self
            .reach()
            .and_then(|reach| reach.reached(&self.index, heads));
        let history = History::new(counted.unwrap_or_else(|| self.index.reached(heads)));
        self.memo
            .borrow_mut()
            .reached
            .insert(heads.to_vec(), Rc::clone(&history));
        history
    }

    /// The history the writer of `key` had: what its names reach.
    pub fn history_of(&self, key: &LogKey) -> Rc<History> {
        self.reached(&self.index.names(self.entry(key)))
    }

    fn reach(&self) -> Option<&Reach> {
        self.reach
            .get_or_init(|| Reach::new(&self.index, |session| self.branch_of(session)))
            .as_ref()
    }

    /// Whether the writer of `later` had the changes at `earlier` as input: their branch applied
    /// them at the history they had.
    pub fn used(&self, earlier: &LogKey, later: &LogKey) -> bool {
        if !matches!(
            self.entry(earlier).payload,
            LogPayload::Changes(_) | LogPayload::UserState(_)
        ) {
            return false;
        }
        if let Some(reach) = self.reach() {
            return reach.used(earlier, later);
        }
        let Some(branch) = self.branch_of(later.session) else {
            return false;
        };
        let history = self.history_of(later);
        history.contains(earlier) && self.effective(branch, &history).contains(earlier)
    }

    /// The entries at `keys`, which hold changes and are sorted, to ask often which of them the
    /// writers of others had.
    pub fn between(&self, keys: Vec<LogKey>) -> Between<'_> {
        let line = self.reach().map(|reach| (reach, reach.line(keys.iter())));
        Between {
            rules: self,
            line,
            keys,
        }
    }

    /// Adds the entry at `key`, higher than all in `marked`, for [`Rules::seen`].
    pub fn mark(&self, marked: &mut Marked, key: &LogKey) {
        if let Some(reach) = self.reach() {
            reach.mark(marked, key);
        }
    }

    /// The same for any two writers who [`used`](Rules::used) the same of the entries `marked`.
    pub fn seen(&self, marked: &Marked, key: &LogKey) -> Option<Seen> {
        self.reach()?.seen(marked, key)
    }

    /// For each entry of `history`, whether its writer had just the changes `branch` applies
    /// before it, so no rule for what others did apart concerns it.
    pub fn knew(&self, branch: BranchId, history: &History) -> Vec<bool> {
        self.reach().map_or_else(
            || vec![false; history.keys.len()],
            |reach| reach.knew(branch, history),
        )
    }

    /// The clocks of the `Changes` and merges of `session` active after its entries `clocks`.
    pub fn walk(&self, session: SessionId, clocks: &[u64]) -> Rc<BTreeSet<u64>> {
        let mut hasher = blake3::Hasher::new();
        for c in clocks {
            hasher.update(&c.to_le_bytes());
        }
        let memo_key = (session, hasher.finalize());
        if let Some(w) = self.memo.borrow().walk.get(&memo_key) {
            return Rc::clone(w);
        }
        let entries: Vec<&LogEntry> = clocks
            .iter()
            .map(|&lamport| self.entry(&LogKey { lamport, session }))
            .collect();
        let active: BTreeSet<u64> = resolve::per_session_active_set(&entries)
            .into_iter()
            .map(|i| entries[i].lamport)
            .collect();
        let w = Rc::new(active);
        self.memo.borrow_mut().walk.insert(memo_key, Rc::clone(&w));
        w
    }

    fn open(
        &self,
        ctx: Context,
        contexts: &mut Vec<Context>,
        opened: &mut HashSet<(BranchId, blake3::Hash, u64)>,
        routes: &mut Routes,
        pending: &mut BTreeMap<LogKey, Vec<usize>>,
    ) {
        let (branch, history, bound) = &ctx;
        if !opened.insert((*branch, history.id, *bound)) {
            return;
        }
        for (s, clocks) in &history.sessions {
            if self.branch_of(*s) == Some(*branch) {
                routes.entry(*s).or_default().push(Route {
                    clocks: Rc::clone(clocks),
                    bound: *bound,
                });
            }
        }
        for key in self.merges_into.get(branch).into_iter().flatten() {
            if history.contains(key) && key.lamport < *bound {
                pending.entry(*key).or_default().push(contexts.len());
            }
        }
        contexts.push(ctx);
    }

    /// The routes by which each session reaches `branch` at `history`. Imports are decided from
    /// the newest down: an import counts when it is active in the walk of its session at the
    /// furthest position any route so far includes (1.3A for imports).
    fn routes(&self, branch: BranchId, history: &Rc<History>) -> Routes {
        let mut contexts: Vec<Context> = Vec::new();
        let mut opened = HashSet::new();
        let mut routes = Routes::new();
        let mut pending: BTreeMap<LogKey, Vec<usize>> = BTreeMap::new();
        self.open(
            (branch, Rc::clone(history), u64::MAX),
            &mut contexts,
            &mut opened,
            &mut routes,
            &mut pending,
        );
        while let Some((m, found)) = pending.pop_last() {
            let s = m.session;
            let mut furthest: BTreeSet<u64> = BTreeSet::new();
            for route in routes.get(&s).into_iter().flatten() {
                furthest.extend(route.clocks.iter().copied());
            }
            for &i in &found {
                if let Some(clocks) = contexts[i].1.sessions.get(&s) {
                    furthest.extend(clocks.iter().copied());
                }
            }
            let furthest: Vec<u64> = furthest.into_iter().collect();
            if !self.walk(s, &furthest).contains(&m.lamport) {
                continue;
            }
            let LogPayload::MergeBranch { from, taken, .. } = &self.entry(&m).payload else {
                unreachable!("only merges wait to be decided");
            };
            let next: Vec<Context> = taken.as_ref().map_or_else(
                || {
                    found
                        .iter()
                        .map(|&i| (*from, Rc::clone(&contexts[i].1), m.lamport))
                        .collect()
                },
                |heads| vec![(*from, self.reached(heads), u64::MAX)],
            );
            for ctx in next {
                self.open(ctx, &mut contexts, &mut opened, &mut routes, &mut pending);
            }
        }
        routes
    }

    /// [`Rules::effective`] from the routes into `branch`, which every log has.
    fn effective_by_routes(&self, branch: BranchId, history: &Rc<History>) -> BTreeSet<LogKey> {
        let mut keys = BTreeSet::new();
        for (s, rs) in self.routes(branch, history) {
            let mut furthest: BTreeSet<u64> = BTreeSet::new();
            for route in &rs {
                furthest.extend(route.clocks.iter().copied());
            }
            let furthest: Vec<u64> = furthest.into_iter().collect();
            let walk = self.walk(s, &furthest);
            for &c in &furthest {
                let covered = rs
                    .iter()
                    .any(|r| c < r.bound && r.clocks.binary_search(&c).is_ok());
                if !covered {
                    continue;
                }
                let key = LogKey {
                    lamport: c,
                    session: s,
                };
                match self.entry(&key).payload {
                    LogPayload::Changes(_) if walk.contains(&c) => {
                        keys.insert(key);
                    }
                    LogPayload::UserState(_) => {
                        keys.insert(key);
                    }
                    _ => {}
                }
            }
        }
        keys
    }

    /// The `Changes` and user state entries `branch` applies at `history`. A session counts
    /// once, at the furthest position any of its routes includes, with the Undo up to there.
    /// User state counts wherever a route covers it.
    pub fn effective(&self, branch: BranchId, history: &Rc<History>) -> Rc<BTreeSet<LogKey>> {
        let memo_key = (branch, history.id);
        if let Some(e) = self.memo.borrow().effective.get(&memo_key) {
            return Rc::clone(e);
        }
        let counted = self
            .reach()
            .and_then(|reach| reach.effective(&self.index, branch, history));
        let keys = counted.unwrap_or_else(|| self.effective_by_routes(branch, history));
        let keys = Rc::new(keys);
        self.memo
            .borrow_mut()
            .effective
            .insert(memo_key, Rc::clone(&keys));
        keys
    }

    /// The changes that touch `object` of `data`, in key order.
    pub fn touches(&self, reg: &ModuleRegistry, data: DataId, object: &Value) -> Touches {
        let memo_key = (data, object.to_string());
        if let Some(touches) = self.memo.borrow().touches.get(&memo_key) {
            return Rc::clone(touches);
        }
        let mut touches = Vec::new();
        for (key, entry) in &self.index.entries {
            let LogPayload::Changes(changes) = &entry.payload else {
                continue;
            };
            for (i, change) in changes.iter().enumerate() {
                let at = (*key, i);
                match change {
                    Change::CreateData { id, .. } | Change::EnsureData { id, .. }
                        if *id == data && object.is_null() =>
                    {
                        touches.push((at, Touch::Adds));
                    }
                    Change::DuplicateDocument { data: copies, .. }
                        if object.is_null() && copies.iter().any(|(_, copy)| *copy == data) =>
                    {
                        touches.push((at, Touch::Adds));
                    }
                    Change::DeleteData(id) if *id == data && object.is_null() => {
                        touches.push((at, Touch::Drops));
                    }
                    _ => {}
                }
                let Some((_, args)) = change.applied().filter(|(id, _)| *id == data) else {
                    continue;
                };
                let Some(hooks) = reg.hooks(args.module).objects else {
                    continue;
                };
                for (objects, touch) in [
                    (hooks.drops, Touch::Drops),
                    (hooks.moves, Touch::Moves),
                    (hooks.adds, Touch::Adds),
                    (hooks.sets, Touch::Sets),
                ] {
                    if objects(args).contains(object) {
                        touches.push((at, touch));
                    }
                }
            }
        }
        let touches = Rc::new(touches);
        self.memo
            .borrow_mut()
            .touches
            .insert(memo_key, Rc::clone(&touches));
        touches
    }

    /// The entries that change what a solve of a part of `data` reads or places.
    fn solving(&self, reg: &ModuleRegistry, data: DataId) -> Rc<Solving> {
        if let Some(solving) = self.memo.borrow().solving.get(&data) {
            return Rc::clone(solving);
        }
        let mut solving: HashMap<String, Vec<LogKey>> = HashMap::new();
        for (key, entry) in &self.index.entries {
            let LogPayload::Changes(changes) = &entry.payload else {
                continue;
            };
            let applied = changes.iter().filter_map(Change::applied);
            for (_, args) in applied.filter(|(id, _)| *id == data) {
                let Some(hooks) = reg.hooks(args.module).solves else {
                    continue;
                };
                for object in (hooks.changes)(args) {
                    let keys = solving.entry(object.to_string()).or_default();
                    if keys.last() != Some(key) {
                        keys.push(*key);
                    }
                }
            }
        }
        let reach = self.reach();
        let solving = solving.into_iter().map(|(object, keys)| {
            let marks = reach.map(|reach| reach.marks(&keys));
            (object, Changing { keys, marks })
        });
        let solving = Rc::new(solving.collect::<Solving>());
        let mut memo = self.memo.borrow_mut();
        memo.solving.insert(data, Rc::clone(&solving));
        solving
    }

    /// Whether the writer of `key` had other entries that change `object` of `data` than those
    /// `branch` applies before it at `history`.
    pub fn solved_other(
        &self,
        reg: &ModuleRegistry,
        (data, object): (DataId, &Value),
        key: &LogKey,
        (branch, history): (BranchId, &Rc<History>),
    ) -> bool {
        let solving = self.solving(reg, data);
        let Some(changing) = solving.get(&object.to_string()) else {
            return false;
        };
        if let Some((reach, marks)) = self.reach().zip(changing.marks.as_ref()) {
            let memo_key = (branch, history.id);
            let applied = self.memo.borrow().applied.get(&memo_key).cloned();
            let applied = applied.unwrap_or_else(|| {
                let applied = Rc::new(reach.applied_at(branch, history));
                let mut memo = self.memo.borrow_mut();
                memo.applied.insert(memo_key, Rc::clone(&applied));
                applied
            });
            return !reach.had_just(marks, key, &applied);
        }
        let effective = self.effective(branch, history);
        let mut earlier = changing.keys.iter().take_while(|earlier| *earlier < key);
        earlier.any(|earlier| effective.contains(earlier) != self.used(earlier, key))
    }

    /// The entries that drop an object of `data` or set one, which can take others along, in key
    /// order.
    pub fn removals(&self, reg: &ModuleRegistry, data: DataId) -> Rc<Vec<LogKey>> {
        if let Some(removals) = self.memo.borrow().removals.get(&data) {
            return Rc::clone(removals);
        }
        let removes = |change: &Change| {
            let applied = change.applied().filter(|(id, _)| *id == data);
            applied.is_some_and(|(_, args)| {
                let hooks = reg.hooks(args.module).objects;
                hooks.is_some_and(|h| !(h.drops)(args).is_empty() || !(h.sets)(args).is_empty())
            })
        };
        let entries = self.index.entries.iter();
        let removals = entries.filter(|(_, entry)| match &entry.payload {
            LogPayload::Changes(changes) => changes.iter().any(removes),
            _ => false,
        });
        let removals = Rc::new(removals.map(|(key, _)| *key).collect());
        self.memo
            .borrow_mut()
            .removals
            .insert(data, Rc::clone(&removals));
        removals
    }

    /// The [`Names`] in `data`, which `copied` lists with the entry that made it for a copy.
    pub fn names(
        &self,
        reg: &ModuleRegistry,
        data: DataId,
        copied: Option<&(LogKey, Vec<String>)>,
    ) -> Rc<Names> {
        // A copy that is undone for one branch is there for another.
        let memo_key = (data, copied.map(|(entry, _)| *entry));
        if let Some(names) = self.memo.borrow().names.get(&memo_key) {
            return Rc::clone(names);
        }
        let names = Rc::new(Names::new(self, reg, data, copied));
        self.memo
            .borrow_mut()
            .names
            .insert(memo_key, Rc::clone(&names));
        names
    }

    /// The ids of project wide data created inside `history`.
    pub fn wide_ids(&self, history: &History) -> HashSet<DataId> {
        let mut out = HashSet::new();
        for key in &history.keys {
            if let LogPayload::Changes(changes) = &self.entry(key).payload {
                out.extend(wide_created(changes, self.reg));
            }
        }
        out
    }

    /// The entries whose changes to project wide data apply at `history`: the `Changes` active
    /// in the walk of their session there, and all user state.
    pub fn wide_active(&self, history: &History) -> HashSet<LogKey> {
        let mut out = HashSet::new();
        for (s, clocks) in &history.sessions {
            let walk = self.walk(*s, clocks);
            for &c in clocks.iter() {
                let key = LogKey {
                    lamport: c,
                    session: *s,
                };
                match self.entry(&key).payload {
                    LogPayload::Changes(_) if walk.contains(&c) => {
                        out.insert(key);
                    }
                    LogPayload::UserState(_) => {
                        out.insert(key);
                    }
                    _ => {}
                }
            }
        }
        out
    }
}

/// The project wide data `changes` create.
pub fn wide_created<'a>(
    changes: &'a [Change],
    reg: &'a ModuleRegistry,
) -> impl Iterator<Item = DataId> + 'a {
    let wide = |module| reg.0.get(module).is_some_and(|m| m.hooks.project_wide);
    changes.iter().filter_map(move |change| match change {
        Change::CreateData { id, module, .. } | Change::EnsureData { id, module, .. } => {
            wide(module).then_some(*id)
        }
        _ => None,
    })
}

/// Some entries of a log, by their place among them in key order.
pub struct Between<'a> {
    rules: &'a Rules<'a>,
    keys: Vec<LogKey>,
    line: Option<(&'a Reach, Line)>,
}

impl Between<'_> {
    /// Whether the writer of `later` had `earlier` as input, see [`Rules::used`].
    pub fn used(&self, earlier: usize, later: usize) -> bool {
        self.line.as_ref().map_or_else(
            || self.rules.used(&self.keys[earlier], &self.keys[later]),
            |(reach, line)| reach.had_in(line, earlier, later),
        )
    }

    /// For each entry, whether another can be apart from it, neither writer having seen the
    /// other one.
    pub fn apart(&self) -> Vec<bool> {
        self.line.as_ref().map_or_else(
            || vec![true; self.keys.len()],
            |(reach, line)| reach.apart_in(line),
        )
    }
}

/// The data a change writes to, for telling project wide data apart.
pub const fn target(change: &Change) -> Option<DataId> {
    match change {
        Change::CreateData { id, .. }
        | Change::EnsureData { id, .. }
        | Change::DeleteData(id)
        | Change::MoveData { id, .. }
        | Change::Transaction { id, .. }
        | Change::UserTransaction { id, .. } => Some(*id),
        Change::Resolve { id, .. } => *id,
        Change::CreateDocument { .. }
        | Change::DeleteDocument(_)
        | Change::RenameDocument { .. }
        | Change::MoveDocument { .. }
        | Change::MoveFolder { .. }
        | Change::CreateFolder(_)
        | Change::DeleteFolder(_)
        | Change::AddAttachment(_)
        | Change::DuplicateDocument { .. } => None,
    }
}
