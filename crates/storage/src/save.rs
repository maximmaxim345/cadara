//! One save of a project folder: every file it writes, in the order that loses nothing when it
//! ends at any point (`docs/architecture.md` section 3.9).

use crate::files::{KeepDrafts, SaveError};
use crate::fs::{store, Changed, GuardedWriteError, Revision};
use crate::recovery::{OpenDraft, OpenDrafts};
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
    /// The files the project was given, `None` when the list beside the log names them.
    pub given: Option<project::GivenFiles>,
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
    /// [`project::Project::times_dropped`] of that log.
    pub dropped: u64,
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
    /// The drafts kept of the other branches, which `view` does not show.
    pub others: Vec<OpenDraft>,
    pub keep: KeepDrafts,
    pub registry: ModuleRegistry,
    /// The drafts of this window in the recovery file.
    pub(crate) file: OpenDrafts,
    /// The file may not hold those the last save took.
    pub due: bool,
    /// Whether to look into the file though no draft changed, as another window may have dropped
    /// one that is still open here.
    pub check: bool,
}

/// What a save did with the drafts of a view.
#[derive(Debug)]
pub enum SavedDrafts {
    Written(OpenDrafts),
    /// None changed, so the file was looked at and written only if another window dropped one.
    Looked(OpenDrafts),
    /// The recovery file held them already.
    Same,
    /// Left for a later save, since the log does not hold the changes made of the ones before.
    Held,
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
    /// How many files the list of those given to the project has now at least, `None` when it was
    /// not due.
    pub given: Option<std::io::Result<usize>>,
    /// The entries of the log it went over, how often that dropped some and what came of it.
    pub log: Option<(usize, u64, SavedLog)>,
    /// The view it took the drafts of, those of every branch and what came of them.
    pub drafts: Option<(Weak<ProjectView>, Vec<OpenDraft>, SavedDrafts)>,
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
            || matches!(self.drafts, Some((_, _, SavedDrafts::Written(_))))
    }
}

impl Save {
    /// Whether there is nothing to write.
    pub const fn is_empty(&self) -> bool {
        self.log.is_none()
            && self.given.is_none()
            && self.drafts.is_none()
            && matches!(self.beside, Ok(None))
    }

    /// Writes the files one after the other, ending at the first that fails.
    pub fn run(self, growing: &mut GrowingLog) -> Saved {
        let mut saved = Saved::default();
        saved.error = self.write(growing, &mut saved).err();
        saved
    }

    fn write(self, growing: &mut GrowingLog, saved: &mut Saved) -> Result<(), SaveError> {
        let mut held = self.held;
        // Before the log, since a log without a list says itself which files the project was given,
        // and by then it may hold entries of others.
        if let Some(given) = self.given {
            let count = given.files().len();
            let wrote = crate::beside::write_given(&self.folder, given);
            saved.given = Some(wrote.map(|()| count));
        }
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
            saved.log = Some((log.len, log.dropped, end));
        }
        // Only once the log is stored, so a draft that became a change and an entry that waited
        // are in one of the files at any moment. A browser has only queued that write by now.
        if let Some(mut drafts) = self.drafts {
            let mut kept = (drafts.keep)(&drafts.view, drafts.branch)?;
            kept.extend(drafts.others);
            let changed = drafts.due || drafts.file.changed(&kept);
            let end = if !changed && !drafts.check {
                SavedDrafts::Same
            } else if held {
                SavedDrafts::Held
            } else {
                let file = &mut drafts.file;
                file.write(&self.folder, kept.clone(), &drafts.registry)?;
                if changed {
                    SavedDrafts::Written(drafts.file)
                } else {
                    SavedDrafts::Looked(drafts.file)
                }
            };
            saved.drafts = Some((Arc::downgrade(&drafts.view), kept, end));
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
