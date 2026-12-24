//! What a peer can tell its user about an exchange.

use project::{LogEntry, LogKey, Project};
use std::collections::{HashMap, HashSet};

/// How much of what another peer has is here, each as what is here and how much there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub entries: (u64, u64),
    pub files: (u64, u64),
}

/// What the other peer has not said to have stored or refused, in key order
/// ([`Peer::waited`](crate::Peer::waited)).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Waited {
    /// What may never have arrived there.
    pub missing: Vec<LogKey>,
    /// What it said it holds aside, which joins its log later.
    pub held: Vec<LogKey>,
}

/// Why an entry waits aside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// It builds on this entry, which was refused.
    Refused(LogKey),
    /// It builds on this entry, which no peer sent.
    Missing(LogKey),
    /// Replaying it crashed here, or it builds on this entry, whose replay did.
    Unreadable(LogKey),
    /// It holds data of a module this build does not have.
    Module,
}

/// An entry waiting aside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stuck {
    pub key: LogKey,
    pub cause: Cause,
}

/// The entries of `project` that wait aside with what keeps each, in key order.
///
/// While entries are on their way that is nothing to report, so a peer looks once an exchange is
/// [settled](crate::Peer::settled). Those that only wait for their replay
/// ([`Project::awaiting_replay`]) are left out, since they join the log on their own.
#[must_use]
pub fn stuck(project: &Project) -> Vec<Stuck> {
    let waiting: Vec<&LogEntry> = project.waiting().collect();
    if waiting.is_empty() {
        return Vec::new();
    }
    let replays = project.awaiting_replay();
    let mut there: HashSet<LogKey> = project.log().iter().map(LogEntry::key).collect();
    there.extend(&replays);
    let unreadable: HashSet<LogKey> = project.unreadable().collect();
    let refused: HashSet<LogKey> = project.refused().iter().copied().collect();
    let mut causes: HashMap<LogKey, Cause> = HashMap::new();
    let mut out = Vec::new();
    // In key order, so what an entry names is looked at before it.
    for entry in waiting {
        let key = entry.key();
        if replays.contains(&key) {
            continue;
        }
        let before = || LogKey {
            lamport: key.lamport.saturating_sub(1),
            session: key.session,
        };
        let named = entry.seen().map_or_else(|| vec![before()], <[_]>::to_vec);
        let causes_of = named.iter().filter(|key| !there.contains(key)).map(|key| {
            causes.get(key).copied().unwrap_or_else(|| {
                if refused.contains(key) {
                    Cause::Refused(*key)
                } else {
                    Cause::Missing(*key)
                }
            })
        });
        let all: Vec<Cause> = causes_of.collect();
        let refusal = all.iter().find(|cause| matches!(cause, Cause::Refused(_)));
        let cause = refusal.or_else(|| all.first()).copied();
        let cause = cause.unwrap_or_else(|| {
            if unreadable.contains(&key) {
                Cause::Unreadable(key)
            } else {
                Cause::Module
            }
        });
        causes.insert(key, cause);
        out.push(Stuck { key, cause });
    }
    out
}
