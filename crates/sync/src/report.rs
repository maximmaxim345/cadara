//! What a peer can tell its user about an exchange.

use crate::keys::Keys;
use project::{LogEntry, LogKey, LogPayload, Project, SessionId, UserId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

/// How much of what another peer has is here, each as what is here and how much there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub entries: (u64, u64),
    pub files: (u64, u64),
}

/// What the other peer said of the entries of the project, for a caller to keep over a restart
/// ([`Peer::told`](crate::Peer::told)).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub stored: Keys,
    pub held: Keys,
    pub refused: Keys,
    /// Whether it speaks of the entries of this peer's user only, as a host does to a guest it
    /// removed.
    pub own_only: bool,
}

impl Told {
    /// The entries of `project` the peer did not say to have stored, in key order, only those one of
    /// `users` wrote when given.
    pub(crate) fn leaves(
        &self,
        project: &Project,
        users: Option<&BTreeSet<UserId>>,
    ) -> Vec<LogKey> {
        let log = project.log().iter();
        let own: HashSet<SessionId> = log
            .clone()
            .filter(|entry| {
                matches!(entry.payload(), LogPayload::NewSession { user, .. } if users.is_some_and(|users| users.contains(user)))
            })
            .map(|entry| entry.key().session)
            .collect();
        let mut keys: Vec<LogKey> = log
            .map(LogEntry::key)
            .filter(|key| users.is_none() || own.contains(&key.session))
            .filter(|key| !self.stored.contains(key))
            .collect();
        keys.sort_unstable();
        keys
    }
}

/// How often what the other peer said ([`Peer::told`](crate::Peer::told)) changed, for a caller to
/// tell whether to look at it again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub all: u64,
    /// How often of these about entries of this peer's users ([`Peer::count_as_own`](crate::Peer::count_as_own)).
    pub own: u64,
}

/// What the other peer has not said to have stored of the user's own entries, in key order
/// ([`Peer::waited`](crate::Peer::waited)).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Waited {
    /// What may never have arrived there.
    pub missing: Vec<LogKey>,
    /// What it said it holds aside, which joins its log later.
    pub held: Vec<LogKey>,
    /// What it refused.
    pub refused: Vec<LogKey>,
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
