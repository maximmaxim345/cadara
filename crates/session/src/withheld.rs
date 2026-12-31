//! The attachments of this device that others named in a project and nobody gave, kept beside it.

use crate::{read_state, ReadStateError};
use project::{AttachmentId, Project, ProjectSource};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use sync::Withheld;
use uuid::Uuid;
use web_time::{Duration, Instant};

const VERSION: u32 = 1;

/// How long to wait before the file is written again after that failed.
const STORE_AGAIN: Duration = Duration::from_secs(5);

/// The file, which outlasts every session of the project, whoever hosts it.
#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    project: Uuid,
    #[serde(flatten)]
    withheld: Withheld,
}

/// What the file of a session's project holds.
#[derive(Debug, Default)]
pub struct KeptWithheld {
    stored: Withheld,
    /// When to write it again after that failed.
    again: Option<Instant>,
}

impl KeptWithheld {
    /// Reads the file of the `project` in the folder `folder`.
    pub fn read(folder: &Path, project: Uuid) -> Result<Self, ReadStateError> {
        let stored = read(folder, project)?;
        Ok(Self {
            stored,
            again: None,
        })
    }

    pub const fn stored(&self) -> &Withheld {
        &self.stored
    }

    /// Writes `withheld` unless the file holds it.
    pub fn store(&mut self, folder: &Path, project: Uuid, withheld: &Withheld) {
        if self.stored == *withheld || self.again.is_some_and(|again| Instant::now() < again) {
            return;
        }
        match write(folder, project, withheld) {
            Ok(()) => {
                self.stored.clone_from(withheld);
                self.again = None;
            }
            Err(error) => {
                log::error!("storing which files stay on this device failed: {error}");
                self.again = Some(Instant::now() + STORE_AGAIN);
            }
        }
    }
}

fn read(folder: &Path, project: Uuid) -> Result<Withheld, ReadStateError> {
    let path = storage::layout::withheld_path(folder);
    if !storage::fs::store().exists(&path) {
        return Ok(Withheld::default());
    }
    let file: File = read_state(&storage::fs::store().read(&path)?, VERSION)?;
    let file = Some(file).filter(|file| file.project == project);
    Ok(file.map_or_default(|file| file.withheld))
}

fn write(folder: &Path, project: Uuid, withheld: &Withheld) -> io::Result<()> {
    let file = File {
        version: VERSION,
        project,
        withheld: withheld.clone(),
    };
    let bytes = serde_json::to_vec(&file)?;
    storage::fs::store().write_atomic(&storage::layout::withheld_path(folder), &bytes)
}

/// The attachments of `project`, in the folder `folder`, that others only named. They are of other
/// projects of this device, so no export holds them.
///
/// # Errors
/// Returns [`ReadStateError`] when the file that names them does not read.
pub fn withheld_in(
    folder: &Path,
    project: &Project,
) -> Result<BTreeSet<AttachmentId>, ReadStateError> {
    let withheld = read(folder, project.uuid())?.now(project);
    Ok(withheld.files() & &project.attachment_ids())
}

/// Keeps what is withheld of `project`, in the folder `folder`, withheld of its copy too, for when
/// somebody hosts that. The copy has just been made in the folder `to`.
///
/// # Errors
/// Returns [`ReadStateError`] when that is not known or could not be stored.
pub fn keep_withheld_of_copy(
    folder: &Path,
    project: &Project,
    to: &Path,
    copy: &Project,
) -> Result<(), ReadStateError> {
    let withheld = read(folder, project.uuid())?.of_copy(project, copy);
    if !withheld.is_empty() {
        write(to, copy.uuid(), &withheld)?;
    }
    Ok(())
}
