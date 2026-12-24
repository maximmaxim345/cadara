//! An in memory peer: it writes entries with what it had seen, and receives entries in any order.

use super::entry::{
    Branch, Cut, DataId, Entry, Key, Op, Payload, Sid, Value, FORKS, LOCAL, MAIN, PROJECT,
};
use super::log::{Log, State};
use super::mirror::{self, convert, id_of, reg, shown_by_prototype, shown_by_real, Shown};
use super::review::Item;
use project::Project;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// The real project beside a peer.
#[derive(Debug)]
pub struct Real(pub Project);

impl Clone for Real {
    fn clone(&self) -> Self {
        Self(self.0.fork_replica(self.0.user()))
    }
}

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
    /// The peers hold different project ids, so the connection passed nothing.
    pub other_project: bool,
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
    /// What the real project shows and reviews on each branch, which converges too.
    pub real: BTreeMap<Branch, String>,
}

#[derive(Clone)]
pub struct Peer {
    pub name: String,
    /// The id of the project this peer has open, as its file body holds it.
    project: String,
    /// The root a guest got from its host on joining, used until its history records one.
    given_root: Option<String>,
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
    /// The real project that receives every entry this peer writes or receives.
    pub real: Real,
}

impl Peer {
    /// A peer of the project `PROJECT` with nothing received yet.
    pub fn new(name: &str) -> Self {
        Self::in_project(name, PROJECT)
    }

    /// A peer of the project `project` with nothing received yet: its creator, or a device that
    /// opens a copy of its empty file.
    pub fn in_project(name: &str, project: &str) -> Self {
        Self {
            name: name.to_string(),
            project: project.to_string(),
            given_root: None,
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
            real: Real(Project::for_guest(
                id_of(project),
                id_of(project),
                mirror::user(name),
            )),
        }
    }

    /// Whether a faulty writer made the prototype's histories differ from the real ones.
    fn faulty(&self) -> bool {
        let real = &self.real.0;
        mirror::once(format!("faulty {:?}", real.heads()), || {
            mirror::faulty(real.log()).to_string()
        }) == "true"
    }

    /// Whether `what` of `branch` for `viewer` is not yet checked on a log of these entries, and
    /// no faulty writer made the prototype's histories differ from the real ones.
    fn to_check(&self, what: &str, branch: &str, viewer: &str) -> bool {
        let real = &self.real.0;
        if !mirror::checks_at(real.log().len()) {
            return false;
        }
        let key = format!(
            "{what} {branch} {viewer} {} {:?} {:?}",
            self.legacy,
            real.user(),
            real.heads()
        );
        !self.faulty() && mirror::first(key)
    }

    /// A guest joining `host`'s project: before it writes anything its local project takes the
    /// host's project id and the root of the host's fixed ids, which differ when the host's
    /// project is a copy made under a new id.
    pub fn join(name: &str, host: &Self) -> Self {
        let mut guest = Self::in_project(name, &host.project);
        guest.given_root = Some(host.root());
        guest.real = Real(Project::for_guest(
            id_of(&host.project),
            id_of(&host.root()),
            mirror::user(name),
        ));
        guest
    }

    /// A copy of the project file opened by `name`, with the same log and the same project id,
    /// as a Finder copy, a `.cadara` export imported elsewhere or a second device has it.
    pub fn copy_project(&self, name: &str) -> Self {
        let mut copy = self.clone();
        copy.name = name.to_string();
        copy.sessions.clear();
        copy.sessions_made = 0;
        copy.real.0.set_user(mirror::user(name), None);
        copy
    }

    /// A copy of the project with the same log under the new project id `project`, as
    /// `Project::as_new_project` makes the example, and Duplicate of a project and the local copy
    /// of refused work would.
    pub fn as_new_project(&self, name: &str, project: &str) -> Self {
        let mut copy = self.copy_project(name);
        copy.project = project.to_string();
        copy.given_root = None;
        copy.real = Real(copy.real.0.as_project(id_of(project)));
        copy
    }

    /// The root this peer derives fixed ids from: the one its history holds, else the one its
    /// host gave it on joining, else its own project id. Its next session start records it.
    pub fn root(&self) -> String {
        self.log
            .root()
            .or(self.given_root.as_ref())
            .cloned()
            .unwrap_or_else(|| self.project.clone())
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

    /// Unrelated work of this peer, user state written until its next entry has the clock
    /// `clock`, which other peers receive like any entry.
    pub fn tick_to(&mut self, clock: u64) {
        while self.clock < clock {
            self.user_ops(Vec::new());
        }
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
        let root = (!self.legacy && self.log.root().is_none()).then(|| self.root());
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
                root,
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
        if let Payload::Changes(ops) = &entry.payload {
            for op in ops {
                if let Op::Pin { branch, taken, .. } = op {
                    let cut = self.log.closure(taken);
                    let state = self.log.state(branch, &cut);
                    let r = &self.real.0;
                    if !mirror::faulty(r.log()) {
                        let heads: Vec<_> = taken.iter().map(mirror::key).collect();
                        let view = r
                            .view_at_history(
                                &reg(),
                                mirror::branch(branch),
                                &heads,
                                mirror::user(&self.viewer()),
                            )
                            .expect("registered");
                        assert_eq!(
                            shown_by_real(&view),
                            shown_by_prototype(&state, &self.viewer()),
                            "{}: the real view of {branch} at {taken:?} differs",
                            self.name
                        );
                    }
                }
            }
        }
        let real = convert(&entry, Some(&self.real.0));
        self.real.0.write_unchecked(real);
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

    /// The fixed id of the project's material library.
    pub fn library(&self) -> DataId {
        Log::fixed_id(&self.root(), "material library", None)
    }

    /// The fixed id of the project's branch list.
    pub fn branch_list(&self) -> DataId {
        Log::fixed_id(&self.root(), "branch list", None)
    }

    /// The fixed id of the render setup of `doc`, which holds its saved views.
    pub fn render_setup(&self, doc: &str) -> DataId {
        Log::fixed_id(&self.root(), "render setup", Some(doc))
    }

    /// Creates `branch` from the open branch and opens it: the first entry of the branch's
    /// session after its start is the fork, an import of the open branch at this peer's history,
    /// in the scope `FORKS`, which no tab undoes. Then the branch's line in the branch list, in
    /// the list's scope. Returns the key of the fork.
    pub fn fork(&mut self, branch: &str) -> Key {
        let parent = self.branch.clone();
        assert!(self.shows(&parent), "the open branch shows");
        let list = self.branch_list();
        let exists = self.state(&parent).data.contains_key(&list);
        let taken = self.heads();
        self.branch = branch.to_string();
        self.sessions.remove(branch);
        let fork = self.write(
            Some(FORKS),
            Payload::Merge {
                from: parent.clone(),
                into: branch.to_string(),
                taken: Some(taken),
            },
        );
        let mut ops = Vec::new();
        if !exists {
            ops.push(Op::EnsureData {
                id: list.clone(),
                module: "branches".to_string(),
                owner: None,
                purpose: "branch list".to_string(),
            });
        }
        ops.push(Op::Set {
            data: list.clone(),
            field: branch.to_string(),
            value: Value::Text(parent),
        });
        self.change(Some(&list), ops);
        fork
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
        let want = self
            .state(branch)
            .data
            .get(data)
            .and_then(|d| d.user_view(viewer).remove(field));
        if !self.to_check(&format!("user {data} {field}"), branch, viewer) {
            return want;
        }
        let real = &self.real.0;
        let view = real
            .view_at_history(
                &reg(),
                mirror::branch(branch),
                &real.heads(),
                mirror::user(viewer),
            )
            .expect("registered");
        let got = shown_by_real(&view)
            .user
            .get(data)
            .and_then(|u| u.get(field).cloned());
        assert_eq!(
            got, want,
            "{}: the real user state for {viewer} differs",
            self.name
        );
        want
    }

    /// Assigns a built in material to `part`, adding the library and the definition first in an
    /// entry of the library's scope. Returns the key of the assignment.
    pub fn use_material(&mut self, part: &str, material: &str, density: i64) -> Key {
        let lib = self.library();
        let state = self.state(&self.branch.clone());
        let field = format!("{material}.density");
        let mut ops = Vec::new();
        if !state.data.contains_key(&lib) {
            ops.push(Op::EnsureData {
                id: lib.clone(),
                module: "materials".to_string(),
                owner: None,
                purpose: "material library".to_string(),
            });
        }
        if state.value(&lib, &field).is_none() {
            ops.push(Op::Set {
                data: lib.clone(),
                field,
                value: Value::Num(density),
            });
        }
        if !ops.is_empty() {
            self.change(Some(&lib), ops);
        }
        self.set(part, "material", Value::Text(material.to_string()))
    }

    /// Saves the view `name` of `doc`, adding the document's render setup first if the open
    /// branch lacks it, in an entry of the setup's scope. The view is an entry in the scope of
    /// the document's primary data, which its tab undoes. Returns the key of the view.
    pub fn save_view(&mut self, doc: &str, name: &str, value: Value) -> Key {
        let setup = self.render_setup(doc);
        let state = self.state(&self.branch.clone());
        let primary = state.documents[doc].primary.clone();
        if !state.data.contains_key(&setup) {
            self.change(
                Some(&setup),
                vec![Op::EnsureData {
                    id: setup.clone(),
                    module: "render".to_string(),
                    owner: Some(doc.to_string()),
                    purpose: "render setup".to_string(),
                }],
            );
        }
        self.change(
            Some(&primary),
            vec![Op::Set {
                data: setup,
                field: name.to_string(),
                value,
            }],
        )
    }

    /// Duplicates `source` of the open branch as `doc`, giving each data with a random id the id
    /// `<old>@<doc>`. Data with an id fixed by its purpose takes the id derived for `doc`.
    pub fn duplicate(&mut self, source: &str, doc: &str, path: &str) -> Key {
        let state = self.state(&self.branch.clone());
        let map = state.documents[source]
            .data
            .iter()
            .filter(|id| state.data.get(*id).is_none_or(|d| d.purpose.is_none()))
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
        let state = self.log.state(branch, &self.log.full_cut());
        self.check_state(branch, &state);
        state
    }

    /// The user the real project views as.
    fn viewer(&self) -> String {
        if self.legacy {
            super::entry::LOCAL.to_string()
        } else {
            self.name.clone()
        }
    }

    /// Checks that the real project shows what the prototype does on `branch`, unless a faulty
    /// writer made their histories differ.
    fn check_state(&self, branch: &str, state: &State) {
        if self.to_check("state", branch, &self.viewer()) {
            self.check_history_view(branch, state, &self.history_view(branch));
            self.check_view(branch, state);
        }
    }

    /// What the real project shows on `branch` at its whole history.
    fn history_view(&self, branch: &str) -> Shown {
        let real = &self.real.0;
        let view = real
            .view_at_history(
                &reg(),
                mirror::branch(branch),
                &real.heads(),
                mirror::user(&self.viewer()),
            )
            .expect("registered");
        shown_by_real(&view)
    }

    fn check_history_view(&self, branch: &str, state: &State, shown: &Shown) {
        assert_eq!(
            *shown,
            shown_by_prototype(state, &self.viewer()),
            "{}: the real history view of {branch} differs",
            self.name
        );
    }

    fn check_view(&self, branch: &str, state: &State) {
        let real = &self.real.0;
        if real.log().iter().any(|e| e.seen().is_some()) && !self.legacy {
            let view = real
                .create_view_at(&reg(), mirror::branch(branch), u64::MAX)
                .expect("registered");
            assert_eq!(
                shown_by_real(&view),
                shown_by_prototype(state, &mirror::name_of(real.user().uuid())),
                "{}: the real view of {branch} differs",
                self.name
            );
        }
    }

    pub fn state_at(&self, branch: &str, cut: &Cut) -> Rc<State> {
        self.log.state(branch, cut)
    }

    /// The number `branch` shows for a field.
    pub fn num(&self, branch: &str, data: &str, field: &str) -> Option<i64> {
        self.state(branch).number(data, field)
    }

    pub fn items(&self, branch: &str) -> Vec<Item> {
        let items = self.log.items(branch, &self.log.full_cut());
        if self.to_check("items", branch, "") {
            self.check_items(branch, &items, &self.real_items(branch));
        }
        items
    }

    fn check_items(&self, branch: &str, items: &[Item], reviewed: &[Item]) {
        assert_eq!(
            reviewed, items,
            "{}: the real review of {branch} differs",
            self.name
        );
    }

    fn real_items(&self, branch: &str) -> Vec<Item> {
        let mut real: Vec<Item> = self
            .real
            .0
            .review_items(&reg(), mirror::branch(branch))
            .expect("registered")
            .iter()
            .map(mirror::item)
            .collect();
        real.sort();
        real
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
        let real = convert(&entry, Some(&self.real.0));
        self.real.0.write_unchecked(real);
        self.expose(entry);
    }

    /// Opens the log as a build with these fields, which starts a new session. Returns the old
    /// sessions that do not start with their `NewSession` at their lowest clock and go on at
    /// consecutive clocks, reported once: the device keeps working on the file, and other peers
    /// hold the entries after the gap aside, since the clock rule of receiving relies on it.
    pub fn upgrade(&mut self) -> Vec<Sid> {
        self.legacy = false;
        self.sessions.clear();
        let gapped = self.log.gapped_old_sessions();
        // The real project saves and loads its file, which reports the same sessions.
        let r = reg();
        let user = self.real.0.user();
        let bytes = self.real.0.to_bytes(&r).expect("saves");
        let mut loaded = Project::from_bytes(&bytes, &r).expect("loads");
        loaded.set_user(user, None);
        let mut real: Vec<String> = loaded
            .load_reports()
            .iter()
            .filter_map(|report| match report {
                project::LoadReport::GappedSession(s) => Some(mirror::name_of(s.uuid())),
                _ => None,
            })
            .collect();
        let mut want = gapped.clone();
        real.sort();
        want.sort();
        assert_eq!(real, want, "the real load reports the same gapped sessions");
        self.real = Real(loaded);
        gapped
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
        let history = self.log.reached(e.seen.as_deref().unwrap_or_default());
        let outside = takes.iter().any(|(taken, branch)| {
            taken.iter().any(|h| !history.contains(h))
                || !self.log.created_among(branch, &self.log.reached(taken))
        });
        outside || self.not_its_fixed_ids(e, &history)
    }

    /// Whether `e` creates data at an id other than the one fixed for its purpose and owner under
    /// the root of its history: what that history records, else the root a host gave, else the
    /// project id.
    fn not_its_fixed_ids(&self, e: &Entry, history: &BTreeSet<Key>) -> bool {
        let Payload::Changes(ops) = &e.payload else {
            return false;
        };
        let root = self
            .log
            .root_among(history)
            .or(self.given_root.as_ref())
            .unwrap_or(&self.project);
        ops.iter().any(|op| {
            matches!(op, Op::EnsureData { id, owner, purpose, .. }
                if *id != Log::fixed_id(root, purpose, owner.as_deref()))
        })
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
    /// with a clock not one above the highest head it names or with a `taken` outside its history
    /// is refused alone, kept and reported once. Other entries wait aside until they are ready. Receiving writes nothing.
    pub fn receive(&mut self, entries: &[Entry]) -> Received {
        // The real stored form refuses some entries the prototype takes, such as an
        // `EnsureData` of a known purpose with another module: the prototype gets the others.
        let real: Vec<project::LogEntry> = entries.iter().map(|e| convert(e, None)).collect();
        let invalid: BTreeSet<Key> = entries
            .iter()
            .zip(&real)
            .filter(|(_, r)| r.invalid().is_some())
            .map(|(e, _)| e.key.clone())
            .collect();
        let out = self.receive_prototype(entries, &invalid);
        let got = self.real.0.receive(&real, &reg());
        assert_eq!(
            (got.exposed, got.duplicates, got.refused),
            (out.exposed, out.duplicates, out.refused),
            "{}: the real delivery of {entries:?} differs",
            self.name
        );
        assert_eq!(
            self.real.0.waiting().count(),
            self.held.len(),
            "{}: held aside",
            self.name
        );
        let mut refused: Vec<Key> = self.real.0.refused().iter().map(mirror::unkey).collect();
        let mut want = self.reports.clone();
        refused.sort();
        want.sort();
        assert_eq!(refused, want, "{}: the real refused keys differ", self.name);
        out
    }

    /// Receives `entries` by the prototype's rules, refusing those of `invalid` on arrival.
    fn receive_prototype(&mut self, entries: &[Entry], invalid: &BTreeSet<Key>) -> Received {
        let mut out = Received::default();
        for e in entries {
            let not_next = e.seen.as_ref().is_some_and(|heads| {
                e.key.clock != heads.iter().map(|h| h.clock + 1).max().unwrap_or(0)
            });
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
                None if not_next || invalid.contains(&e.key) => {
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
        mirror::in_snapshot(|| self.snapshot_checked())
    }

    /// Computes what the real project shows and reviews anew for each peer, since peers with the same
    /// entries received them in different orders.
    fn snapshot_checked(&self) -> Snapshot {
        let mut snapshot = Snapshot {
            entries: self.entries(),
            held: self.held.len(),
            states: BTreeMap::new(),
            items: BTreeMap::new(),
            real: BTreeMap::new(),
        };
        let cut = self.log.full_cut();
        for b in self.log.branches() {
            let state = self.log.state(&b, &cut);
            let items = self.log.items(&b, &cut);
            let shown = self.history_view(&b);
            let reviewed = self.real_items(&b);
            if !self.faulty() {
                self.check_history_view(&b, &state, &shown);
                self.check_view(&b, &state);
                self.check_items(&b, &items, &reviewed);
            }
            // Checked above, so `state` and `items` need not.
            self.to_check("state", &b, &self.viewer());
            self.to_check("items", &b, "");
            // The user state differs by viewer.
            let shown = (shown.documents, shown.data, shown.reports);
            snapshot
                .real
                .insert(b.clone(), format!("{shown:?} {reviewed:?}"));
            snapshot.states.insert(b.clone(), (*state).clone());
            snapshot.items.insert(b, items);
        }
        snapshot
    }
}

/// Sends `from` what `to` lacks, once the connection found both on one project id.
pub fn send(from: &Peer, to: &mut Peer) -> Received {
    if from.project != to.project {
        return Received {
            other_project: true,
            ..Received::default()
        };
    }
    let missing = from.missing_in(to);
    to.receive(&missing)
}

/// Every peer sends every other peer of its project id what it lacks, until nothing moves.
pub fn sync_all(peers: &mut [&mut Peer]) {
    loop {
        let mut moved = 0;
        for i in 0..peers.len() {
            for j in 0..peers.len() {
                if i != j && peers[i].project == peers[j].project {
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
