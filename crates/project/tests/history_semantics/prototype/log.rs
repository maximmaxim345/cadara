//! The entries a peer holds and what a branch shows at a history: routes, the walk of Undo and
//! Redo in each session, the effective entries and the state they build.

use super::entry::{Branch, Cut, DataId, DocId, Entry, Key, Op, Payload, Sid, Value, LOCAL, MAIN};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// How far one route brings a session into a branch: entries up to `pos`, below the clock
/// `bound` of a merge written before frozen history (`u64::MAX` for every other route).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    pub pos: u64,
    pub bound: u64,
}

pub type Routes = BTreeMap<Sid, Vec<Route>>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Document {
    pub path: String,
    /// The name a rename gave, `None` while the document keeps the name of its path.
    pub name: Option<String>,
    pub primary: DataId,
    pub data: Vec<DataId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Data {
    pub module: String,
    pub owner: Option<DocId>,
    pub purpose: Option<String>,
    pub fields: BTreeMap<String, Value>,
    /// The user state written to this data, in key order, each with the user who wrote it.
    pub user: Vec<(String, Op)>,
}

impl Data {
    /// The user state `viewer` sees: every change written as `LOCAL` applied, then every change
    /// of the viewer, each in key order, so the viewer starts from the state of the builds before
    /// user ids and its own changes act on it.
    pub fn user_view(&self, viewer: &str) -> BTreeMap<String, Value> {
        let mut view = BTreeMap::new();
        let local = self.user.iter().filter(|(u, _)| u == LOCAL);
        let own = self
            .user
            .iter()
            .filter(|(u, _)| u == viewer && viewer != LOCAL);
        for (_, op) in local.chain(own) {
            match op {
                Op::Set { field, value, .. } => {
                    view.insert(field.clone(), value.clone());
                }
                Op::Record { field, text, .. } => {
                    let now = append(view.get(field), text);
                    view.insert(field.clone(), now);
                }
                Op::Unset { field, .. } => {
                    view.remove(field);
                }
                Op::Forget { field, text, .. } => forget(&mut view, field, text),
                _ => {}
            }
        }
        view
    }
}

/// What a branch shows at a history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub documents: BTreeMap<DocId, Document>,
    pub data: BTreeMap<DataId, Data>,
    /// Changes that could not apply, in replay order.
    pub reports: Vec<String>,
}

impl State {
    pub fn value(&self, data: &str, field: &str) -> Option<&Value> {
        self.data.get(data)?.fields.get(field)
    }

    /// The number a field shows, following expressions.
    pub fn number(&self, data: &str, field: &str) -> Option<i64> {
        let mut field = field.to_string();
        for _ in 0..8 {
            match self.value(data, &field)? {
                Value::Num(n) => return Some(*n),
                Value::Expr(name) => field.clone_from(name),
                Value::Text(_) | Value::Ref(_) => return None,
            }
        }
        None
    }
}

#[derive(Default)]
struct Memo {
    history: HashMap<Key, Rc<Cut>>,
    walk: HashMap<(Sid, u64), Rc<BTreeSet<u64>>>,
    routes: HashMap<(Branch, Cut), Rc<Routes>>,
    effective: HashMap<(Branch, Cut), Rc<Vec<Key>>>,
    state: HashMap<(Branch, Cut), Rc<State>>,
}

/// The entries a peer has exposed. Every result is a function of these entries alone.
#[derive(Default)]
pub struct Log {
    entries: BTreeMap<Key, Entry>,
    /// The session starts of each session by clock, each with its user and branch. The lowest
    /// declares the session.
    sessions: BTreeMap<Sid, BTreeMap<u64, (String, Branch)>>,
    /// The keys of each session's entries, in clock order.
    by_session: BTreeMap<Sid, BTreeSet<u64>>,
    /// The merges into each branch.
    merges_into: BTreeMap<Branch, BTreeSet<Key>>,
    /// The roots recorded, by the key of the session start recording each.
    roots: BTreeMap<Key, String>,
    memo: RefCell<Memo>,
}

impl Clone for Log {
    fn clone(&self) -> Self {
        Self {
            entries: self.entries.clone(),
            sessions: self.sessions.clone(),
            by_session: self.by_session.clone(),
            merges_into: self.merges_into.clone(),
            roots: self.roots.clone(),
            memo: RefCell::default(),
        }
    }
}

/// Modules whose data is project wide: every branch shows it, built from the entries of every
/// branch.
pub const WIDE_MODULES: &[&str] = &["branches"];

/// The data a change writes to, for telling project wide data apart.
const fn target(op: &Op) -> Option<&DataId> {
    match op {
        Op::CreateData { id, .. } | Op::EnsureData { id, .. } | Op::DeleteData(id) => Some(id),
        Op::Set { data, .. }
        | Op::Add { data, .. }
        | Op::Record { data, .. }
        | Op::Unset { data, .. }
        | Op::Forget { data, .. }
        | Op::Resolve { data, .. } => Some(data),
        Op::Pin { pin, .. } => Some(pin),
        Op::CreateDocument { .. }
        | Op::DeleteDocument(_)
        | Op::RenameDocument { .. }
        | Op::Duplicate { .. } => None,
    }
}

/// A branch at a history, as one import or the view reaches it, with the clock bound of a merge
/// written before frozen history.
type Context = (Branch, Cut, u64);

/// Removes the line `text` of `field`, and the field once no line is left.
fn forget(fields: &mut BTreeMap<String, Value>, field: &str, text: &str) {
    if let Some(Value::Text(t)) = fields.get(field) {
        let kept: Vec<&str> = t.lines().filter(|l| l != &text).collect();
        if kept.is_empty() {
            fields.remove(field);
        } else {
            fields.insert(field.to_string(), Value::Text(kept.join("\n")));
        }
    }
}

fn append(field: Option<&Value>, text: &str) -> Value {
    match field {
        Some(Value::Text(t)) => Value::Text(format!("{t}\n{text}")),
        _ => Value::Text(text.to_string()),
    }
}

impl Log {
    pub fn insert(&mut self, entry: Entry) {
        if let Payload::NewSession { user, branch, root } = &entry.payload {
            self.sessions
                .entry(entry.key.session.clone())
                .or_default()
                .insert(entry.key.clock, (user.clone(), branch.clone()));
            if let Some(root) = root {
                self.roots.insert(entry.key.clone(), root.clone());
            }
        }
        if let Payload::Merge { into, .. } = &entry.payload {
            self.merges_into
                .entry(into.clone())
                .or_default()
                .insert(entry.key.clone());
        }
        self.by_session
            .entry(entry.key.session.clone())
            .or_default()
            .insert(entry.key.clock);
        self.entries.insert(entry.key.clone(), entry);
        *self.memo.get_mut() = Memo::default();
    }

    pub fn get(&self, key: &Key) -> Option<&Entry> {
        self.entries.get(key)
    }

    pub fn contains(&self, key: &Key) -> bool {
        self.entries.contains_key(key)
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The user and branch a session declares: those of its session start with the lowest key,
    /// whatever order the starts arrived in.
    fn declared(&self, session: &str) -> Option<&(String, Branch)> {
        self.sessions.get(session)?.values().next()
    }

    pub fn branch_of(&self, session: &str) -> Option<&Branch> {
        self.declared(session).map(|(_, b)| b)
    }

    pub fn user_of(&self, session: &str) -> Option<&String> {
        self.declared(session).map(|(u, _)| u)
    }

    /// The session starts above the lowest one of their session, which declare nothing and are
    /// reported once each.
    pub fn conflicting_starts(&self) -> Vec<Key> {
        self.sessions
            .iter()
            .flat_map(|(s, starts)| starts.keys().skip(1).map(move |&c| Key::new(c, s)))
            .collect()
    }

    /// Whether `branch` is created inside `cut`: Main always, another branch once an import into
    /// it is there, its fork, or for a branch of old entries, a session on it.
    pub fn created(&self, branch: &str, cut: &Cut) -> bool {
        self.created_where(branch, |k| cut.contains(k))
    }

    fn created_where(&self, branch: &str, inside: impl Fn(&Key) -> bool) -> bool {
        branch == MAIN
            || self.merges_into.get(branch).into_iter().flatten().any(|k| {
                inside(k)
                    && matches!(
                        self.entries[k].payload,
                        Payload::Merge { taken: Some(_), .. }
                    )
            })
            || self.entries.values().any(|e| {
                e.seen.is_none()
                    && inside(&e.key)
                    && matches!(&e.payload, Payload::NewSession { branch: b, .. } if b == branch)
            })
    }

    /// The entries this log holds that `heads` reach by what each entry names: its `seen`, and
    /// for an old entry the entry before it in its session. Unlike a history written as one
    /// position per session, it never holds an entry a faulty writer put into a session's past
    /// later, so what it holds does not depend on the order entries arrived in.
    pub fn reached(&self, heads: &[Key]) -> BTreeSet<Key> {
        let mut out = BTreeSet::new();
        let mut stack: Vec<Key> = heads.to_vec();
        while let Some(k) = stack.pop() {
            let Some(e) = self.entries.get(&k) else {
                continue;
            };
            if !out.insert(k.clone()) {
                continue;
            }
            match &e.seen {
                Some(seen) => stack.extend(seen.iter().cloned()),
                None => stack.extend(
                    self.entries
                        .range(..k.clone())
                        .rev()
                        .find(|(p, _)| p.session == k.session)
                        .map(|(p, _)| p.clone()),
                ),
            }
        }
        out
    }

    /// Whether `branch` is created among `reached`, entries `reached` gave.
    pub fn created_among(&self, branch: &str, reached: &BTreeSet<Key>) -> bool {
        self.created_where(branch, |k| reached.contains(k))
    }

    /// The root of the project's fixed ids: the root recorded by the sessions that found none
    /// in their history, all equal in one project since entries pass only within one project id,
    /// a copy under a new id keeps its log's root and a guest records the host's. The lowest
    /// key's, so a log breaking that still gives one.
    pub fn root(&self) -> Option<&String> {
        self.roots.values().next()
    }

    /// The root the entries at `keys` record: the lowest recording key's among them. Fixed ids an
    /// entry writes derive from the root of its own history, which no later arrival moves.
    pub fn root_among(&self, keys: &BTreeSet<Key>) -> Option<&String> {
        self.roots
            .iter()
            .find(|(k, _)| keys.contains(k))
            .map(|(_, root)| root)
    }

    /// The fixed id of the data serving `purpose` for `owner` (`None` for the project), derived
    /// from the root, so every copy, branch and peer of one project agrees.
    pub fn fixed_id(root: &str, purpose: &str, owner: Option<&str>) -> DataId {
        format!("{root}/{}/{purpose}", owner.unwrap_or("project"))
    }

    pub fn branches(&self) -> BTreeSet<Branch> {
        let mut out: BTreeSet<Branch> = self
            .sessions
            .keys()
            .filter_map(|s| self.branch_of(s).cloned())
            .collect();
        for e in self.entries.values() {
            if let Payload::Merge { from, into, .. } = &e.payload {
                out.insert(from.clone());
                out.insert(into.clone());
            }
        }
        out
    }

    /// The old sessions that do not start with their `NewSession` at their lowest clock and go on
    /// at consecutive clocks.
    pub fn gapped_old_sessions(&self) -> Vec<Sid> {
        self.by_session
            .iter()
            .filter(|(session, clocks)| {
                let first = clocks.first().expect("a session has an entry");
                let entry = |clock: u64| &self.entries[&Key::new(clock, session)];
                entry(*first).seen.is_none()
                    && (!matches!(entry(*first).payload, Payload::NewSession { .. })
                        || clocks
                            .iter()
                            .zip(clocks.iter().skip(1))
                            .any(|(a, b)| entry(*b).seen.is_none() && *b != a + 1))
            })
            .map(|(session, _)| session.clone())
            .collect()
    }

    /// The entries of `session` up to the clock `pos`, in clock order.
    fn session_entries<'a>(
        &'a self,
        session: &'a str,
        pos: u64,
    ) -> impl Iterator<Item = &'a Entry> + 'a {
        self.by_session
            .get(session)
            .into_iter()
            .flat_map(move |clocks| clocks.range(..=pos))
            .map(move |&clock| {
                &self.entries[&Key {
                    clock,
                    session: session.to_string(),
                }]
            })
    }

    /// Every entry this log holds.
    pub fn full_cut(&self) -> Cut {
        let mut cut = Cut::default();
        for k in self.entries.keys() {
            cut.insert(k);
        }
        cut
    }

    /// A history row: every entry up to the full key `row`.
    pub fn row_cut(&self, row: &Key) -> Cut {
        let mut cut = Cut::default();
        for k in self.entries.keys().take_while(|k| *k <= row) {
            cut.insert(k);
        }
        cut
    }

    /// The history reached from `heads`: each head with what its writer had seen.
    pub fn closure(&self, heads: &[Key]) -> Cut {
        let mut cut = Cut::default();
        for h in heads {
            cut.insert(h);
            cut.join(&self.history(h));
        }
        cut
    }

    /// The history the writer of `key` had. An entry written before the field knows only its own
    /// session before it.
    pub fn history(&self, key: &Key) -> Rc<Cut> {
        if let Some(c) = self.memo.borrow().history.get(key) {
            return Rc::clone(c);
        }
        let entry = self
            .entries
            .get(key)
            .expect("an exposed entry's history is exposed");
        let cut = match &entry.seen {
            Some(heads) => self.closure(heads),
            None => {
                let mut cut = Cut::default();
                if let Some(prev) = self
                    .entries
                    .range(..key.clone())
                    .rev()
                    .find(|(k, _)| k.session == key.session)
                {
                    cut.insert(prev.0);
                }
                cut
            }
        };
        let cut = Rc::new(cut);
        self.memo
            .borrow_mut()
            .history
            .insert(key.clone(), Rc::clone(&cut));
        cut
    }

    /// The clocks of the `Changes` and merges of `session` active after its entries up to `pos`.
    /// User state takes no part: it is never undone and clears no redo.
    pub fn walk(&self, session: &str, pos: u64) -> Rc<BTreeSet<u64>> {
        let memo_key = (session.to_string(), pos);
        if let Some(w) = self.memo.borrow().walk.get(&memo_key) {
            return Rc::clone(w);
        }
        let mut active: BTreeSet<u64> = BTreeSet::new();
        let mut scope_of: HashMap<u64, Option<DataId>> = HashMap::new();
        let mut redo: HashMap<Option<DataId>, Vec<u64>> = HashMap::new();
        for e in self.session_entries(session, pos) {
            match e.payload {
                Payload::Changes(_) | Payload::Merge { .. } => {
                    active.insert(e.key.clock);
                    scope_of.insert(e.key.clock, e.scope.clone());
                    redo.remove(&e.scope);
                }
                Payload::Undo => {
                    if let Some(&c) = active.iter().rev().find(|c| scope_of[c] == e.scope) {
                        active.remove(&c);
                        redo.entry(e.scope.clone()).or_default().push(c);
                    }
                }
                Payload::Redo => {
                    if let Some(c) = redo.get_mut(&e.scope).and_then(Vec::pop) {
                        active.insert(c);
                    }
                }
                Payload::NewSession { .. } | Payload::UserState(_) => {}
            }
        }
        let w = Rc::new(active);
        self.memo.borrow_mut().walk.insert(memo_key, Rc::clone(&w));
        w
    }

    /// Opens a context: the sessions of its branch get a route each, and the imports into its
    /// branch inside its history wait to be decided.
    fn open(
        &self,
        ctx: Context,
        contexts: &mut Vec<Context>,
        opened: &mut HashSet<Context>,
        routes: &mut Routes,
        pending: &mut BTreeMap<Key, Vec<usize>>,
    ) {
        if !opened.insert(ctx.clone()) {
            return;
        }
        let (branch, cut, bound) = &ctx;
        for (s, &p) in &cut.0 {
            if self.branch_of(s) == Some(branch) {
                routes.entry(s.clone()).or_default().push(Route {
                    pos: p,
                    bound: *bound,
                });
            }
        }
        for key in self.merges_into.get(branch).into_iter().flatten() {
            if cut.contains(key) && key.clock < *bound {
                pending.entry(key.clone()).or_default().push(contexts.len());
            }
        }
        contexts.push(ctx);
    }

    /// The routes by which each session reaches `branch` at the history `cut`.
    ///
    /// Imports are decided from the newest down. An import counts when it is active in the walk
    /// of its session at the furthest position any route so far includes (1.3A for imports): only
    /// a newer import can bring its session past it, since everything an import takes lies in its
    /// writer's history.
    pub fn routes(&self, branch: &str, cut: &Cut) -> Rc<Routes> {
        let memo_key = (branch.to_string(), cut.clone());
        if let Some(r) = self.memo.borrow().routes.get(&memo_key) {
            return Rc::clone(r);
        }
        let mut contexts: Vec<Context> = Vec::new();
        let mut opened: HashSet<Context> = HashSet::new();
        let mut routes = Routes::new();
        let mut pending: BTreeMap<Key, Vec<usize>> = BTreeMap::new();
        self.open(
            (branch.to_string(), cut.clone(), u64::MAX),
            &mut contexts,
            &mut opened,
            &mut routes,
            &mut pending,
        );
        while let Some((m, found)) = pending.pop_last() {
            let s = &m.session;
            let furthest = routes
                .get(s)
                .into_iter()
                .flatten()
                .map(|r| r.pos)
                .chain(
                    found
                        .iter()
                        .filter_map(|&i| contexts[i].1 .0.get(s).copied()),
                )
                .max()
                .expect("an import lies in the history it was found in");
            if !self.walk(s, furthest).contains(&m.clock) {
                continue;
            }
            let Payload::Merge { from, taken, .. } = &self.entries[&m].payload else {
                unreachable!("only merges wait to be decided");
            };
            let next: Vec<Context> = match taken {
                Some(heads) => vec![(from.clone(), self.closure(heads), u64::MAX)],
                None => found
                    .iter()
                    .map(|&i| (from.clone(), contexts[i].1.clone(), m.clock))
                    .collect(),
            };
            for ctx in next {
                self.open(ctx, &mut contexts, &mut opened, &mut routes, &mut pending);
            }
        }
        let out = Rc::new(routes);
        self.memo
            .borrow_mut()
            .routes
            .insert(memo_key, Rc::clone(&out));
        out
    }

    /// The `Changes` and user state entries `branch` applies at the history `cut`, in key order.
    /// A session counts once, at the furthest position any of its routes includes, with the Undo
    /// up to there. User state counts wherever a route covers it.
    pub fn effective(&self, branch: &str, cut: &Cut) -> Rc<Vec<Key>> {
        let memo_key = (branch.to_string(), cut.clone());
        if let Some(e) = self.memo.borrow().effective.get(&memo_key) {
            return Rc::clone(e);
        }
        let routes = self.routes(branch, cut);
        let mut keys = Vec::new();
        for (s, rs) in routes.iter() {
            let furthest = rs.iter().map(|r| r.pos).max().expect("a route per entry");
            let walk = self.walk(s, furthest);
            for e in self.session_entries(s, furthest) {
                let c = e.key.clock;
                if !rs.iter().any(|r| c <= r.pos && c < r.bound) {
                    continue;
                }
                match e.payload {
                    Payload::Changes(_) if walk.contains(&c) => keys.push(e.key.clone()),
                    Payload::UserState(_) => keys.push(e.key.clone()),
                    _ => {}
                }
            }
        }
        keys.sort();
        let keys = Rc::new(keys);
        self.memo
            .borrow_mut()
            .effective
            .insert(memo_key, Rc::clone(&keys));
        keys
    }

    /// The ids of project wide data created inside `cut`.
    pub fn wide_ids(&self, cut: &Cut) -> BTreeSet<DataId> {
        let mut out = BTreeSet::new();
        for e in self.entries.values().filter(|e| cut.contains(&e.key)) {
            if let Payload::Changes(ops) = &e.payload {
                for op in ops {
                    if let Op::EnsureData { id, module, .. } = op {
                        if WIDE_MODULES.contains(&module.as_str()) {
                            out.insert(id.clone());
                        }
                    }
                }
            }
        }
        out
    }

    /// What `branch` shows at the history `cut`. Project wide data is built from the active
    /// entries and user state of every session in `cut`, wherever it is.
    pub fn state(&self, branch: &str, cut: &Cut) -> Rc<State> {
        let memo_key = (branch.to_string(), cut.clone());
        if let Some(s) = self.memo.borrow().state.get(&memo_key) {
            return Rc::clone(s);
        }
        let wide = self.wide_ids(cut);
        let is_wide = |op: &Op| target(op).is_some_and(|id| wide.contains(id));
        let mut state = State::default();
        for key in self.effective(branch, cut).iter() {
            self.apply_entry(&mut state, key, |op| !is_wide(op));
        }
        if !wide.is_empty() {
            for e in self.entries.values().filter(|e| cut.contains(&e.key)) {
                let active = match e.payload {
                    Payload::Changes(_) => self
                        .walk(&e.key.session, cut.0[&e.key.session])
                        .contains(&e.key.clock),
                    Payload::UserState(_) => true,
                    _ => false,
                };
                if active {
                    self.apply_entry(&mut state, &e.key, is_wide);
                }
            }
        }
        let state = Rc::new(state);
        self.memo
            .borrow_mut()
            .state
            .insert(memo_key, Rc::clone(&state));
        state
    }

    /// Gives the document `doc` an entry with `seen` just put down a number after its name
    /// while another document shows its path.
    fn settle_name(&self, state: &mut State, key: &Key, doc: &str) {
        if self.entries[key].seen.is_none() {
            return;
        }
        let shown = |d: &Document| match &d.name {
            Some(name) => format!("{}/{name}", d.path.rsplit_once('/').map_or("", |(f, _)| f)),
            None => d.path.clone(),
        };
        let Some(asked) = state.documents.get(doc).map(shown) else {
            return;
        };
        let taken = |path: &str| {
            state
                .documents
                .iter()
                .any(|(other, d)| other != doc && shown(d) == path)
        };
        let mut path = asked.clone();
        while taken(&path) {
            path = match path
                .rsplit_once(" (")
                .and_then(|(name, end)| Some((name, end.strip_suffix(')')?.parse::<usize>().ok()?)))
            {
                Some((name, n)) => format!("{name} ({})", n + 1),
                None => format!("{path} (2)"),
            };
        }
        if path != asked {
            let d = state.documents.get_mut(doc).expect("shown above");
            d.path = path;
            d.name = None;
            state
                .reports
                .push(format!("{key:?}: {doc} got a number, its name was taken"));
        }
    }

    fn apply_entry(&self, state: &mut State, key: &Key, keep: impl Fn(&Op) -> bool) {
        match &self.entries[key].payload {
            Payload::Changes(ops) => {
                for op in ops.iter().filter(|op| keep(op)) {
                    self.apply(state, key, op);
                }
            }
            Payload::UserState(ops) => {
                let user = self.user_of(&key.session).cloned().unwrap_or_default();
                for op in ops.iter().filter(|op| keep(op)) {
                    let data = match op {
                        Op::Set { data, .. }
                        | Op::Record { data, .. }
                        | Op::Unset { data, .. }
                        | Op::Forget { data, .. } => data,
                        _ => continue,
                    };
                    if let Some(d) = state.data.get_mut(data) {
                        d.user.push((user.clone(), op.clone()));
                    }
                }
            }
            _ => unreachable!("only changes and user state apply"),
        }
    }

    #[allow(clippy::too_many_lines)]
    fn apply(&self, state: &mut State, key: &Key, op: &Op) {
        match op {
            Op::CreateDocument { doc, path, primary } => {
                state.documents.insert(
                    doc.clone(),
                    Document {
                        path: path.clone(),
                        name: None,
                        primary: primary.clone(),
                        data: Vec::new(),
                    },
                );
                self.settle_name(state, key, doc);
            }
            Op::RenameDocument { doc, name } => {
                if let Some(d) = state.documents.get_mut(doc) {
                    d.name = Some(name.clone());
                }
                self.settle_name(state, key, doc);
            }
            Op::DeleteDocument(doc) => {
                if let Some(d) = state.documents.remove(doc) {
                    for id in d.data {
                        state.data.remove(&id);
                    }
                }
            }
            Op::CreateData { id, module, owner } => {
                state.data.insert(
                    id.clone(),
                    Data {
                        module: module.clone(),
                        owner: owner.clone(),
                        ..Data::default()
                    },
                );
                if let Some(d) = owner.as_ref().and_then(|o| state.documents.get_mut(o)) {
                    d.data.push(id.clone());
                }
            }
            Op::EnsureData {
                id,
                module,
                owner,
                purpose,
            } => match state.data.get(id) {
                Some(d)
                    if d.module != *module
                        || d.owner != *owner
                        || d.purpose.as_ref() != Some(purpose) =>
                {
                    state
                        .reports
                        .push(format!("{key:?}: {id} exists as other data"));
                }
                Some(_) => {}
                None => {
                    state.data.insert(
                        id.clone(),
                        Data {
                            module: module.clone(),
                            owner: owner.clone(),
                            purpose: Some(purpose.clone()),
                            ..Data::default()
                        },
                    );
                    if let Some(d) = owner.as_ref().and_then(|o| state.documents.get_mut(o)) {
                        if !d.data.contains(id) {
                            d.data.push(id.clone());
                        }
                    }
                }
            },
            Op::DeleteData(id) => {
                state.data.remove(id);
                for d in state.documents.values_mut() {
                    d.data.retain(|x| x != id);
                }
            }
            Op::Set { data, field, value }
            | Op::Resolve {
                data, field, value, ..
            } => {
                if let Some(d) = state.data.get_mut(data) {
                    d.fields.insert(field.clone(), value.clone());
                }
            }
            Op::Record { data, field, text } => {
                if let Some(d) = state.data.get_mut(data) {
                    let value = append(d.fields.get(field), text);
                    d.fields.insert(field.clone(), value);
                }
            }
            Op::Unset { data, field } => {
                if let Some(d) = state.data.get_mut(data) {
                    d.fields.remove(field);
                }
            }
            Op::Forget { data, field, text } => {
                if let Some(d) = state.data.get_mut(data) {
                    forget(&mut d.fields, field, text);
                }
            }
            Op::Add {
                data,
                field,
                amount,
            } => {
                if let Some(d) = state.data.get_mut(data) {
                    let now = match d.fields.get(field) {
                        Some(Value::Num(n)) => *n,
                        _ => 0,
                    };
                    d.fields.insert(field.clone(), Value::Num(now + amount));
                }
            }
            Op::Duplicate {
                source,
                branch,
                taken,
                doc,
                path,
                map,
            } => {
                let src = self.state(branch, &self.closure(taken));
                let root = self
                    .root_among(&self.reached(taken))
                    .or_else(|| self.root())
                    .cloned();
                let Some(src_doc) = src.documents.get(source) else {
                    state
                        .reports
                        .push(format!("{key:?}: {source} is missing at the taken history"));
                    return;
                };
                // Data with an id fixed by its purpose and the source document takes the id
                // derived for the copy as its owner, the rest the fresh id the writer chose.
                let fixed = |id: &DataId| {
                    let d = src.data.get(id)?;
                    let purpose = d.purpose.as_ref()?;
                    (d.owner.as_ref() == Some(source))
                        .then(|| Some(Self::fixed_id(root.as_ref()?, purpose, Some(doc))))
                        .flatten()
                };
                let named: BTreeMap<&DataId, &DataId> = map.iter().map(|(a, b)| (a, b)).collect();
                let mut ids: BTreeMap<DataId, DataId> = BTreeMap::new();
                for id in &src_doc.data {
                    let has_purpose = src.data.get(id).is_some_and(|d| d.purpose.is_some());
                    let new = if has_purpose {
                        fixed(id).filter(|_| !named.contains_key(id))
                    } else {
                        named.get(id).map(|n| (*n).clone())
                    };
                    match new {
                        Some(n) => {
                            ids.insert(id.clone(), n);
                        }
                        None => {
                            state
                                .reports
                                .push(format!("{key:?}: the copy of {source} is incomplete"));
                            return;
                        }
                    }
                }
                let map = ids;
                let remap = |v: &Value| match v {
                    Value::Ref(id) => {
                        Value::Ref(map.get(id).cloned().unwrap_or_else(|| id.clone()))
                    }
                    other => other.clone(),
                };
                for old in &src_doc.data {
                    let Some(d) = src.data.get(old) else {
                        continue;
                    };
                    state.data.insert(
                        map[old].clone(),
                        Data {
                            module: d.module.clone(),
                            owner: Some(doc.clone()),
                            purpose: d.purpose.clone(),
                            fields: d
                                .fields
                                .iter()
                                .map(|(f, v)| (f.clone(), remap(v)))
                                .collect(),
                            user: Vec::new(),
                        },
                    );
                }
                state.documents.insert(
                    doc.clone(),
                    Document {
                        path: path.clone(),
                        name: None,
                        primary: map
                            .get(&src_doc.primary)
                            .cloned()
                            .unwrap_or_else(|| src_doc.primary.clone()),
                        data: src_doc.data.iter().map(|id| map[id].clone()).collect(),
                    },
                );
                self.settle_name(state, key, doc);
            }
            Op::Pin {
                pin,
                source,
                branch,
                taken,
            } => {
                let src = self.state(branch, &self.closure(taken));
                match src.data.get(source) {
                    Some(d) => {
                        state.data.insert(
                            pin.clone(),
                            Data {
                                module: d.module.clone(),
                                owner: None,
                                purpose: None,
                                fields: d.fields.clone(),
                                user: Vec::new(),
                            },
                        );
                    }
                    None => state.reports.push(format!(
                        "{key:?}: {source} is missing at the pinned history"
                    )),
                }
            }
        }
    }
}
