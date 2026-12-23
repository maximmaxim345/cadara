//! Copies of a project that can be edited, also when its own log has no clock left.

use crate::history::LogKey;
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::{ModuleRegistry, Project};
use std::collections::BTreeMap;

impl Project {
    /// A copy of this project under a new id that takes changes, for `Save a copy`. Where this
    /// one has no clock left, the clocks of the copy are numbered anew. The user state this
    /// project keeps beside its log is written into the copy.
    #[must_use]
    pub fn editable_copy(&self, reg: &ModuleRegistry) -> Self {
        let mut copy = self.as_new_project();
        if copy.write_refusal().is_some() {
            renumber(&mut copy.log, reg);
            copy.rebuild_heads();
            copy.rebuild_clock();
        }
        copy.write_all_private();
        copy
    }
}

/// Numbers the clocks of `log` from 0 without a hole, keeping the order of the entries.
///
/// In a log written by the rules every clock up to the highest has an entry, so only an entry
/// that jumped ahead of what it names changes more than its number: it also names an entry one
/// clock below it, as the rule for clocks asks. A key naming no entry of the log goes.
fn renumber(log: &mut [LogEntry], reg: &ModuleRegistry) {
    let mut at: BTreeMap<u64, LogKey> = BTreeMap::new();
    for key in log.iter().map(LogEntry::key) {
        let lowest = at.entry(key.lamport).or_insert(key);
        *lowest = (*lowest).min(key);
    }
    let clocks: BTreeMap<u64, u64> = at.keys().copied().zip(0..).collect();
    let anew = |key: LogKey| LogKey {
        lamport: clocks[&key.lamport],
        ..key
    };
    let lowest: Vec<LogKey> = at.into_values().map(anew).collect();
    let held: std::collections::HashSet<LogKey> = log.iter().map(LogEntry::key).collect();
    let mut rename = |keys: &mut Vec<LogKey>| {
        keys.retain(|key| held.contains(key));
        for key in keys {
            *key = anew(*key);
        }
    };
    for entry in log {
        entry.lamport = clocks[&entry.lamport];
        if let Some(seen) = &mut entry.seen {
            rename(seen);
            seen.retain(|key| key.lamport < entry.lamport);
            if let Some(below) = entry.lamport.checked_sub(1) {
                if seen.last().is_none_or(|last| last.lamport != below) {
                    let below =
                        usize::try_from(below).expect("there are fewer clocks than entries");
                    seen.push(lowest[below]);
                }
            }
        }
        match &mut entry.payload {
            LogPayload::MergeBranch {
                taken: Some(taken), ..
            } => rename(taken),
            LogPayload::Changes(changes) => {
                for change in changes {
                    if let Change::Resolve { settles: keys, .. }
                    | Change::DuplicateDocument { taken: keys, .. } = change
                    {
                        rename(keys);
                    }
                    if let Change::Transaction { args, .. }
                    | Change::Resolve {
                        args: Some(args), ..
                    } = change
                    {
                        if let Some(rename_keys) = reg.hooks(args.module).rename_keys {
                            rename_keys(args, &mut rename);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
