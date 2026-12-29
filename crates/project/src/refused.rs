//! Work the host of a live session refused, which its author keeps as a project of their own
//! (`docs/specs/sessions.md` section 6).

use crate::admission::Denial;
use crate::graph::Index;
use crate::history::LogKey;
use crate::oplog::LogEntry;
use crate::{BranchId, Project};
use std::collections::{BTreeMap, HashSet};
use uuid::Uuid;

/// Refused entries of a project with all that builds on them, and a copy of the project that
/// holds them.
#[derive(Debug)]
pub struct RefusedWork {
    copy: Project,
    refused: BTreeMap<LogKey, Denial>,
    /// The keys the refused entries have in the copy, which numbers its log anew when the clocks
    /// are used up.
    in_copy: Vec<LogKey>,
    changes_the_design: bool,
}

/// What the host refuses is not what the copy was made for any more: newer work builds on it,
/// which the copy lacks, or the host took it since.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("The refused changes are not those of the copy any more.")]
pub struct OutdatedCopy;

impl RefusedWork {
    /// A project under an id of its own with everything the guest's project holds, which takes
    /// changes like any other. Made again of the same work it has the same id, and of more work
    /// another one.
    #[must_use]
    pub const fn copy(&self) -> &Project {
        &self.copy
    }

    /// The entries the shared project lets go, each with the reason.
    #[must_use]
    pub const fn refused(&self) -> &BTreeMap<LogKey, Denial> {
        &self.refused
    }

    /// Whether `project` is a copy of this work written before, such as by an app that ended
    /// before it could let go of the work.
    #[must_use]
    pub fn is_kept_in(&self, project: &Project) -> bool {
        let held: HashSet<LogKey> = project.log.iter().map(LogEntry::key).collect();
        project.uuid == self.copy.uuid && self.in_copy.iter().all(|key| held.contains(key))
    }

    /// Whether the work is more than what its author hid, cut or turned for themselves.
    #[must_use]
    pub const fn changes_the_design(&self) -> bool {
        self.changes_the_design
    }

    /// The name of the copy of the project `name`, where `taken` tells the names in use.
    #[must_use]
    pub fn copy_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
        let mut copy = format!("{name} (offline copy)");
        let mut number = 1;
        while taken(&copy) {
            number += 1;
            copy = format!("{name} (offline copy {number})");
        }
        copy
    }
}

impl Project {
    /// Work a guest can move into an offline copy once the session is over.
    /// `waiting` lists only its own refused or unconfirmed entries. A lost receipt
    /// can leave a shared change among them. Keep everything a confirmed entry
    /// or another writer's work builds on, even indirectly.
    #[must_use]
    pub fn offline_work(&self, waiting: impl Iterator<Item = LogKey>) -> Option<RefusedWork> {
        let mut pending: HashSet<_> = waiting.collect();
        if pending.is_empty() {
            return None;
        }
        let index = Index::new(&self.log);
        // A host edit can have arrived and still be waiting for replay.
        for entry in self.waiting() {
            for named in index.names(entry) {
                pending.remove(&named);
            }
        }
        // Every entry names only lower keys, so a single backward pass suffices.
        let mut out = BTreeMap::new();
        for (key, entry) in index.entries.iter().rev() {
            if pending.contains(key) {
                out.insert(*key, Denial::Removed);
            } else {
                for named in index.names(entry) {
                    pending.remove(&named);
                }
            }
        }
        self.copy_work(out)
    }

    /// The entries of this project's log among `refused` with everything that builds on them,
    /// and the copy that keeps them. `None` when the log holds none of them.
    ///
    /// The caller stores [`RefusedWork::copy`] and then calls [`Project::drop_refused`]. Until
    /// then this project keeps the entries.
    #[must_use]
    pub fn refused_work(&self, refused: &BTreeMap<LogKey, Denial>) -> Option<RefusedWork> {
        // Most calls ask of nothing, which needs no look at the log.
        if refused.is_empty() {
            return None;
        }
        self.copy_work(self.with_what_builds_on(refused))
    }

    fn copy_work(&self, refused: BTreeMap<LogKey, Denial>) -> Option<RefusedWork> {
        if refused.is_empty() {
            return None;
        }
        // Of every key, since a copy of less may have been edited meanwhile.
        let name: Vec<u8> = refused
            .keys()
            .flat_map(|key| {
                let session = key.session.uuid().into_bytes().into_iter();
                session.chain(key.lamport.to_le_bytes())
            })
            .collect();
        let copy = self.editable_copy_as(Uuid::new_v5(&self.uuid, &name));
        let out = || {
            let log = self.log.iter().enumerate();
            log.filter(|(_, entry)| refused.contains_key(&entry.key()))
        };
        // The copy holds the entries in the same order, with what it wrote itself after them.
        let in_copy = out().map(|(at, _)| copy.log[at].key()).collect();
        let changes_the_design = out().any(|(_, entry)| entry.changes_the_design());
        Some(RefusedWork {
            copy,
            refused,
            in_copy,
            changes_the_design,
        })
    }

    fn with_what_builds_on(&self, refused: &BTreeMap<LogKey, Denial>) -> BTreeMap<LogKey, Denial> {
        let index = Index::new(&self.log);
        let mut out = BTreeMap::new();
        // Every entry names only lower keys.
        for (key, entry) in &index.entries {
            let named = || index.names(entry).into_iter().find(|k| out.contains_key(k));
            let denial = refused.get(key).copied();
            if let Some(denial) = denial.or_else(|| named().map(Denial::BuildsOn)) {
                out.insert(*key, denial);
            }
        }
        out
    }

    /// Takes the entries of `work` out of this project once its copy is stored, and remembers their
    /// keys, so neither another window nor an older file brings them back. The host does when it
    /// took them after all ([`Project::receive`]).
    ///
    /// Only for the peer of the guest, which knows what the host says of them by now.
    ///
    /// The log gets shorter only here, which [`Project::times_dropped`] tells. The sessions end,
    /// and a branch that is gone gives way to Main.
    ///
    /// # Errors
    /// Returns [`OutdatedCopy`] and drops nothing when a newer change of the design builds on the
    /// work, which then needs another copy. What only its author sees goes along, such as a camera
    /// saved since.
    pub fn drop_refused(&mut self, work: &RefusedWork) -> Result<(), OutdatedCopy> {
        let refused = self.with_what_builds_on(&work.refused);
        let mut log = self.log.iter();
        if log.any(|entry| {
            let key = entry.key();
            entry.changes_the_design()
                && refused.contains_key(&key)
                && !work.refused.contains_key(&key)
        }) {
            return Err(OutdatedCopy);
        }
        if refused.is_empty() {
            return Ok(());
        }
        let log = std::mem::take(&mut self.log);
        for entry in log {
            if refused.contains_key(&entry.key()) {
                self.received.let_go.insert(entry.key());
            } else {
                self.log.push(entry);
            }
        }
        self.received.mark += 1;
        self.positions.clear();
        self.forget_lookup();
        self.rebuild_heads();
        self.rebuild_clock();
        self.reset_session();
        self.times_dropped += 1;
        *self
            .history
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *self
            .replay
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.snapshots = std::sync::Mutex::default();
        let named = self.attachment_ids();
        std::sync::Arc::make_mut(&mut self.attachments).retain(|id, _| named.contains(id));
        if !Index::new(&self.log).created_among(self.branch, &self.keys()) {
            self.switch_branch(BranchId::main());
        }
        Ok(())
    }

    fn keys(&self) -> std::collections::BTreeSet<LogKey> {
        self.log.iter().map(LogEntry::key).collect()
    }

    /// How often [`Project::drop_refused`] made the log shorter, for what remembers positions in
    /// it.
    #[must_use]
    pub const fn times_dropped(&self) -> u64 {
        self.times_dropped
    }
}
