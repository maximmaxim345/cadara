//! One save of a project folder: every file it writes, in the order that loses nothing when it
//! ends at any point (`docs/architecture.md` section 3.9).

use crate::files::SaveError;
use crate::fs::{store, Revision};
use crate::recovery::KeptDraft;
use project::{Attachment, AttachmentId, GrowingLog};
use std::path::PathBuf;
use std::sync::Arc;

/// What one save writes, taken from the project so that writing no longer needs it.
#[derive(Debug)]
pub struct Save {
    /// The projects root, whose store takes the attachments.
    pub root: PathBuf,
    /// The project folder.
    pub folder: PathBuf,
    /// The entries themselves are in the [`GrowingLog`] the save runs with.
    pub log: Option<SaveLog>,
    /// The drafts for the recovery file, `None` when it holds them.
    pub drafts: Result<Option<SaveDrafts>, serde_json::Error>,
}

#[derive(Debug)]
pub struct SaveLog {
    /// Those the log names that are not stored yet.
    pub attachments: Vec<(AttachmentId, Arc<Attachment>)>,
    /// Entries of the log once it is stored.
    pub len: usize,
    pub base: Option<Revision>,
    pub backup: Option<PathBuf>,
}

#[derive(Debug)]
pub struct SaveDrafts {
    pub kept: Vec<KeptDraft>,
    /// The recovery file holding `kept`.
    pub file: Vec<u8>,
}

/// How far a [`Save`] came.
#[derive(Debug, Default)]
pub struct Saved {
    pub attachments: Vec<AttachmentId>,
    /// The entries of the log it went over and what came of it.
    pub log: Option<(usize, SavedLog)>,
    pub drafts: Option<Vec<KeptDraft>>,
    /// What ended it early.
    pub error: Option<SaveError>,
}

#[derive(Debug)]
pub enum SavedLog {
    /// The log now holds this, its old version is at `backup`.
    Written {
        revision: Revision,
        backup: Option<PathBuf>,
    },
    /// Another writer replaced the log, so it stayed.
    Held,
}

impl Saved {
    /// Whether it went over any file.
    pub const fn any(&self) -> bool {
        self.log.is_some() || self.drafts.is_some()
    }
}

impl Save {
    /// Whether there is nothing to write.
    pub const fn is_empty(&self) -> bool {
        self.log.is_none() && matches!(self.drafts, Ok(None))
    }

    /// Writes the files one after the other, ending at the first that fails.
    pub fn run(self, growing: &mut GrowingLog) -> Saved {
        let mut saved = Saved::default();
        saved.error = self.write(growing, &mut saved).err();
        saved
    }

    fn write(self, growing: &mut GrowingLog, saved: &mut Saved) -> Result<(), SaveError> {
        if let Some(log) = self.log {
            // The log names its attachments, so they are stored first.
            for (id, attachment) in log.attachments {
                crate::layout::store_attachment(&self.root, id, &attachment)?;
                saved.attachments.push(id);
            }
            let bytes = growing.file();
            let wrote = store().write_guarded(
                &crate::layout::log_path(&self.folder),
                &bytes,
                log.base,
                log.backup.as_deref(),
            )?;
            let end = if wrote {
                SavedLog::Written {
                    revision: Revision::of(&bytes),
                    backup: log.backup,
                }
            } else {
                SavedLog::Held
            };
            saved.log = Some((log.len, end));
        }
        // After the log, so a draft that became a change is in one of the files at any moment.
        if let Some(SaveDrafts { kept, file }) = self.drafts? {
            crate::recovery::replace(&self.folder, &file, kept.is_empty())?;
            saved.drafts = Some(kept);
        }
        Ok(())
    }
}
