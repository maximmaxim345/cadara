//! One save of a project folder: every file it writes, in the order that loses nothing when it
//! ends at any point (`docs/architecture.md` section 3.9).

use crate::files::{KeepDrafts, SaveError};
use crate::fs::{store, Changed, GuardedWriteError, Revision};
use crate::recovery::{DraftsMark, DraftsShare, OpenDraft};
use project::{
    Attachment, AttachmentId, BranchId, GrowingLog, ModuleRegistry, ProjectView, ToBytesError,
};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::{Arc, Weak};

/// What one save writes, taken from the project so that writing no longer needs it.
#[derive(Debug)]
pub struct Save {
    /// The projects root, whose store takes the attachments.
    pub root: PathBuf,
    /// The project folder.
    pub folder: PathBuf,
    /// The entries themselves are in the [`GrowingLog`] the save runs with.
    pub log: Option<SaveLog>,
    /// `None` when the recovery file holds the drafts of the view.
    pub drafts: Option<SaveDrafts>,
    /// The files beside the log, `None` when they hold what the project does.
    pub beside: Result<Option<SaveBeside>, ToBytesError>,
    /// The save before found the log of another writer, which the project has not joined yet.
    pub held: bool,
    /// How long it tries again while another window saves the project.
    pub patience: web_time::Duration,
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

/// The drafts open in `view`, which the save itself finds and serializes, as that takes long for a
/// large sketch with many undo steps.
#[derive(Debug)]
pub struct SaveDrafts {
    pub view: Arc<ProjectView>,
    /// The branch `view` shows.
    pub branch: BranchId,
    /// The drafts of every branch as last saved, of which `view` shows only those of its own.
    pub before: Vec<OpenDraft>,
    pub share: DraftsShare,
    pub keep: KeepDrafts,
    pub registry: ModuleRegistry,
    /// The drafts of this window the recovery file holds, `None` when that is not known.
    pub stored: Option<DraftsMark>,
}

/// The drafts a save took of a view and the other branches.
#[derive(Debug)]
pub struct TakenDrafts {
    pub view: Weak<ProjectView>,
    /// Those of every branch.
    pub drafts: Vec<OpenDraft>,
    pub share: DraftsShare,
    pub end: SavedDrafts,
}

/// What a save did with the drafts of a view.
#[derive(Debug)]
pub enum SavedDrafts {
    Written(DraftsMark),
    /// The recovery file held them already.
    Same,
    /// Left for a later save, since the log does not hold the changes made of the ones before.
    Held(DraftsMark),
}

#[derive(Debug)]
pub struct SaveBeside {
    /// [`project::Project::beside_mark`] of the files.
    pub mark: (u64, u64),
    pub files: crate::beside::Files,
}

/// How far a [`Save`] came.
#[derive(Debug, Default)]
pub struct Saved {
    pub attachments: Vec<AttachmentId>,
    /// The entries of the log it went over and what came of it.
    pub log: Option<(usize, SavedLog)>,
    pub drafts: Option<TakenDrafts>,
    pub beside: Option<(u64, u64)>,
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
        self.log.is_some()
            || self.beside.is_some()
            || matches!(
                self.drafts,
                Some(TakenDrafts {
                    end: SavedDrafts::Written(_),
                    ..
                })
            )
    }
}

impl Save {
    /// Whether there is nothing to write.
    pub const fn is_empty(&self) -> bool {
        self.log.is_none() && self.drafts.is_none() && matches!(self.beside, Ok(None))
    }

    /// Writes the files one after the other, ending at the first that fails.
    pub fn run(self, growing: &mut GrowingLog) -> Saved {
        let mut saved = Saved::default();
        saved.error = self.write(growing, &mut saved).err();
        saved
    }

    fn write(self, growing: &mut GrowingLog, saved: &mut Saved) -> Result<(), SaveError> {
        let mut held = self.held;
        if let Some(log) = self.log {
            // The log names its attachments, so they are stored first.
            for (id, attachment) in log.attachments {
                crate::layout::store_attachment(&self.root, id, &attachment)?;
                saved.attachments.push(id);
            }
            let bytes = growing.file();
            let path = crate::layout::log_path(&self.folder);
            let started = web_time::Instant::now();
            let wrote = loop {
                match store().write_guarded(&path, &bytes, log.base, log.backup.as_deref()) {
                    Err(GuardedWriteError::Write(e))
                        if e.kind() == ErrorKind::WouldBlock
                            && started.elapsed() < self.patience => {}
                    wrote => break wrote?,
                }
            };
            held = !wrote;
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
        // Only once the log is stored, so a draft that became a change and an entry that waited
        // are in one of the files at any moment. A browser has only queued that write by now.
        if let Some(drafts) = self.drafts {
            let mut kept = (drafts.keep)(&drafts.view, drafts.branch)?;
            kept.extend((drafts.before.iter().filter(|d| d.branch != drafts.branch)).cloned());
            let mut share = drafts.share;
            share.note_changes(&drafts.before, &kept);
            let (_, mark) = crate::recovery::body(&kept, &drafts.registry)?;
            let end = if drafts.stored == Some(mark) {
                SavedDrafts::Same
            } else if held {
                SavedDrafts::Held(mark)
            } else {
                share.write(&self.folder, &kept, &drafts.registry)?;
                SavedDrafts::Written(mark)
            };
            saved.drafts = Some(TakenDrafts {
                view: Arc::downgrade(&drafts.view),
                drafts: kept,
                share,
                end,
            });
        }
        if let (Some(beside), false) = (self.beside?, held) {
            beside.files.write(&self.folder)?;
            saved.beside = Some(beside.mark);
        }
        Ok(())
    }
}

/// A [`Save`] on its own thread, with what the thread hands back.
#[derive(Debug)]
pub struct Saving {
    thread: std::thread::JoinHandle<Landed>,
    started: web_time::Instant,
}

/// A finished [`Saving`].
#[derive(Debug)]
pub struct Landed {
    pub growing: GrowingLog,
    pub saved: Saved,
    /// The logs of other writers it found, which the store keeps for the thread that wrote.
    pub changed: Vec<Changed>,
}

impl Saving {
    /// Starts `save` on a thread of its own.
    ///
    /// # Errors
    /// Returns the [`std::io::Error`] of a thread that can't start. `growing` is gone then, so
    /// the next save takes the whole log.
    pub fn start(save: Save, mut growing: GrowingLog) -> std::io::Result<Self> {
        std::thread::Builder::new()
            .name("save".into())
            .spawn(move || {
                let saved = save.run(&mut growing);
                Landed {
                    growing,
                    saved,
                    changed: store().take_changed(),
                }
            })
            .map(|thread| Self {
                thread,
                started: web_time::Instant::now(),
            })
    }

    pub const fn started(&self) -> web_time::Instant {
        self.started
    }

    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    /// Waits for it to end, going on with its panic.
    pub fn land(self) -> Landed {
        self.thread
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }

    /// Waits for it to end, whatever comes of it.
    pub fn finish(self) {
        let _ = self.thread.join();
    }
}
