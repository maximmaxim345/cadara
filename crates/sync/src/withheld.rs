//! Files of this device that are nobody else's business, though the project names them.

use crate::keys::Keys;
use project::{AttachmentId, LogKey, LogPayload, Project, SessionId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

/// Files other peers named and nobody gave this one. The device may hold them for another project,
/// so it gives them to nobody and lets nobody know.
///
/// Only two things release one: its bytes coming over a connection, or the user adding it to the
/// project on this device. An entry says who wrote it, but a host can write one in the name of its
/// guest, so what came over a connection releases nothing, whoever it says wrote it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Withheld {
    files: BTreeSet<AttachmentId>,
    /// The entries that came over a connection and name one of `files`.
    #[serde(default, skip_serializing_if = "Keys::is_empty")]
    came: Keys,
}

impl Withheld {
    #[must_use]
    pub fn contains(&self, file: &AttachmentId) -> bool {
        self.files.contains(file)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    #[must_use]
    pub const fn files(&self) -> &BTreeSet<AttachmentId> {
        &self.files
    }

    /// Adds `files`, which the entry at `key` names. It came over a connection.
    pub(crate) fn add(&mut self, key: LogKey, files: impl IntoIterator<Item = AttachmentId>) {
        self.files.extend(files);
        self.came.insert(key);
    }

    /// Takes in what `other` holds.
    pub(crate) fn join(&mut self, other: Self) {
        self.files.extend(other.files);
        // It adds them all, and more than a peer lists of another are no harm here.
        let _ = self.came.extend(other.came);
    }

    /// Notes that the user wrote the entry at `key`, which adds `file`. Nothing else than the
    /// bytes of the file releases it when that entry came over a connection.
    pub(crate) fn wrote(&mut self, key: &LogKey, file: AttachmentId) {
        if !self.came.contains(key) {
            self.release(file);
        }
    }

    /// A peer gave `file`.
    pub(crate) fn release(&mut self, file: AttachmentId) {
        self.files.remove(&file);
        self.forget_entries();
    }

    pub(crate) fn retain(&mut self, keep: impl FnMut(&AttachmentId) -> bool) {
        self.files.retain(keep);
        self.forget_entries();
    }

    fn forget_entries(&mut self) {
        if self.files.is_empty() {
            self.came = Keys::default();
        }
    }

    /// What is still withheld of `project`, without what its user added since this was kept. While
    /// no session runs nobody else looks.
    #[must_use]
    pub fn now(&self, project: &Project) -> Self {
        let mut now = self.clone();
        if now.is_empty() {
            return now;
        }
        let mut writers: HashMap<SessionId, bool> = HashMap::new();
        for entry in project.log() {
            let session = entry.key().session;
            if let LogPayload::NewSession { user, .. } = entry.payload() {
                writers
                    .entry(session)
                    .or_insert_with(|| *user == project.user());
            }
            if writers.get(&session) == Some(&true) {
                for file in entry.attachments() {
                    now.wrote(&entry.key(), file);
                }
            }
        }
        now
    }

    /// What is withheld of `copy`, a copy of `project` in a folder of its own, whose entries may
    /// have other keys.
    #[must_use]
    pub fn of_copy(&self, project: &Project, copy: &Project) -> Self {
        let mut of_copy = self.now(project);
        let files = &of_copy.files;
        let is_of_them = |file| files.contains(&file);
        let entries = copy.log().iter();
        let came = entries.filter(|entry| entry.attachments().any(is_of_them));
        of_copy.came = came.map(project::LogEntry::key).collect();
        of_copy
    }
}
