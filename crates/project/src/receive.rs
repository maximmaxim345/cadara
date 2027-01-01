//! Receiving entries of another peer: the checks of the stored form, entries waiting aside for
//! their history, refused entries, and the reports a load gives for a file that breaks a rule.

use crate::bounds::past_bounds;
use crate::fixed::{fixed_id, known_purpose};
use crate::graph::Index;
use crate::history::LogKey;
use crate::hooks::TakenHistory;
use crate::lookup::Lookup;
use crate::oplog::{Change, LogEntry, LogPayload, FIELD};
use crate::saved::entry_modules;
use crate::user::SessionId;
use crate::{ModuleRegistry, Project, FORKS_SCOPE};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// The highest clock an entry may carry.
pub const MAX_CLOCK: u64 = 1 << 53;

/// The highest clock of an entry of format version 1, whose clock follows from nothing else it
/// holds. No log has that many entries, and above it as many clocks stay free as no log uses.
pub const MAX_OLD_CLOCK: u64 = 1 << 32;

/// The bytes of JSON the entries waiting aside may take together.
pub const MAX_WAITING_BYTES: usize = 16 << 20;

/// The number of refused keys kept, the newest.
pub const MAX_REFUSED: usize = 10_000;

/// An entry waiting for its history, with the bytes of its JSON.
#[derive(Debug, Clone)]
pub struct Aside {
    pub entry: LogEntry,
    bytes: usize,
    /// This build has every module it holds data of.
    known: bool,
}

impl Aside {
    fn new(entry: LogEntry, reg: &ModuleRegistry) -> Self {
        let bytes = json(&entry).len();
        let known = entry_modules(&entry).all(|m| reg.version(m).is_some());
        Self {
            entry,
            bytes,
            known,
        }
    }
}

/// Entries waiting for their history and refused keys, beside the file and outside the format.
#[derive(Debug, Default, Clone)]
pub struct Received {
    /// Entries wait aside until [`Project::take_caught_up`], which brings the replay with them.
    pub deferred: bool,
    /// Moves with every change to what waits and what was refused.
    pub mark: u64,
    pub aside: BTreeMap<LogKey, Aside>,
    /// Entries a replay crashed on, which stay aside until the project opens again.
    pub unreadable: BTreeSet<LogKey>,
    /// The refused keys with a hash of the content refused.
    pub refused: BTreeMap<LogKey, blake3::Hash>,
    /// The refused keys in the order they were reported, each once.
    pub reports: Vec<LogKey>,
    /// The keys among `reports`.
    pub reported: HashSet<LogKey>,
    /// The keys of this guest's own entries that left the log since the host refused them
    /// ([`Project::drop_refused`]). Only the host brings them back.
    pub let_go: BTreeSet<LogKey>,
}

/// Where received entries come from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Trust {
    /// Another peer, whose entries stay within the bounds.
    Bounded,
    /// This project or a copy of its file.
    Known,
}

/// What one delivery did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Delivery {
    /// Entries now in the log.
    pub exposed: usize,
    /// Entries held already with the same content.
    pub duplicates: usize,
    /// Entries refused, also those with other content at a key held already.
    pub refused: usize,
}

/// Why a file breaks a rule of the stored form, reported once when it is loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadReport {
    /// A session of format version 1 entries that does not start with its `NewSession` at its
    /// lowest clock and go on at consecutive clocks: the file opens, but other peers would hold
    /// the entries after the gap aside.
    GappedSession(SessionId),
    /// An entry a receiver would refuse, which the load keeps and replays as written. An entry
    /// naming one with no lower key keeps the file from loading instead.
    Invalid(LogKey, Invalid),
    /// A purpose of fixed data this version does not know, which a later one may.
    UnknownPurpose(LogKey, String),
    /// A kind of review item this version does not know: the choice applies nothing.
    UnknownKind(LogKey, String),
    /// A second start of a session, which declares nothing.
    SecondStart(LogKey),
    /// The file held more than one entry of this key, of which the load keeps the last.
    Repeated(LogKey),
}

/// What makes an entry invalid in the stored form (`saved-format.md` section 14.11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invalid {
    ClockTooHigh,
    KeysOutOfOrder,
    /// The clock is not one above the highest its `seen` names.
    ClockNotNext,
    MergeWithoutTaken,
    NewFieldWithoutSeen,
    ForksScopeAsData,
    PurposeOfOtherModule,
    NotTheFixedId,
    ChoiceWithoutField,
    CopyNamesDataTwice,
    DocumentWithoutName,
    /// A text is longer than [`MAX_TEXT`](crate::MAX_TEXT).
    TextTooLong,
    /// The names of faces, edges or corners nest deeper than
    /// [`MAX_NESTED`](crate::deep::MAX_NESTED).
    NestedTooDeep,
    /// A number is infinite or none.
    NumberNotFinite,
    /// The time it was written is past the year 9999.
    TimeTooLate,
    /// A module refuses the args of a transaction.
    Args(module::CheckError),
}

fn sorted_once(keys: &[LogKey]) -> bool {
    keys.windows(2).all(|pair| pair[0] < pair[1])
}

pub fn changes(entry: &LogEntry) -> &[Change] {
    match &entry.payload {
        LogPayload::Changes(changes) | LogPayload::UserState(changes) => changes,
        _ => &[],
    }
}

/// The histories `entry` reads: an import's `taken` with its source, a copy's, and those the
/// module hooks of its transactions name.
pub fn taken_histories(entry: &LogEntry, reg: &ModuleRegistry) -> Vec<TakenHistory> {
    let mut out = Vec::new();
    if let LogPayload::MergeBranch {
        from,
        taken: Some(taken),
        ..
    } = &entry.payload
    {
        out.push(TakenHistory {
            branch: *from,
            taken: taken.clone(),
        });
    }
    for change in changes(entry) {
        match change {
            Change::DuplicateDocument { branch, taken, .. } => out.push(TakenHistory {
                branch: *branch,
                taken: taken.clone(),
            }),
            Change::Transaction { args, .. } => {
                if let Some(taken) = reg.hooks(args.module).taken {
                    out.extend(taken(args));
                }
            }
            _ => {}
        }
    }
    out
}

/// The rule of the stored form `entry` breaks, judged alone. Whether its fixed ids derive from
/// the root of its history is judged with [`wrong_fixed_id`] once that history is known.
pub fn invalid(entry: &LogEntry) -> Option<Invalid> {
    let versioned = entry.seen.is_some();
    if entry.lamport > if versioned { MAX_CLOCK } else { MAX_OLD_CLOCK } {
        return Some(Invalid::ClockTooHigh);
    }
    if let Some(seen) = &entry.seen {
        if !sorted_once(seen) {
            return Some(Invalid::KeysOutOfOrder);
        }
        // The clock follows from `seen`, so no peer can use up the clocks others need.
        if entry.lamport != seen.last().map_or(0, |k| k.lamport.saturating_add(1)) {
            return Some(Invalid::ClockNotNext);
        }
    }
    match &entry.payload {
        LogPayload::MergeBranch { taken: None, .. } if versioned => {
            return Some(Invalid::MergeWithoutTaken);
        }
        LogPayload::MergeBranch {
            taken: Some(taken), ..
        } => {
            if !versioned {
                return Some(Invalid::NewFieldWithoutSeen);
            }
            if !sorted_once(taken) {
                return Some(Invalid::KeysOutOfOrder);
            }
        }
        LogPayload::NewSession { root, name, .. }
            if !versioned && (root.is_some() || name.is_some()) =>
        {
            return Some(Invalid::NewFieldWithoutSeen);
        }
        _ => {}
    }
    for change in changes(entry) {
        if let Some(invalid) = invalid_change(change, versioned) {
            return Some(invalid);
        }
    }
    None
}

fn invalid_change(change: &Change, versioned: bool) -> Option<Invalid> {
    let new_change = matches!(
        change,
        Change::EnsureData { .. } | Change::Resolve { .. } | Change::DuplicateDocument { .. }
    );
    if new_change && !versioned {
        return Some(Invalid::NewFieldWithoutSeen);
    }
    match change {
        Change::RenameDocument { new_name, .. } if new_name.is_empty() => {
            Some(Invalid::DocumentWithoutName)
        }
        Change::CreateData { id, .. } if *id == FORKS_SCOPE => Some(Invalid::ForksScopeAsData),
        Change::EnsureData {
            id,
            module,
            owner,
            purpose,
        } => {
            if *id == FORKS_SCOPE {
                return Some(Invalid::ForksScopeAsData);
            }
            known_purpose(purpose)
                .is_some_and(|(known, owned)| known != *module || owned != owner.is_some())
                .then_some(Invalid::PurposeOfOtherModule)
        }
        Change::Resolve {
            kind,
            id,
            target,
            settles,
            args,
        } => {
            if !sorted_once(settles) {
                return Some(Invalid::KeysOutOfOrder);
            }
            (kind == FIELD && (id.is_none() || target.is_none() || args.is_none()))
                .then_some(Invalid::ChoiceWithoutField)
        }
        Change::DuplicateDocument { taken, data, .. } => {
            if !sorted_once(taken) {
                return Some(Invalid::KeysOutOfOrder);
            }
            let sources: HashSet<_> = data.iter().map(|(source, _)| source).collect();
            let copies: HashSet<_> = data.iter().map(|(_, copy)| copy).collect();
            (sources.len() != data.len() || copies.len() != data.len())
                .then_some(Invalid::CopyNamesDataTwice)
        }
        _ => None,
    }
}

/// Whether `entry` creates data at an id other than the one fixed for its purpose and owner
/// under `root`, the root of the entry's history.
pub fn wrong_fixed_id(entry: &LogEntry, root: uuid::Uuid) -> bool {
    changes(entry).iter().any(|change| {
        matches!(change, Change::EnsureData { id, owner, purpose, .. }
            if *id != fixed_id(root, *owner, purpose))
    })
}

fn creates_fixed_data(entry: &LogEntry) -> bool {
    changes(entry)
        .iter()
        .any(|change| matches!(change, Change::EnsureData { .. }))
}

/// The reports a load gives for `log`: sessions of format version 1 with a gap, entries a
/// receiver would refuse, unknown purposes and kinds, and second starts of a session.
/// `unrecorded` is the root of a history that records none.
pub fn load_reports(
    log: &[LogEntry],
    unrecorded: uuid::Uuid,
    reg: &ModuleRegistry,
) -> Vec<LoadReport> {
    let index = Index::new(log);
    let mut reports = Vec::new();
    for (session, clocks) in &index.by_session {
        let entry = |lamport: u64| {
            index.entries[&LogKey {
                lamport,
                session: *session,
            }]
        };
        let first = *clocks.first().expect("a session has an entry");
        let gapped = entry(first).seen.is_none()
            && (!matches!(entry(first).payload, LogPayload::NewSession { .. })
                || clocks
                    .iter()
                    .zip(clocks.iter().skip(1))
                    .any(|(a, b)| entry(*b).seen.is_none() && *b != a + 1));
        if gapped {
            reports.push(LoadReport::GappedSession(*session));
        }
    }
    reports.sort_by_key(|report| match report {
        LoadReport::GappedSession(session) => *session,
        _ => unreachable!("only gapped sessions so far"),
    });
    let mut starts: HashSet<SessionId> = HashSet::new();
    for (key, entry) in &index.entries {
        let invalid = invalid(entry).or_else(|| past_bounds(entry, reg));
        let invalid = invalid.or_else(|| {
            (creates_fixed_data(entry)
                && wrong_fixed_id(entry, index.root_of(entry).unwrap_or(unrecorded)))
            .then_some(Invalid::NotTheFixedId)
        });
        if let Some(invalid) = invalid {
            reports.push(LoadReport::Invalid(*key, invalid));
        }
        if matches!(entry.payload, LogPayload::NewSession { .. }) && !starts.insert(key.session) {
            reports.push(LoadReport::SecondStart(*key));
        }
        for change in changes(entry) {
            match change {
                Change::EnsureData { purpose, .. } if known_purpose(purpose).is_none() => {
                    reports.push(LoadReport::UnknownPurpose(*key, purpose.clone()));
                }
                Change::Resolve { kind, .. } if kind != FIELD => {
                    reports.push(LoadReport::UnknownKind(*key, kind.clone()));
                }
                _ => {}
            }
        }
    }
    reports
}

/// The hash of an entry's content, which tells two entries at one key apart.
pub fn content_hash(entry: &LogEntry) -> blake3::Hash {
    blake3::hash(&json(entry))
}

fn json(entry: &LogEntry) -> Vec<u8> {
    entry.to_json().expect("a log entry serializes")
}

impl Project {
    /// Receives entries of another peer of this project in the order given.
    ///
    /// An entry with other content at a key this project holds (in its log, aside or refused)
    /// or one the stored form makes invalid, such as one whose clock is not one above the highest
    /// its `seen` names, or one past the bounds of [`LogEntry::past_bounds`], is refused alone,
    /// kept as a key and a hash and reported once. Other entries wait
    /// aside until their history is in the log, and one whose history taken lies outside what
    /// its `seen` reaches, that reads a branch at a history without its fork, or that creates
    /// data at an id not fixed under the root of its history is refused then.
    /// Receiving writes no entry.
    ///
    /// What this project let go of ([`Project::drop_refused`]) it takes again, since the peer that
    /// refused it holds it by now.
    ///
    /// After [`Project::defer_arrivals`] all of them wait aside for a [`Follower`](crate::Follower).
    pub fn receive(&mut self, entries: &[LogEntry], reg: &ModuleRegistry) -> Delivery {
        let mut out = self.put_aside(entries, reg, Trust::Bounded);
        self.expose_received(reg, &mut out);
        out
    }

    /// [`Project::receive`] of entries this project or a copy of it took before, which its own
    /// edits are among, so no bound refuses them.
    pub(crate) fn receive_again(&mut self, entries: &[LogEntry], reg: &ModuleRegistry) {
        let mut out = self.put_aside(entries, reg, Trust::Known);
        self.expose_received(reg, &mut out);
    }

    fn expose_received(&mut self, reg: &ModuleRegistry, out: &mut Delivery) {
        if !self.received.deferred {
            out.refused += self.expose_ready(reg, None, &mut out.exposed);
        }
        self.bound_received();
    }

    /// [`Project::receive`] of the entries of `log` missing here, which do not wait for a
    /// [`Follower`](crate::Follower). What else waits for one goes on waiting.
    pub(crate) fn receive_log(
        &mut self,
        missing: &[LogEntry],
        log: &[LogEntry],
        reg: &ModuleRegistry,
    ) {
        self.put_aside(missing, reg, Trust::Known);
        let keys: Option<HashSet<LogKey>> = self
            .received
            .deferred
            .then(|| log.iter().map(LogEntry::key).collect());
        self.expose_ready(reg, keys.as_ref(), &mut 0);
        self.bound_received();
    }

    /// Checks `entries` alone and puts those aside this project holds nowhere yet.
    fn put_aside(&mut self, entries: &[LogEntry], reg: &ModuleRegistry, trust: Trust) -> Delivery {
        let mut out = Delivery::default();
        self.index_log();
        for entry in entries {
            let key = entry.key();
            if self.received.let_go.contains(&key) {
                if trust == Trust::Known {
                    out.duplicates += 1;
                    continue;
                }
                self.received.let_go.remove(&key);
            }
            let held = self
                .received
                .refused
                .get(&key)
                .copied()
                // Only an entry at a key that arrives again is hashed.
                .or_else(|| {
                    self.positions
                        .get(&key)
                        .map(|&i| content_hash(&self.log[i]))
                })
                .or_else(|| {
                    self.received
                        .aside
                        .get(&key)
                        .map(|a| content_hash(&a.entry))
                });
            match held {
                Some(have) if have == content_hash(entry) => out.duplicates += 1,
                Some(_) => {
                    out.refused += 1;
                    self.report(key);
                }
                None if invalid(entry).is_some()
                    || (trust == Trust::Bounded && past_bounds(entry, reg).is_some()) =>
                {
                    out.refused += 1;
                    self.refuse(key, content_hash(entry));
                }
                None => {
                    let (positions, aside) = (&self.positions, &self.received.aside);
                    self.lookup.note_aside(entry, |key| {
                        positions.contains_key(key) || aside.contains_key(key)
                    });
                    let aside = Aside::new(entry.clone(), reg);
                    self.received.aside.insert(key, aside);
                    self.received.mark += 1;
                }
            }
        }
        out
    }

    /// Moves the entries waiting aside whose history is there into the log, only those of `keys`
    /// when given, counting them in `exposed`, and returns how many it refused.
    fn expose_ready(
        &mut self,
        reg: &ModuleRegistry,
        keys: Option<&HashSet<LogKey>>,
        exposed: &mut usize,
    ) -> usize {
        let mut refused = 0;
        self.index_log();
        // Every entry names only lower keys, so one pass in key order exposes all it can.
        for (key, aside) in std::mem::take(&mut self.received.aside) {
            // A view of data of a module this build lacks would fail, so such an entry waits for
            // a build that has it.
            if !aside.known
                || !ready(&aside.entry, |key| self.positions.contains_key(key))
                || self.received.unreadable.contains(&key)
                || keys.is_some_and(|keys| !keys.contains(&key))
            {
                self.received.aside.insert(key, aside);
                continue;
            }
            let entry = aside.entry;
            self.received.mark += 1;
            if self.takes_outside_its_history(&entry, reg) || self.not_its_fixed_ids(&entry) {
                refused += 1;
                self.refuse(key, content_hash(&entry));
            } else {
                self.expose(entry);
                self.index_log();
                *exposed += 1;
            }
        }
        if refused > 0 {
            self.forget_lookup();
            self.index_log();
        }
        refused
    }

    /// Brings [`Project::positions`] and [`Project::lookup`] up to the end of the log.
    pub(crate) fn index_log(&mut self) {
        let aside = &self.received.aside;
        if self.indexed == 0 {
            for waiting in aside.values() {
                self.lookup.note_aside(&waiting.entry, |_| true);
            }
        }
        for (at, entry) in self.log.iter().enumerate().skip(self.indexed) {
            self.positions.insert(entry.key(), at);
            let positions = &self.positions;
            self.lookup.note(entry, |key| {
                positions.contains_key(key) || aside.contains_key(key)
            });
        }
        self.indexed = self.log.len();
    }

    /// Has [`Project::index_log`] note everything anew, once entries it noted are gone.
    pub(crate) fn forget_lookup(&mut self) {
        self.lookup = Lookup::default();
        self.indexed = 0;
        self.recorded_root = std::sync::Mutex::default();
    }

    /// Drops the waiting entries with the highest keys and the oldest refused keys above their
    /// bounds. Neither counts as held then, so a peer sends it again.
    fn bound_received(&mut self) {
        let received = &mut self.received;
        let mut bytes: usize = received.aside.values().map(|a| a.bytes).sum();
        while bytes > MAX_WAITING_BYTES {
            let (_, dropped) = received.aside.pop_last().expect("the bytes are of entries");
            bytes -= dropped.bytes;
        }
        let over = received.reports.len().saturating_sub(MAX_REFUSED);
        for key in received.reports.drain(..over) {
            received.refused.remove(&key);
            received.reported.remove(&key);
        }
    }

    /// Whether `entry`, whose history is in the log, takes a history naming an entry its `seen`
    /// does not reach, or reads a branch other than Main at a history holding no fork of it.
    fn takes_outside_its_history(&self, entry: &LogEntry, reg: &ModuleRegistry) -> bool {
        let histories = taken_histories(entry, reg);
        if histories.is_empty() {
            return false;
        }
        let index = Index::new(&self.log);
        let history = index.reached(entry.seen.as_deref().unwrap_or_default());
        histories.iter().any(|taken| {
            taken.taken.iter().any(|key| !history.contains(key))
                || !index.created_among(taken.branch, &index.reached(&taken.taken))
        })
    }

    /// Whether `entry`, whose history is in the log, creates data at an id other than the one
    /// fixed under the root of that history.
    fn not_its_fixed_ids(&self, entry: &LogEntry) -> bool {
        creates_fixed_data(entry) && {
            let root = Index::new(&self.log)
                .root_of(entry)
                .unwrap_or_else(|| self.unrecorded_root());
            wrong_fixed_id(entry, root)
        }
    }

    pub(crate) fn refuse(&mut self, key: LogKey, hash: blake3::Hash) {
        self.received.refused.insert(key, hash);
        self.received.mark += 1;
        self.report(key);
    }

    fn report(&mut self, key: LogKey) {
        if self.received.reported.insert(key) {
            self.received.reports.push(key);
        }
    }

    /// The keys refused on receipt, each reported once, in the order they were refused.
    #[must_use]
    pub fn refused(&self) -> &[LogKey] {
        &self.received.reports
    }

    /// The entries waiting aside for their history, which a peer reports once an exchange left
    /// nothing missing on either side.
    pub fn waiting(&self) -> impl Iterator<Item = &LogEntry> {
        self.received.aside.values().map(|aside| &aside.entry)
    }

    /// The entries waiting aside only for a [`Follower`](crate::Follower) to replay them, none
    /// while the project does not defer its arrivals.
    #[must_use]
    pub fn awaiting_replay(&self) -> BTreeSet<LogKey> {
        let mut out = BTreeSet::new();
        if !self.received.deferred {
            return out;
        }
        // Every entry names only lower keys, so those before it are decided.
        for (key, aside) in &self.received.aside {
            let there = |named: &LogKey| {
                self.positions.contains_key(named)
                    || out.contains(named)
                    || self.log[self.indexed..].iter().any(|e| e.key() == *named)
            };
            if aside.known && !self.received.unreadable.contains(key) && ready(&aside.entry, there)
            {
                out.insert(*key);
            }
        }
        out
    }

    /// The entries waiting aside because a replay crashed on them.
    pub fn unreadable(&self) -> impl Iterator<Item = LogKey> + '_ {
        self.received.unreadable.iter().copied()
    }

    /// The entries of this project's log that `other` holds in neither its log nor aside and
    /// has not refused: what a summary of `other`'s holdings asks for.
    #[must_use]
    pub fn missing_in(&self, other: &Self) -> Vec<LogEntry> {
        let held: HashSet<LogKey> = other
            .log
            .iter()
            .map(LogEntry::key)
            .chain(other.received.aside.keys().copied())
            .chain(other.received.refused.keys().copied())
            .collect();
        let mut out: Vec<LogEntry> = self
            .log
            .iter()
            .filter(|e| !held.contains(&e.key()))
            .cloned()
            .collect();
        out.sort_by_key(LogEntry::key);
        out
    }
}

/// Whether `entry` can be exposed: every entry its `seen` names is `there`, or for an entry
/// of format version 1 the entry one clock below it in its session, unless it starts its session.
fn ready(entry: &LogEntry, there: impl Fn(&LogKey) -> bool) -> bool {
    entry.seen.as_ref().map_or_else(
        || {
            matches!(entry.payload, LogPayload::NewSession { .. })
                || entry.lamport.checked_sub(1).is_some_and(|lamport| {
                    there(&LogKey {
                        lamport,
                        session: entry.session,
                    })
                })
        },
        |seen| seen.iter().all(&there),
    )
}
