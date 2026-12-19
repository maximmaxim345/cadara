//! An in memory peer: it writes entries with what it had seen, and receives entries in any order.

use super::entry::{Branch, Cut, Entry, Key, Op, Payload, Sid, Value, FORKS, LOCAL, MAIN};
use super::log::{Log, State};
use super::review::Item;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// The history a merge review showed, which accepting it takes.
#[derive(Clone, Debug)]
pub struct Review {
    pub from: Branch,
    pub heads: Vec<Key>,
}

/// An explicit choice for a review item.
#[derive(Clone, Debug)]
pub enum Choice {
    Keep,
    Take(Key),
    Value(Value),
}

/// A choice for a review item that no longer matches what the open branch shows: the branch,
/// the competing writes or the current value changed since the review showed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stale;

/// What one delivery did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Received {
    pub exposed: usize,
    pub duplicates: usize,
    pub refused: usize,
}

/// Everything a peer shows, for comparing peers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub entries: Vec<Entry>,
    pub held: usize,
    pub states: BTreeMap<Branch, State>,
    pub items: BTreeMap<Branch, Vec<Item>>,
}

#[derive(Clone)]
pub struct Peer {
    pub name: String,
    branch: Branch,
    /// The session of each branch this peer has written on since the project opened. Switching
    /// away parks it, switching back resumes it, closing the project ends them all.
    sessions: BTreeMap<Branch, Sid>,
    sessions_made: usize,
    clock: u64,
    /// Writes entries as a build before the seen field did.
    pub legacy: bool,
    log: Log,
    heads: BTreeSet<Key>,
    held: BTreeMap<Key, Entry>,
    /// Entries refused on receipt, kept so a second delivery is neither asked for nor reported.
    refused: BTreeMap<Key, Entry>,
    /// The refused keys in the order they were reported, each once.
    reports: Vec<Key>,
}

impl Peer {
    /// A peer with nothing received yet: the project's creator, a device that opens a copy of its
    /// empty file, or a guest.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            branch: MAIN.to_string(),
            sessions: BTreeMap::new(),
            sessions_made: 0,
            clock: 0,
            legacy: false,
            log: Log::default(),
            heads: BTreeSet::new(),
            held: BTreeMap::new(),
            refused: BTreeMap::new(),
            reports: Vec::new(),
        }
    }

    /// A copy of the project file opened by `name`, with the same log, as a Finder copy, a
    /// `.cadara` export imported elsewhere or a second device has it.
    pub fn copy_project(&self, name: &str) -> Self {
        let mut copy = self.clone();
        copy.name = name.to_string();
        copy.sessions.clear();
        copy.sessions_made = 0;
        copy
    }

    pub const fn log(&self) -> &Log {
        &self.log
    }

    pub fn branch(&self) -> &str {
        &self.branch
    }

    pub const fn clock(&self) -> u64 {
        self.clock
    }

    /// Unrelated work that raised the clock.
    pub fn tick_to(&mut self, clock: u64) {
        self.clock = self.clock.max(clock);
    }

    /// Opens `branch`, which this peer shows, and parks the session of the branch it leaves. The
    /// next entry resumes the session this peer has on `branch`, or starts one.
    pub fn switch(&mut self, branch: &str) {
        assert!(
            self.shows(branch),
            "{branch} shows once its fork is exposed"
        );
        self.branch = branch.to_string();
    }

    /// Closes the project and opens it again, on the same branch: every session ends, and the
    /// next entry on each branch starts a new one.
    pub fn reopen(&mut self) {
        self.sessions.clear();
    }

    /// The session this peer writes in on the open branch, if it has one since the project
    /// opened.
    pub fn session(&self) -> Option<&Sid> {
        self.sessions.get(&self.branch)
    }

    /// Whether this peer shows `branch`: Main, or a branch whose fork it has exposed. Only a
    /// shown branch can be opened, forked, imported, pinned or duplicated from.
    pub fn shows(&self, branch: &str) -> bool {
        self.log.created(branch, &self.log.full_cut())
    }

    /// The branches this peer shows, Main first.
    pub fn shown_branches(&self) -> Vec<Branch> {
        let mut out = vec![MAIN.to_string()];
        out.extend(
            self.log
                .branches()
                .into_iter()
                .filter(|b| b != MAIN && self.shows(b)),
        );
        out
    }

    /// The session starts this peer holds above the lowest of their session, which declare
    /// nothing.
    pub fn conflicts(&self) -> Vec<Key> {
        self.log.conflicting_starts()
    }

    pub fn heads(&self) -> Vec<Key> {
        self.heads.iter().cloned().collect()
    }

    /// Starts the session of the open branch now, unless this peer has one there to resume.
    pub fn open_session(&mut self) -> Sid {
        if let Some(s) = self.sessions.get(&self.branch) {
            return s.clone();
        }
        self.sessions_made += 1;
        let s = if self.sessions_made == 1 {
            self.name.clone()
        } else {
            format!("{}{}", self.name, self.sessions_made)
        };
        self.sessions.insert(self.branch.clone(), s.clone());
        let user = if self.legacy {
            LOCAL.to_string()
        } else {
            self.name.clone()
        };
        self.write_entry(
            &s,
            None,
            Payload::NewSession {
                user,
                branch: self.branch.clone(),
            },
        );
        s
    }

    fn write(&mut self, scope: Option<&str>, payload: Payload) -> Key {
        let session = self.open_session();
        self.write_entry(&session, scope, payload)
    }

    fn write_entry(&mut self, session: &str, scope: Option<&str>, payload: Payload) -> Key {
        let key = Key::new(self.clock, session);
        let entry = Entry {
            key: key.clone(),
            scope: scope.map(str::to_string),
            seen: (!self.legacy).then(|| self.heads()),
            payload,
        };
        self.expose(entry);
        key
    }

    fn expose(&mut self, entry: Entry) {
        let key = entry.key.clone();
        self.log.insert(entry);
        let history = self.log.history(&key);
        self.heads.retain(|h| !history.contains(h));
        self.heads.insert(key.clone());
        self.clock = self.clock.max(key.clock + 1);
    }

    pub fn change(&mut self, scope: Option<&str>, ops: Vec<Op>) -> Key {
        self.write(scope, Payload::Changes(ops))
    }

    pub fn set(&mut self, data: &str, field: &str, value: Value) -> Key {
        self.change(
            Some(data),
            vec![Op::Set {
                data: data.to_string(),
                field: field.to_string(),
                value,
            }],
        )
    }

    pub fn set_num(&mut self, data: &str, field: &str, n: i64) -> Key {
        self.set(data, field, Value::Num(n))
    }

    pub fn add(&mut self, data: &str, field: &str, amount: i64) -> Key {
        self.change(
            Some(data),
            vec![Op::Add {
                data: data.to_string(),
                field: field.to_string(),
                amount,
            }],
        )
    }

    pub fn undo(&mut self, scope: Option<&str>) -> Key {
        self.write(scope, Payload::Undo)
    }

    pub fn redo(&mut self, scope: Option<&str>) -> Key {
        self.write(scope, Payload::Redo)
    }

    /// A document with one data of the modeling module as its primary.
    pub fn create_part(&mut self, doc: &str, data: &str) -> Key {
        self.change(
            None,
            vec![
                Op::CreateDocument {
                    doc: doc.to_string(),
                    path: format!("/{doc}"),
                    primary: data.to_string(),
                },
                Op::CreateData {
                    id: data.to_string(),
                    module: "modeling".to_string(),
                    owner: Some(doc.to_string()),
                },
            ],
        )
    }

    /// Opens a review of `from`, a branch this peer shows.
    pub fn review(&self, from: &str) -> Review {
        assert!(self.shows(from), "{from} shows once its fork is exposed");
        Review {
            from: from.to_string(),
            heads: self.heads(),
        }
    }

    /// Accepts a review into the open branch.
    pub fn accept(&mut self, review: &Review) -> Key {
        let taken = (!self.legacy).then(|| review.heads.clone());
        self.write(
            None,
            Payload::Merge {
                from: review.from.clone(),
                into: self.branch.clone(),
                taken,
            },
        )
    }

    pub fn merge(&mut self, from: &str) -> Key {
        let review = self.review(from);
        self.accept(&review)
    }

    /// Writes a choice for `item`, once the open branch still shows it as it is: same branch,
    /// same competing writes, same current value. Otherwise the choice is stale and writes
    /// nothing, and the review shows the item again.
    pub fn choose(&mut self, item: &Item, choice: Choice) -> Result<Key, Stale> {
        if item.branch != self.branch || !self.items(&self.branch).contains(item) {
            return Err(Stale);
        }
        let value = match choice {
            Choice::Keep => item.current.clone().expect("the field has a value"),
            Choice::Take(key) => item
                .alternatives
                .iter()
                .find(|(k, _)| *k == key)
                .expect("an alternative of the item")
                .1
                .clone(),
            Choice::Value(v) => v,
        };
        Ok(self.change(
            Some(&item.data.clone()),
            vec![Op::Resolve {
                data: item.data.clone(),
                field: item.field.clone(),
                settles: item.keys.clone(),
                value,
            }],
        ))
    }

    /// Creates `branch` from the open branch and opens it: the first entry of the branch's
    /// session after its start is the fork, an import of the open branch at this peer's history,
    /// in the scope `FORKS`, which no tab undoes.
    pub fn fork(&mut self, branch: &str) -> Key {
        let parent = self.branch.clone();
        assert!(self.shows(&parent), "the open branch shows");
        let taken = self.heads();
        self.branch = branch.to_string();
        self.sessions.remove(branch);
        self.write(
            Some(FORKS),
            Payload::Merge {
                from: parent,
                into: branch.to_string(),
                taken: Some(taken),
            },
        )
    }

    /// Writes user state: `field` of `data` for this peer's user.
    pub fn user_state(&mut self, data: &str, field: &str, value: Value) -> Key {
        self.write(
            None,
            Payload::UserState(vec![Op::Set {
                data: data.to_string(),
                field: field.to_string(),
                value,
            }]),
        )
    }

    /// Writes user state changes of this peer's user, such as hiding a part (`Op::Record`),
    /// showing it again (`Op::Forget`) or setting a step back to its default (`Op::Unset`).
    pub fn user_ops(&mut self, ops: Vec<Op>) -> Key {
        self.write(None, Payload::UserState(ops))
    }

    /// The user state `branch` shows to `viewer`: every change written as `LOCAL`, then the
    /// viewer's own, each in key order.
    pub fn user_value(&self, branch: &str, viewer: &str, data: &str, field: &str) -> Option<Value> {
        self.state(branch)
            .data
            .get(data)?
            .user_view(viewer)
            .remove(field)
    }

    /// Duplicates `source` of the open branch as `doc`, giving each owned data the id `<old>@<doc>`.
    pub fn duplicate(&mut self, source: &str, doc: &str, path: &str) -> Key {
        let state = self.state(&self.branch.clone());
        let map = state.documents[source]
            .data
            .iter()
            .map(|id| (id.clone(), format!("{id}@{doc}")))
            .collect();
        let taken = self.heads();
        self.change(
            None,
            vec![Op::Duplicate {
                source: source.to_string(),
                branch: self.branch.clone(),
                taken,
                doc: doc.to_string(),
                path: path.to_string(),
                map,
            }],
        )
    }

    /// Pins `pin` to the fields of `source` on `branch`, which this peer shows, as it has them
    /// now.
    pub fn pin(&mut self, pin: &str, source: &str, branch: &str) -> Key {
        assert!(
            self.shows(branch),
            "{branch} shows once its fork is exposed"
        );
        let taken = self.heads();
        self.change(
            Some(pin),
            vec![Op::Pin {
                pin: pin.to_string(),
                source: source.to_string(),
                branch: branch.to_string(),
                taken,
            }],
        )
    }

    pub fn state(&self, branch: &str) -> Rc<State> {
        self.log.state(branch, &self.log.full_cut())
    }

    pub fn state_at(&self, branch: &str, cut: &Cut) -> Rc<State> {
        self.log.state(branch, cut)
    }

    /// The number `branch` shows for a field.
    pub fn num(&self, branch: &str, data: &str, field: &str) -> Option<i64> {
        self.state(branch).number(data, field)
    }

    pub fn items(&self, branch: &str) -> Vec<Item> {
        self.log.items(branch, &self.log.full_cut())
    }

    pub fn entries(&self) -> Vec<Entry> {
        self.log.entries().cloned().collect()
    }

    pub fn entry(&self, key: &Key) -> Entry {
        self.log.get(key).expect("an exposed entry").clone()
    }

    /// The entries `self` has exposed and `other` holds in neither its log nor aside and has not
    /// refused: a summary of what a peer holds lists what it refused.
    pub fn missing_in(&self, other: &Self) -> Vec<Entry> {
        self.log
            .entries()
            .filter(|e| {
                !other.log.contains(&e.key)
                    && !other.held.contains_key(&e.key)
                    && !other.refused.contains_key(&e.key)
            })
            .cloned()
            .collect()
    }

    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// The entries waiting aside.
    pub fn held_entries(&self) -> impl Iterator<Item = &Entry> {
        self.held.values()
    }

    /// The entries this peer refused, each reported once, in the order it refused them.
    pub fn refused(&self) -> &[Key] {
        &self.reports
    }

    /// The entries still waiting aside, which a peer reports once an exchange left nothing
    /// missing: each waits for a refused entry or for one no peer sent.
    pub fn waiting(&self) -> Vec<Key> {
        self.held.keys().cloned().collect()
    }

    /// A writer that skips the checks of its own entries, as a faulty build would: `entry` is
    /// exposed as it is.
    pub fn write_unchecked(&mut self, entry: Entry) {
        self.expose(entry);
    }

    /// Opens the log as a build with these fields, which starts a new session. Returns the old
    /// sessions that do not start with their `NewSession` at their lowest clock and go on at
    /// consecutive clocks, reported once: the device keeps working on the file, and other peers
    /// hold the entries after the gap aside, since the clock rule of receiving relies on it.
    pub fn upgrade(&mut self) -> Vec<Sid> {
        self.legacy = false;
        self.sessions.clear();
        self.log.gapped_old_sessions()
    }

    /// Whether `e` can be exposed now. An entry waits until every head of its history is exposed.
    /// An entry written before the seen field waits for the entry one clock below it in its
    /// session, unless it starts the session: every build before these fields wrote a session's
    /// entries at consecutive clocks and never merged logs.
    fn ready(&self, e: &Entry) -> bool {
        match &e.seen {
            Some(heads) => heads.iter().all(|h| self.log.contains(h)),
            None => {
                matches!(e.payload, Payload::NewSession { .. })
                    || e.key.clock.checked_sub(1).is_some_and(|c| {
                        self.log.contains(&Key {
                            clock: c,
                            session: e.key.session.clone(),
                        })
                    })
            }
        }
    }

    /// Whether `e`, ready to be exposed, is refused: a `taken` naming an entry its `seen` does
    /// not reach (outside its history, or a key inside a gap of a session's clocks), or a history
    /// taken from a branch it does not create. Both read only entries `seen` and `taken` reach,
    /// so the answer does not depend on what else arrived first.
    fn refuse_when_ready(&self, e: &Entry) -> bool {
        let takes: Vec<(&Vec<Key>, &Branch)> = match &e.payload {
            Payload::Merge {
                taken: Some(taken),
                from,
                ..
            } => vec![(taken, from)],
            Payload::Changes(ops) => ops
                .iter()
                .filter_map(|op| match op {
                    Op::Pin { taken, branch, .. } | Op::Duplicate { taken, branch, .. } => {
                        Some((taken, branch))
                    }
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        !takes.is_empty() && {
            let history = self.log.reached(e.seen.as_deref().unwrap_or_default());
            takes.iter().any(|(taken, branch)| {
                taken.iter().any(|h| !history.contains(h))
                    || !self.log.created_among(branch, &self.log.reached(taken))
            })
        }
    }

    fn refuse(&mut self, e: &Entry) {
        self.refused.insert(e.key.clone(), e.clone());
        self.report(&e.key);
    }

    /// Reports a refused key once.
    fn report(&mut self, key: &Key) {
        if !self.reports.contains(key) {
            self.reports.push(key.clone());
        }
    }

    /// Receives entries in the order given. An entry with other content at a key this peer holds,
    /// with a clock not above every head it names or with a `taken` outside its history is
    /// refused alone, kept and reported once. Other entries wait aside until
    /// they are ready. Receiving writes nothing.
    pub fn receive(&mut self, entries: &[Entry]) -> Received {
        let mut out = Received::default();
        for e in entries {
            let below_history = e
                .seen
                .as_ref()
                .is_some_and(|heads| heads.iter().any(|h| h.clock >= e.key.clock));
            let held = self
                .log
                .get(&e.key)
                .or_else(|| self.held.get(&e.key))
                .or_else(|| self.refused.get(&e.key));
            match held {
                Some(have) if have == e => out.duplicates += 1,
                Some(_) => {
                    out.refused += 1;
                    self.report(&e.key);
                }
                None if below_history => {
                    out.refused += 1;
                    self.refuse(e);
                }
                None => {
                    self.held.insert(e.key.clone(), e.clone());
                }
            }
        }
        loop {
            let ready: Vec<Key> = self
                .held
                .values()
                .filter(|e| self.ready(e))
                .map(|e| e.key.clone())
                .collect();
            if ready.is_empty() {
                break;
            }
            for key in ready {
                let e = self.held.remove(&key).expect("collected above");
                if self.refuse_when_ready(&e) {
                    out.refused += 1;
                    self.refuse(&e);
                } else {
                    self.expose(e);
                    out.exposed += 1;
                }
            }
        }
        out
    }

    pub fn snapshot(&self) -> Snapshot {
        let cut = self.log.full_cut();
        let branches = self.log.branches();
        Snapshot {
            entries: self.entries(),
            held: self.held.len(),
            states: branches
                .iter()
                .map(|b| (b.clone(), (*self.log.state(b, &cut)).clone()))
                .collect(),
            items: branches
                .iter()
                .map(|b| (b.clone(), self.log.items(b, &cut)))
                .collect(),
        }
    }
}

/// Sends `from` what `to` lacks.
pub fn send(from: &Peer, to: &mut Peer) -> Received {
    let missing = from.missing_in(to);
    to.receive(&missing)
}

/// Every peer sends every other peer what it lacks, until nothing moves.
pub fn sync_all(peers: &mut [&mut Peer]) {
    loop {
        let mut moved = 0;
        for i in 0..peers.len() {
            for j in 0..peers.len() {
                if i != j {
                    let missing = peers[i].missing_in(peers[j]);
                    moved += missing.len();
                    peers[j].receive(&missing);
                }
            }
        }
        if moved == 0 {
            break;
        }
    }
}
