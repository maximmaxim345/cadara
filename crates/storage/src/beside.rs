//! The files of a project folder holding what the project keeps beside its log
//! (`docs/specs/saved-format.md` section 14.16).

use crate::files::SaveError;
use crate::fs::Rewritten;
use project::GivenFiles;
use std::path::{Path, PathBuf};

/// The files holding what a project keeps beside its log, `None` for what it keeps none of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    waiting: Option<Vec<u8>>,
    viewer: Option<Vec<u8>>,
    /// The viewer file may hold the state of the user of this install, who is not known yet, so
    /// it stays as it is.
    leave_viewer: bool,
}

impl Files {
    /// The files for what `project` keeps beside its log.
    ///
    /// # Errors
    /// Returns [`project::ToBytesError`] when an entry fails to serialize.
    pub fn of(
        project: &project::Project,
        registry: &project::ModuleRegistry,
    ) -> Result<Self, project::ToBytesError> {
        Ok(Self {
            waiting: project.waiting_to_bytes(registry)?,
            viewer: project.viewer_to_bytes(registry)?,
            leave_viewer: project.user_state_held(),
        })
    }

    /// Writes the files to the project folder `folder`, removing those there is nothing for.
    ///
    /// # Errors
    /// Returns [`SaveError`] when writing or removing one fails.
    pub fn write(self, folder: &Path) -> Result<(), SaveError> {
        replace(&crate::layout::waiting_path(folder), self.waiting)?;
        if self.leave_viewer {
            return Ok(());
        }
        replace(&crate::layout::viewer_path(folder), self.viewer)
    }
}

/// Writes what `project` keeps beside its log to its folder `folder`, removing the file of what it
/// keeps none of.
///
/// # Errors
/// Returns [`SaveError`] when serializing or writing fails.
pub fn write(
    folder: &Path,
    project: &project::Project,
    registry: &project::ModuleRegistry,
) -> Result<(), SaveError> {
    Files::of(project, registry)?.write(folder)
}

fn replace(path: &Path, bytes: Option<Vec<u8>>) -> Result<(), SaveError> {
    match bytes {
        Some(bytes) => crate::fs::store().write_atomic(path, &bytes)?,
        None if crate::fs::store().exists(path) => crate::fs::store().remove_file(path)?,
        None => {}
    }
    Ok(())
}

/// Joins `given` into the list of the files the project in the folder `folder` was given.
///
/// Other windows may have made the list longer, and nothing takes a file off it. One that does not
/// read is kept as [`crate::layout::GIVEN_UNREAD`] first.
///
/// # Errors
/// Returns the [`std::io::Error`] of a failed read or write.
pub fn write_given(folder: &Path, given: GivenFiles) -> std::io::Result<()> {
    let store = crate::fs::store();
    let path = crate::layout::given_path(folder);
    let unread = folder.join(crate::layout::GIVEN_UNREAD);
    match store.read(&path) {
        Ok(stored) if GivenFiles::from_bytes(&stored).is_err() => {
            store.write_atomic(&unread, &stored)?;
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => store.rename(&path, &unread)?,
        _ => {}
    }
    store.rewrite(
        &path,
        Box::new(move |stored| {
            let mut stored = stored
                .iter()
                .map(|bytes| GivenFiles::from_bytes(bytes).ok());
            let last = stored.next_back().flatten();
            let mut all = given.clone();
            for other in stored.flatten().chain(last.clone()) {
                all.join(&other);
            }
            if last.as_ref() == Some(&all) {
                return Ok(Rewritten::Same);
            }
            Ok(Rewritten::Bytes(all.to_bytes()?))
        }),
    )
}

/// Error of one file kept beside the log.
#[derive(thiserror::Error, Debug)]
enum ReadError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Body(#[from] project::ReadBesideError),
    #[error("The file is damaged.")]
    DamagedView,
}

/// Joins the list of files the project in the folder `folder` was given into `project`, open from
/// there. Returns whether there was one that reads.
///
/// Other windows may have made it longer since the project was read.
pub fn join_given(folder: &Path, project: &mut project::Project) -> bool {
    let path = crate::layout::given_path(folder);
    let read = match crate::fs::store().read(&path) {
        Ok(stored) => {
            GivenFiles::from_bytes(&stored).and_then(|stored| project.read_given(&stored))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return false,
        Err(e) => {
            log::error!("reading {} failed: {e}", path.display());
            return false;
        }
    };
    if let Err(e) = &read {
        log::error!("the list {} is unusable: {e}", path.display());
    }
    read.is_ok()
}

/// Gives `project`, read from the folder `folder`, back what it kept beside its log.
///
/// A file that no longer reads counts as lost: other peers send what waited again, and which files
/// the project was given is found in its log. It does so before entries of others join the project, which can claim any writer.
pub fn read(folder: &Path, project: &mut project::Project, registry: &project::ModuleRegistry) {
    if !join_given(folder, project) {
        project.find_given();
    }
    let bytes = |path: PathBuf| {
        let store = crate::fs::store();
        store.exists(&path).then(|| store.read(&path))
    };
    let waiting = bytes(crate::layout::waiting_path(folder)).map(|read| {
        project
            .read_waiting(&read?, registry)
            .map_err(ReadError::from)
    });
    let viewer = bytes(crate::layout::viewer_path(folder)).map(|read| {
        // A JSON error can repeat what it read, including a guest's session key.
        project
            .read_viewer(&read?, registry)
            .map_err(|error| match error {
                project::ReadBesideError::Body(project::FromBytesError::Json(_)) => {
                    ReadError::DamagedView
                }
                other => other.into(),
            })
    });
    for (kept, read) in [("entries waiting for others", waiting), ("view", viewer)] {
        if let Some(Err(e)) = read {
            log::error!("dropping the {kept} kept in {}: {e}", folder.display());
        }
    }
}
