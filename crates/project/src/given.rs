//! Which files of this device a project was given.
//!
//! All projects of a device share its attachments, and anybody who may write to a project can
//! name one by its hash. So a project remembers those it was really given: the user added them
//! here, a peer sent their bytes, or the archive or project it was made of held them. Only those
//! leave the device. The list lies beside the log, outside the saved format
//! (`docs/specs/saved-format.md` section 14.16).

use crate::beside::ReadBesideError;
use crate::oplog::{LogEntry, LogPayload};
use crate::saved::FromBytesError;
use crate::user::{SessionId, UserId};
use crate::{AttachmentId, Project};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use uuid::Uuid;

/// Version of [`GivenFiles`].
const GIVEN_VERSION: u32 = 1;

/// What a project knows of the files it was given.
#[derive(Clone, Debug)]
pub struct Given {
    files: BTreeSet<AttachmentId>,
    /// It is not known yet which others were given before the project was loaded.
    unread: bool,
}

impl Given {
    /// Of a project that holds no file yet.
    pub const fn none() -> Self {
        Self {
            files: BTreeSet::new(),
            unread: false,
        }
    }

    /// Of a project read from its log alone.
    pub const fn unread() -> Self {
        Self {
            files: BTreeSet::new(),
            unread: true,
        }
    }

    pub fn add(&mut self, file: AttachmentId) {
        self.files.insert(file);
    }

    pub fn has(&self, file: AttachmentId) -> bool {
        self.files.contains(&file)
    }

    pub fn join(&mut self, other: &Self) {
        self.files.extend(&other.files);
    }
}

/// The files a project was given, as the file beside its log names them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GivenFiles {
    version: u32,
    project: Uuid,
    files: BTreeSet<AttachmentId>,
}

impl GivenFiles {
    /// Reads what [`GivenFiles::to_bytes`] wrote.
    ///
    /// # Errors
    /// Returns [`ReadBesideError`] when `bytes` are damaged or of a newer build.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ReadBesideError> {
        #[derive(Deserialize)]
        struct Version {
            version: u32,
        }
        let read = |e| ReadBesideError::Body(FromBytesError::Json(e));
        let Version { version } = serde_json::from_slice(bytes).map_err(read)?;
        if version > GIVEN_VERSION {
            return Err(ReadBesideError::Newer);
        }
        serde_json::from_slice(bytes).map_err(read)
    }

    /// # Errors
    /// Returns the [`serde_json::Error`] of a list that fails to serialize.
    pub fn to_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(self)
    }

    /// The project whose files these are.
    #[must_use]
    pub const fn project(&self) -> Uuid {
        self.project
    }

    #[must_use]
    pub const fn files(&self) -> &BTreeSet<AttachmentId> {
        &self.files
    }

    /// Takes in what `other` names, unless it is of another project.
    pub fn join(&mut self, other: &Self) {
        if self.project == other.project {
            self.files.extend(&other.files);
        }
    }
}

impl Project {
    /// Whether this project was given the file `id`, so it may leave the device with it. Any other
    /// one its log names is only shown: it may be here for another project.
    #[must_use]
    pub fn is_given(&self, id: AttachmentId) -> bool {
        self.given.has(id)
    }

    /// The files this project was given. No call takes one off.
    #[must_use]
    pub const fn given(&self) -> &BTreeSet<AttachmentId> {
        &self.given.files
    }

    /// Notes that the project was given `files`: a peer sent their bytes, or what the project is
    /// made of held them. Those a change adds here are noted with it.
    pub fn note_given(&mut self, files: impl IntoIterator<Item = AttachmentId>) {
        for file in files {
            self.given.add(file);
            if self.unlogged.contains(&file) && self.attachment_ids().contains(&file) {
                self.unlogged.remove(&file);
            }
        }
    }

    /// Notes that the project, just read, was given the files of its log among `held` beside those it
    /// knows of, and no other.
    pub fn take_given(&mut self, held: impl IntoIterator<Item = AttachmentId>) {
        let named = self.attachment_ids();
        self.note_given(held.into_iter().filter(|file| named.contains(file)));
        self.given.unread = false;
    }

    /// The files for the list beside the log, `None` while it is not known which were given
    /// before the project was loaded.
    #[must_use]
    pub fn given_files(&self) -> Option<GivenFiles> {
        (!self.given.unread).then(|| GivenFiles {
            version: GIVEN_VERSION,
            project: self.uuid,
            files: self.given.files.clone(),
        })
    }

    /// Joins the list `stored` read from beside the log of this project.
    ///
    /// # Errors
    /// Returns [`ReadBesideError::OtherProject`] and takes nothing when it is of another project.
    pub fn read_given(&mut self, stored: &GivenFiles) -> Result<(), ReadBesideError> {
        if stored.project != self.uuid {
            return Err(ReadBesideError::OtherProject);
        }
        self.note_given(stored.files.iter().copied());
        self.given.unread = false;
        Ok(())
    }

    /// The files of the log whose entries say that the user of this install added them, `None` while
    /// that user is not known ([`Project::hold_user_state`]).
    ///
    /// An entry can claim any writer, so this says nothing of a log others may have written into.
    #[must_use]
    pub fn files_of_user(&self) -> Option<BTreeSet<AttachmentId>> {
        if self.user_state_held() {
            return None;
        }
        let is_own = |entry: &&LogEntry| match entry.payload {
            // Before installs had users of their own every entry was of the local one.
            LogPayload::NewSession { user, .. } => user == self.user || user == UserId::local(),
            _ => false,
        };
        let own = self.log.iter().filter(is_own).map(|entry| entry.session);
        let own: HashSet<SessionId> = own.collect();
        let log = self.log.iter();
        let log = log.filter(|entry| own.contains(&entry.session));
        Some(log.flat_map(LogEntry::attachments).collect())
    }
}
