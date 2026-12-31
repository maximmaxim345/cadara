//! What the writer of each entry had, told from the number of entries of each session. A session
//! writes each entry after its last, so a history holds the first entries of every session.

use crate::branch::BranchId;
use crate::graph::Index;
use crate::history::LogKey;
use crate::oplog::{LogEntry, LogPayload};
use crate::replay::names_ahead;
use crate::resolve;
use crate::rules::History;
use crate::user::SessionId;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// The number of entries a history holds of each session, by the place of the session.
type Counts = Rc<[u32]>;

struct Session {
    id: SessionId,
    branch: Option<BranchId>,
    clocks: Vec<u64>,
    /// What the writer had at each entry. The count of this session can be too low.
    had: Vec<Counts>,
    /// The entries that undid and restored an entry, in turns, all by their place in the session.
    switches: HashMap<u32, Vec<u32>>,
    /// The places of the entries in `switches` that undid or restored one, sorted.
    turns: Vec<u32>,
}

/// Some entries of a log, by the place of their session and their place in it, both sorted.
#[derive(Debug, Default)]
pub struct Marked(BTreeMap<usize, Vec<u32>>);

/// Entries that change one thing, to tell quickly whether a writer had just those of them a
/// branch applies.
#[derive(Debug)]
pub struct Marks(Vec<SessionMarks>);

/// The entries of one session in [`Marks`], by their place in it.
#[derive(Debug)]
struct SessionMarks {
    session: usize,
    /// Those never undone, sorted.
    kept: Vec<u32>,
    /// The others, sorted, each with the last entry that undid or restored it or one before it.
    switched: Vec<(u32, u32)>,
    /// Those of `switched` that are active after a number of entries.
    active: RefCell<HashMap<u32, Rc<[u32]>>>,
    /// Whether the entries a writer had show the same of `switched` after another number of
    /// entries. Both numbers stay the same through everything a writer does offline.
    alike: RefCell<HashMap<(u32, u32), bool>>,
}

impl SessionMarks {
    /// Whether those active after `had` entries are those below `before` that are active after
    /// `applied`, where `had` is no more than `before`.
    fn same(&self, session: &Session, had: u32, applied: u32, before: u32) -> bool {
        let kept = |end| self.kept.partition_point(|place| *place < end);
        if kept(had) != kept(applied.min(before)) {
            return false;
        }
        let mut active = self.active.borrow_mut();
        let active = active.entry(applied).or_insert_with(|| {
            let places = self.switched.iter().map(|(place, _)| *place);
            places.filter(|p| session.active(*p, applied)).collect()
        });
        let next = active.partition_point(|place| *place < had);
        if active.get(next).is_some_and(|place| *place < before) {
            return false;
        }
        let mut alike = self.alike.borrow_mut();
        *alike.entry((had, applied)).or_insert_with(|| {
            let end = self.switched.partition_point(|(place, _)| *place < had);
            // What undid an entry before both numbers is the same to both.
            let differing = self.switched[..end].iter().rev();
            let mut differing = differing.take_while(|(_, last)| *last >= had.min(applied));
            differing
                .all(|(place, _)| session.active(*place, had) == session.active(*place, applied))
        })
    }
}

/// Some entries of a log in key order, to tell quickly which of them the writers of others among
/// them had.
pub struct Line {
    /// The place of the session of each, with its place in it.
    places: Vec<(usize, u32)>,
    /// What the writer of each had of each session on their branch.
    shown: Vec<Option<Counts>>,
}

/// What a branch showed a writer of the entries in a [`Marked`]: how many of each session, with
/// the entries that undid or restored one.
pub type Seen = Vec<(usize, usize)>;

impl Session {
    fn place(&self, clock: u64) -> u32 {
        let place = self.clocks.partition_point(|c| *c < clock);
        u32::try_from(place).expect("a session has fewer entries than 2^32")
    }

    /// Whether the entry at `place` is active after the first `count` entries.
    fn active(&self, place: u32, count: u32) -> bool {
        let switched = |switches: &Vec<u32>| switches.partition_point(|by| *by < count) % 2 == 1;
        place < count && !self.switches.get(&place).is_some_and(switched)
    }
}

struct Import {
    from: BranchId,
    taken: Counts,
}

/// What the writers of a log had. Its answers are those of the walk over whole histories in
/// [`Rules`](crate::rules::Rules).
pub struct Reach {
    places: HashMap<SessionId, usize>,
    sessions: Vec<Session>,
    imports: HashMap<BranchId, BTreeMap<LogKey, Import>>,
    /// The places of the sessions that wrote an import.
    importers: HashSet<usize>,
    /// Whether an entry names one with no lower key, which the counts leave out.
    names_ahead: bool,
    /// What the branch of the writer of an entry showed them.
    shown: RefCell<HashMap<LogKey, Counts>>,
    /// The same of a session that wrote no import, without its own entries, by the place of the
    /// session and what it had, which its entries share while it takes nothing in.
    around: RefCell<HashMap<(usize, *const u32), Counts>>,
}

impl Reach {
    /// `None` for a log with a session that did not see its own entries, or with an import of
    /// format version 1.
    pub fn new(index: &Index, branch_of: impl Fn(SessionId) -> Option<BranchId>) -> Option<Self> {
        let mut ids: Vec<SessionId> = index.by_session.keys().copied().collect();
        ids.sort_unstable();
        let sessions = ids.iter().map(|&session| {
            let clocks: Vec<u64> = index.by_session[&session].iter().copied().collect();
            let entries: Vec<&LogEntry> = clocks
                .iter()
                .map(|&lamport| index.entries[&LogKey { lamport, session }])
                .collect();
            let mut switches: HashMap<u32, Vec<u32>> = HashMap::new();
            let small = |place: usize| u32::try_from(place).expect("fewer entries than 2^32");
            for (by, switched) in resolve::per_session_reached(&entries).1 {
                switches.entry(small(switched)).or_default().push(small(by));
            }
            for by in switches.values_mut() {
                by.sort_unstable();
            }
            let mut turns: Vec<u32> = switches.values().flatten().copied().collect();
            turns.sort_unstable();
            Session {
                id: session,
                branch: branch_of(session),
                had: Vec::with_capacity(clocks.len()),
                clocks,
                switches,
                turns,
            }
        });
        let mut reach = Self {
            sessions: sessions.collect(),
            places: ids.iter().enumerate().map(|(i, id)| (*id, i)).collect(),
            imports: HashMap::new(),
            importers: HashSet::new(),
            names_ahead: false,
            shown: RefCell::default(),
            around: RefCell::default(),
        };
        for (key, entry) in &index.entries {
            reach.names_ahead |= names_ahead(entry);
            let session = reach.places[&key.session];
            let own = &reach.sessions[session];
            let place = own.had.len();
            let previous = place.checked_sub(1);
            let goes_on = |seen: &Vec<LogKey>| {
                previous.is_some_and(|previous| {
                    seen.as_slice()
                        == [LogKey {
                            lamport: own.clocks[previous],
                            session: key.session,
                        }]
                })
            };
            let had = match (&entry.seen, previous) {
                (None, Some(previous)) => Rc::clone(&own.had[previous]),
                (Some(seen), Some(previous)) if goes_on(seen) => Rc::clone(&own.had[previous]),
                (seen, _) => {
                    let had = reach.counts(seen.as_deref().unwrap_or_default());
                    (had[session] as usize == place).then_some(had)?
                }
            };
            reach.sessions[session].had.push(had);
            if let LogPayload::MergeBranch { from, into, taken } = &entry.payload {
                let import = Import {
                    from: *from,
                    taken: reach.counts(taken.as_ref()?),
                };
                reach.imports.entry(*into).or_default().insert(*key, import);
                reach.importers.insert(session);
            }
        }
        Some(reach)
    }

    fn place(&self, key: &LogKey) -> (usize, u32) {
        let session = self.places[&key.session];
        (session, self.sessions[session].place(key.lamport))
    }

    /// What the writer of `key` had, `None` when the log lacks the entry.
    fn had(&self, key: &LogKey) -> Option<&Counts> {
        let session = &self.sessions[*self.places.get(&key.session)?];
        session
            .had
            .get(session.clocks.binary_search(&key.lamport).ok()?)
    }

    /// The history `heads` reach.
    fn counts(&self, heads: &[LogKey]) -> Counts {
        let mut counts = vec![0; self.sessions.len()];
        for head in heads {
            let Some(had) = self.had(head) else {
                continue;
            };
            for (count, had) in counts.iter_mut().zip(had.iter()) {
                *count = (*count).max(*had);
            }
            let (session, place) = self.place(head);
            counts[session] = counts[session].max(place + 1);
        }
        counts.into()
    }

    /// The entries of `index`, whose log this is, that `heads` reach, `None` where only a walk
    /// over what each entry names tells.
    pub fn reached(&self, index: &Index, heads: &[LogKey]) -> Option<BTreeSet<LogKey>> {
        if self.names_ahead {
            return None;
        }
        let mut left = self.counts(heads).to_vec();
        // The entries of a session come in the order of their places.
        let reached = index.entries.keys().filter(|key| {
            let left = &mut left[self.places[&key.session]];
            let reached = *left > 0;
            *left = left.saturating_sub(1);
            reached
        });
        Some(reached.copied().collect())
    }

    /// The entries of each session `branch` applies at a history, as `Rules::routes` finds them.
    fn applied(&self, branch: BranchId, history: Counts) -> Vec<u32> {
        let mut applied = vec![0; self.sessions.len()];
        let mut contexts: Vec<(BranchId, Counts)> = Vec::new();
        let mut pending: BTreeMap<LogKey, Vec<usize>> = BTreeMap::new();
        let mut open = vec![(branch, history)];
        loop {
            for context in std::mem::take(&mut open) {
                if contexts.contains(&context) {
                    continue;
                }
                let (branch, counts) = &context;
                for (i, session) in self.sessions.iter().enumerate() {
                    if session.branch == Some(*branch) {
                        applied[i] = applied[i].max(counts[i]);
                    }
                }
                for key in self
                    .imports
                    .get(branch)
                    .into_iter()
                    .flat_map(BTreeMap::keys)
                {
                    let (session, place) = self.place(key);
                    if place < counts[session] {
                        pending.entry(*key).or_default().push(contexts.len());
                    }
                }
                contexts.push(context);
            }
            let Some((key, found)) = pending.pop_last() else {
                return applied;
            };
            let (session, place) = self.place(&key);
            let furthest = found.iter().map(|i| contexts[*i].1[session]);
            let furthest = furthest.fold(applied[session], u32::max);
            if self.sessions[session].active(place, furthest) {
                let into = contexts[found[0]].0;
                let import = &self.imports[&into][&key];
                open.push((import.from, Rc::clone(&import.taken)));
            }
        }
    }

    /// What the writer of `key` had of each session on their branch, `None` for a session
    /// without a start.
    fn shown(&self, key: &LogKey) -> Option<Counts> {
        if let Some(shown) = self.shown.borrow().get(key) {
            return Some(Rc::clone(shown));
        }
        let (session, place) = self.place(key);
        let branch = self.sessions[session].branch?;
        let had = &self.sessions[session].had[place as usize];
        let shown: Counts = if let Some(around) = self.around(session, had, branch) {
            let mut shown = around.to_vec();
            shown[session] = shown[session].max(place);
            shown.into()
        } else {
            let mut had = had.to_vec();
            had[session] = place;
            self.applied(branch, had.into()).into()
        };
        self.shown.borrow_mut().insert(*key, Rc::clone(&shown));
        Some(shown)
    }

    /// What `branch` shows a writer of `session` who had `had`, but for the entries of the session,
    /// of which it counts only those an import took. `None` for a session that wrote an import,
    /// whose own entries decide what else shows.
    fn around(&self, session: usize, had: &Counts, branch: BranchId) -> Option<Counts> {
        if self.importers.contains(&session) {
            return None;
        }
        let mut around = self.around.borrow_mut();
        let around = around.entry((session, had.as_ptr())).or_insert_with(|| {
            let mut others = had.to_vec();
            others[session] = 0;
            self.applied(branch, others.into()).into()
        });
        Some(Rc::clone(around))
    }

    /// Whether the branch of the writer of `later` applied the entry at `earlier`, which holds
    /// changes, as they wrote it.
    pub fn used(&self, earlier: &LogKey, later: &LogKey) -> bool {
        let (session, place) = self.place(earlier);
        self.shown(later)
            .is_some_and(|shown| self.sessions[session].active(place, shown[session]))
    }

    /// The entries at `keys`, which hold changes and are sorted.
    pub fn line<'k>(&self, keys: impl Iterator<Item = &'k LogKey>) -> Line {
        let (places, shown) = keys.map(|key| (self.place(key), self.shown(key))).unzip();
        Line { places, shown }
    }

    /// Whether the writer of the entry `later` of `line` had the entry `earlier` as input, see
    /// [`Self::used`].
    pub fn had_in(&self, line: &Line, earlier: usize, later: usize) -> bool {
        let (session, place) = line.places[earlier];
        line.shown[later]
            .as_ref()
            .is_some_and(|shown| self.sessions[session].active(place, shown[session]))
    }

    /// For each entry of `line`, whether another of them can be apart from it: `false` only where
    /// its writer had all those before it and the writers of all after it had it.
    pub fn apart_in(&self, line: &Line) -> Vec<bool> {
        /// The entries of one session never undone, of which a writer had those up to a place.
        #[derive(Default)]
        struct Kept {
            entries: Vec<usize>,
            /// The first and the end of those some writer had not seen.
            unseen: Option<(usize, usize)>,
        }
        let mut apart = vec![false; line.places.len()];
        let mut kept: BTreeMap<usize, Kept> = BTreeMap::new();
        let mut switched = Vec::new();
        for (later, (session, place)) in line.places.iter().enumerate() {
            for (session, kept) in &mut kept {
                let seen = line.shown[later]
                    .as_ref()
                    .map_or(0, |shown| shown[*session]);
                let place = |entry: &usize| line.places[*entry].1;
                let first = kept.entries.partition_point(|entry| place(entry) < seen);
                if first < kept.entries.len() {
                    apart[later] = true;
                    let before = kept.unseen.map_or(first, |(before, _)| before);
                    kept.unseen = Some((first.min(before), kept.entries.len()));
                }
            }
            for &earlier in &switched {
                if !self.had_in(line, earlier, later) {
                    (apart[earlier], apart[later]) = (true, true);
                }
            }
            if self.sessions[*session].switches.contains_key(place) {
                switched.push(later);
            } else {
                kept.entry(*session).or_default().entries.push(later);
            }
        }
        for Kept { entries, unseen } in kept.values() {
            let (first, end) = unseen.unwrap_or_default();
            for entry in &entries[first..end] {
                apart[*entry] = true;
            }
        }
        apart
    }

    /// Adds the entry at `key`, higher than all in `marked`.
    pub fn mark(&self, marked: &mut Marked, key: &LogKey) {
        let (session, place) = self.place(key);
        let places = marked.0.entry(session).or_default();
        if places.last() != Some(&place) {
            places.push(place);
        }
    }

    /// The same for any two writers who had the same of the entries `marked`.
    pub fn seen(&self, marked: &Marked, key: &LogKey) -> Option<Seen> {
        let shown = self.shown(key)?;
        let seen = marked.0.iter().map(|(session, places)| {
            let count = shown[*session];
            let turns = &self.sessions[*session].turns;
            (
                places.partition_point(|place| *place < count),
                turns.partition_point(|place| *place < count),
            )
        });
        Some(seen.collect())
    }

    /// For each entry of `history`, whether what `branch` applies of the entries before it is
    /// just what its writer had.
    pub fn knew(&self, branch: BranchId, history: &History) -> Vec<bool> {
        let applied = self.applied_at(branch, history);
        // Between an entry and one that undoes or restores it, the branch shows something else
        // than it did.
        let turned: Vec<Vec<bool>> = self
            .sessions
            .iter()
            .zip(&applied)
            .map(|(session, &end)| {
                let mut turned = vec![false; end as usize + 1];
                for (&place, by) in &session.switches {
                    if let Some(last) = by.iter().rev().find(|by| **by < end) {
                        turned[place as usize + 1..=*last as usize].fill(true);
                    }
                }
                turned
            })
            .collect();
        let mut before = vec![0_u32; self.sessions.len()];
        let mut between = 0_usize;
        let mut knew = Vec::with_capacity(history.keys.len());
        for key in &history.keys {
            let (session, place) = self.place(key);
            knew.push(between == 0 && self.showed(key, (session, place), &before));
            if place < applied[session] {
                between -= usize::from(turned[session][before[session] as usize]);
                before[session] = place + 1;
                between += usize::from(turned[session][before[session] as usize]);
            }
        }
        knew
    }

    /// The entries of each session `branch` applies at `history`.
    pub fn applied_at(&self, branch: BranchId, history: &History) -> Vec<u32> {
        let mut counts = vec![0; self.sessions.len()];
        for (session, clocks) in &history.sessions {
            counts[self.places[session]] =
                u32::try_from(clocks.len()).expect("a session has fewer entries than 2^32");
        }
        self.applied(branch, counts.into())
    }

    /// The changes and user state `branch` applies at `history`, entries of `index`, whose log this
    /// is. `None` where only a walk over the routes into the branch tells.
    pub fn effective(
        &self,
        index: &Index,
        branch: BranchId,
        history: &History,
    ) -> Option<BTreeSet<LogKey>> {
        if self.names_ahead {
            return None;
        }
        let applied = self.applied_at(branch, history);
        let mut places = vec![0; self.sessions.len()];
        // The entries of a session come in the order of their places.
        let effective = index.entries.iter().filter(|(key, entry)| {
            let session = self.places[&key.session];
            let place = places[session];
            places[session] += 1;
            match entry.payload {
                LogPayload::Changes(_) => self.sessions[session].active(place, applied[session]),
                LogPayload::UserState(_) => place < applied[session],
                _ => false,
            }
        });
        Some(effective.map(|(key, _)| *key).collect())
    }

    /// The entries at `keys`, sorted.
    pub fn marks(&self, keys: &[LogKey]) -> Marks {
        let mut sessions: BTreeMap<usize, SessionMarks> = BTreeMap::new();
        for key in keys {
            let (session, place) = self.place(key);
            let marks = sessions.entry(session).or_insert_with(|| SessionMarks {
                session,
                kept: Vec::new(),
                switched: Vec::new(),
                active: RefCell::default(),
                alike: RefCell::default(),
            });
            match self.sessions[session].switches.get(&place) {
                Some(by) => {
                    let last = *by.last().expect("something undid it");
                    let before = marks.switched.last().map_or(0, |(_, last)| *last);
                    marks.switched.push((place, last.max(before)));
                }
                None => marks.kept.push(place),
            }
        }
        Marks(sessions.into_values().collect())
    }

    /// Whether the writer of `key` had just those of `marks` before it that a branch applies,
    /// which applies the first `applied` entries of each session.
    pub fn had_just(&self, marks: &Marks, key: &LogKey, applied: &[u32]) -> bool {
        let Some(shown) = self.shown(key) else {
            return false;
        };
        marks.0.iter().all(|marks| {
            let session = &self.sessions[marks.session];
            let (shown, applied) = (shown[marks.session], applied[marks.session]);
            let before = session.place(key.lamport);
            let tied = session.clocks.get(before as usize) == Some(&key.lamport);
            let before = before + u32::from(tied && session.id < key.session);
            marks.same(session, shown, applied, before)
        })
    }

    /// Whether `counts` is what the branch of the writer of `key` showed them.
    fn showed(&self, key: &LogKey, (own, place): (usize, u32), counts: &[u32]) -> bool {
        let Some(branch) = self.sessions[own].branch else {
            return false;
        };
        let had = &self.sessions[own].had[place as usize];
        if let Some(around) = self.around(own, had, branch) {
            return around[own].max(place) == counts[own]
                && around[..own] == counts[..own]
                && around[own + 1..] == counts[own + 1..];
        }
        if self.imports.contains_key(&branch) {
            return self.shown(key).is_some_and(|shown| *shown == *counts);
        }
        self.sessions.iter().enumerate().all(|(i, session)| {
            let shown = match session.branch {
                Some(on) if on == branch && i == own => place,
                Some(on) if on == branch => had[i],
                _ => 0,
            };
            shown == counts[i]
        })
    }
}
