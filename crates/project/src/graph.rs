//! What the entries of a log name: the graph of their histories, its heads and the root it
//! records.

use crate::history::LogKey;
use crate::oplog::{LogEntry, LogPayload};
use crate::user::SessionId;
use crate::BranchId;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The keys `entry` names within `log`: its `seen`, or for an entry of format version 1 the
/// entry before it in its session.
pub fn names(log: &[LogEntry], entry: &LogEntry) -> Vec<LogKey> {
    entry.seen.as_ref().map_or_else(
        || {
            log.iter()
                .filter(|e| e.session == entry.session && e.lamport < entry.lamport)
                .map(LogEntry::key)
                .max()
                .into_iter()
                .collect()
        },
        Clone::clone,
    )
}

/// The entries of `log` no other entry names, in key order.
pub fn heads(log: &[LogEntry]) -> BTreeSet<LogKey> {
    let index = Index::new(log);
    let mut named: HashSet<LogKey> = HashSet::new();
    for entry in log {
        named.extend(index.names(entry));
    }
    log.iter()
        .map(LogEntry::key)
        .filter(|k| !named.contains(k))
        .collect()
}

/// The root the log records: the `root` of the `NewSession` with the lowest key recording one.
pub fn recorded_root(log: &[LogEntry]) -> Option<uuid::Uuid> {
    root_among(log)
}

/// [`recorded_root`] of a log that grows, reading each entry once.
#[derive(Debug, Default)]
pub struct RecordedRoot {
    /// Entries of the log it read.
    len: usize,
    /// The lowest key among them recording a root, with that root.
    lowest: Option<(LogKey, uuid::Uuid)>,
}

impl RecordedRoot {
    /// The root of `log`, which holds the entries of the last call and those added since.
    pub fn of(&mut self, log: &[LogEntry]) -> Option<uuid::Uuid> {
        let added = lowest_root(log.get(self.len..).unwrap_or_default());
        self.len = log.len();
        self.lowest = self
            .lowest
            .into_iter()
            .chain(added)
            .min_by_key(|(key, _)| *key);
        self.lowest.map(|(_, root)| root)
    }
}

fn root_among<'a>(entries: impl IntoIterator<Item = &'a LogEntry>) -> Option<uuid::Uuid> {
    lowest_root(entries).map(|(_, root)| root)
}

fn lowest_root<'a>(
    entries: impl IntoIterator<Item = &'a LogEntry>,
) -> Option<(LogKey, uuid::Uuid)> {
    entries
        .into_iter()
        .filter_map(|e| match &e.payload {
            LogPayload::NewSession {
                root: Some(root), ..
            } => Some((e.key(), *root)),
            _ => None,
        })
        .min_by_key(|(key, _)| *key)
}

/// The entries of a log by key, with the clocks of each session.
pub struct Index<'a> {
    pub entries: BTreeMap<LogKey, &'a LogEntry>,
    pub by_session: HashMap<SessionId, BTreeSet<u64>>,
}

impl<'a> Index<'a> {
    pub fn new(log: impl IntoIterator<Item = &'a LogEntry>) -> Self {
        let mut index = Self {
            entries: BTreeMap::new(),
            by_session: HashMap::new(),
        };
        for entry in log {
            index.insert(entry);
        }
        index
    }

    pub fn insert(&mut self, entry: &'a LogEntry) {
        self.entries.insert(entry.key(), entry);
        self.by_session
            .entry(entry.session)
            .or_default()
            .insert(entry.lamport);
    }

    /// The entry before `key` in its session that this index holds.
    pub fn previous(&self, key: LogKey) -> Option<LogKey> {
        self.by_session
            .get(&key.session)?
            .range(..key.lamport)
            .next_back()
            .map(|&lamport| LogKey {
                lamport,
                session: key.session,
            })
    }

    pub fn names(&self, entry: &LogEntry) -> Vec<LogKey> {
        entry.seen.as_ref().map_or_else(
            || self.previous(entry.key()).into_iter().collect(),
            Clone::clone,
        )
    }

    /// The root the entries at `keys` record, as [`recorded_root`] reads it of a log.
    pub fn root_among<'k>(&self, keys: impl IntoIterator<Item = &'k LogKey>) -> Option<uuid::Uuid> {
        root_among(
            keys.into_iter()
                .filter_map(|k| self.entries.get(k).copied()),
        )
    }

    /// The root of the history `entry` was written on, `None` when that history records none.
    pub fn root_of(&self, entry: &LogEntry) -> Option<uuid::Uuid> {
        self.root_among(&self.reached(&self.names(entry)))
    }

    /// The entries this index holds that `heads` reach by what each entry names.
    pub fn reached(&self, heads: &[LogKey]) -> BTreeSet<LogKey> {
        let mut out = BTreeSet::new();
        let mut stack: Vec<LogKey> = heads.to_vec();
        while let Some(key) = stack.pop() {
            let Some(entry) = self.entries.get(&key) else {
                continue;
            };
            if out.insert(key) {
                stack.extend(self.names(entry));
            }
        }
        out
    }

    /// Whether `branch` is created among `reached`: Main always, another branch once an import
    /// into it with `taken` is there, or for a branch of old entries a session on it.
    pub fn created_among(&self, branch: BranchId, reached: &BTreeSet<LogKey>) -> bool {
        branch == BranchId::main()
            || reached.iter().any(|key| {
                self.entries.get(key).is_some_and(|e| match &e.payload {
                    LogPayload::MergeBranch {
                        into,
                        taken: Some(_),
                        ..
                    } => *into == branch,
                    LogPayload::NewSession { branch: b, .. } => e.seen.is_none() && *b == branch,
                    _ => false,
                })
            })
    }
}
