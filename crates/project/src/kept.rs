//! What a branch keeps whatever Undo takes back, which data made on its first use needs
//! (`docs/specs/history-semantics.md` section 14).

use crate::history::LogKey;
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::user::SessionId;
use crate::{graph, BranchId, DataId, Project, FORKS_SCOPE};
use std::collections::{BTreeSet, HashMap};

impl Project {
    /// Whether the open branch keeps a change `is` holds for in the scope of the data `id`,
    /// which no tab undoes, also after the Undo of any merge.
    ///
    /// A branch keeps what was written on it and what the branch it was made from kept then.
    /// What only a merge brought goes with its Undo.
    #[must_use]
    pub fn keeps(&self, id: DataId, is: impl Fn(&Change) -> bool) -> bool {
        let index = graph::Index::new(&self.log);
        let mut written_on: HashMap<SessionId, BranchId> = HashMap::new();
        for (key, entry) in &index.entries {
            if let LogPayload::NewSession { branch, .. } = entry.payload {
                written_on.entry(key.session).or_insert(branch);
            }
        }
        let holds = |entry: &LogEntry| {
            entry.scope == Some(id)
                && matches!(&entry.payload, LogPayload::Changes(changes) if changes.iter().any(&is))
        };
        let mut branch = self.current_branch();
        let mut had: Vec<(LogKey, &LogEntry)> =
            index.entries.iter().map(|(k, e)| (*k, *e)).collect();
        loop {
            let on = |key: &LogKey| written_on.get(&key.session) == Some(&branch);
            if had.iter().any(|(key, entry)| on(key) && holds(entry)) {
                return true;
            }
            let fork = had.iter().find_map(|(key, entry)| match &entry.payload {
                LogPayload::MergeBranch {
                    from,
                    into,
                    taken: Some(taken),
                } if *into == branch && entry.scope == Some(FORKS_SCOPE) => {
                    Some((*key, *from, taken))
                }
                _ => None,
            });
            let Some((fork, from, taken)) = fork else {
                return false;
            };
            let taken: BTreeSet<LogKey> = index.reached(taken);
            branch = from;
            had.retain(|(key, _)| *key < fork && taken.contains(key));
        }
    }

    /// Whether the open branch keeps the creation of the data `id`, so what is written into it
    /// needs no other one.
    #[must_use]
    pub fn keeps_data(&self, id: DataId) -> bool {
        self.keeps(
            id,
            |change| matches!(change, Change::EnsureData { id: made, .. } if *made == id),
        )
    }
}
