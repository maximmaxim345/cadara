//! What the writer of each entry had, told from the number of entries of each session. A session
//! writes each entry after its last, so a history holds the first entries of every session.

use crate::branch::BranchId;
use crate::graph::Index;
use crate::history::LogKey;
use crate::oplog::{LogEntry, LogPayload};
use crate::resolve;
use crate::user::SessionId;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

/// The number of entries a history holds of each session, by the place of the session.
type Counts = Rc<[u32]>;

struct Session {
    branch: Option<BranchId>,
    clocks: Vec<u64>,
    /// What the writer had at each entry. The count of this session can be too low.
    had: Vec<Counts>,
    /// The entries that undid and restored an entry, in turns, all by their place in the session.
    switches: HashMap<u32, Vec<u32>>,
}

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
    /// What the branch of the writer of an entry showed them.
    shown: RefCell<HashMap<LogKey, Counts>>,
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
            Session {
                branch: branch_of(session),
                had: Vec::with_capacity(clocks.len()),
                clocks,
                switches,
            }
        });
        let mut reach = Self {
            sessions: sessions.collect(),
            places: ids.iter().enumerate().map(|(i, id)| (*id, i)).collect(),
            imports: HashMap::new(),
            shown: RefCell::default(),
        };
        for (key, entry) in &index.entries {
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
        let mut had = self.sessions[session].had[place as usize].to_vec();
        had[session] = place;
        let shown: Counts = self
            .applied(self.sessions[session].branch?, had.into())
            .into();
        self.shown.borrow_mut().insert(*key, Rc::clone(&shown));
        Some(shown)
    }

    /// Whether the branch of the writer of `later` applied the entry at `earlier`, which holds
    /// changes, as they wrote it.
    pub fn used(&self, earlier: &LogKey, later: &LogKey) -> bool {
        let (session, place) = self.place(earlier);
        self.shown(later)
            .is_some_and(|shown| self.sessions[session].active(place, shown[session]))
    }
}
