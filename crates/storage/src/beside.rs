//! The files of a project folder holding what the project keeps beside its log
//! (`docs/specs/saved-format.md` section 14.16).

use crate::files::SaveError;
use crate::fs::{store, Rewritten};
use project::GivenFiles;
use std::collections::BTreeSet;
use std::io::ErrorKind;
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
        Some(bytes) => store().write_atomic(path, &bytes)?,
        None if store().exists(path) => store().remove_file(path)?,
        None => {}
    }
    Ok(())
}

/// Joins `given` into the list of the files the project in the folder `folder` was given.
///
/// Other windows may have made the list longer, and nothing takes a file off it. One that does not
/// read is kept as [`crate::layout::GIVEN_UNREAD`] first, unless another one is kept there that
/// does not read either.
///
/// # Errors
/// Returns the [`std::io::Error`] of a failed read or write.
pub fn write_given(folder: &Path, mut given: GivenFiles) -> std::io::Result<()> {
    let store = store();
    let path = crate::layout::given_path(folder);
    let unread = folder.join(crate::layout::GIVEN_UNREAD);
    let read = |path: &Path| match store.read(path) {
        Ok(stored) => Ok(Some((GivenFiles::from_bytes(&stored), stored))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    };
    let listed = read(&path)?;
    let kept = read(&unread)?;
    if let Some((Ok(kept), _)) = &kept {
        given.join(kept);
    }
    if let (Some((Err(_), stored)), None | Some((Ok(_), _))) = (listed, kept) {
        store.write_atomic(&unread, &stored)?;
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
/// there. Returns the list when there is one that reads.
///
/// Other windows may have made it longer since the project was read. One kept aside may be of a
/// newer version that this one reads by now, and counts too.
pub fn join_given(folder: &Path, project: &mut project::Project) -> Option<GivenFiles> {
    join_list(&folder.join(crate::layout::GIVEN_UNREAD), project);
    join_list(&crate::layout::given_path(folder), project)
}

fn join_list(path: &Path, project: &mut project::Project) -> Option<GivenFiles> {
    let stored = match store().read(path) {
        Ok(stored) => stored,
        Err(e) if e.kind() == ErrorKind::NotFound => return None,
        Err(e) => {
            log::error!("reading {} failed: {e}", path.display());
            return None;
        }
    };
    let read = GivenFiles::from_bytes(&stored);
    let read = read.and_then(|list| project.read_given(&list).map(|()| list));
    read.inspect_err(|e| log::error!("the list {} is unusable: {e}", path.display()))
        .ok()
}

/// Whether the files the log in `folder` says the user of this install added are theirs: nothing
/// there shows that others wrote into it over a connection, or that a list of its files was lost.
fn is_own_log(folder: &Path) -> bool {
    use crate::layout::{GIVEN, GIVEN_LOCK, GIVEN_UNREAD};
    use crate::layout::{HOST_STATE, JOIN_STATE, VIEWER, WAITING};
    let lists = [GIVEN, GIVEN_UNREAD, GIVEN_LOCK];
    let sessions = [HOST_STATE, JOIN_STATE, VIEWER, WAITING];
    let mut traces = lists.into_iter().chain(sessions);
    traces.all(|name| !store().exists(&folder.join(name)))
}

/// Adds what the list of `project`, read from the folder `folder`, lacks, and writes it.
///
/// An app that kept no list may have written the log. Each file it names that is on this device
/// counts as given to the project unless another one here names it too, whoever its entry says
/// added it, since an entry can claim anybody. So users keep what they and their guests added, and
/// nobody gets a file of another project by naming it. A project in which nobody else wrote also
/// keeps what its user added to several.
fn complete_given(
    root: &Path,
    folder: &Path,
    project: &mut project::Project,
    registry: &project::ModuleRegistry,
) {
    let listed = join_given(folder, project);
    let is_own_log = is_own_log(folder);
    let mut open = project.attachment_ids();
    open.retain(|file| !project.is_given(*file) && crate::layout::has_attachment(root, *file));
    let of_user = project.files_of_user();
    let own = of_user.clone().filter(|_| is_own_log).unwrap_or_default();
    let (mut found, open): (BTreeSet<_>, _) = open.into_iter().partition(|file| own.contains(file));
    let others = crate::named::by_others(store(), root, folder, project, &open, registry);
    found.extend(open.difference(&others));
    if is_own_log && of_user.is_none() {
        // What the user added to several projects is still to be found, once they are known.
        project.note_given(found);
        return;
    }
    project.take_given(found);
    if let Some(given) = project
        .given_files()
        .filter(|given| listed.as_ref() != Some(given))
    {
        if let Err(e) = write_given(folder, given) {
            log::error!("listing the files of {} failed: {e}", folder.display());
        }
    }
}

/// Gives `project`, read from the folder `folder` under `root`, back what it kept beside its log.
///
/// A file that no longer reads counts as lost: other peers send what waited again, and which files
/// the project was given is found in its log. That happens before entries of others join it.
pub fn read(
    root: &Path,
    folder: &Path,
    project: &mut project::Project,
    registry: &project::ModuleRegistry,
) {
    complete_given(root, folder, project, registry);
    let bytes = |path: PathBuf| store().exists(&path).then(|| store().read(&path));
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
                project::ReadBesideError::Body(
                    project::FromBytesError::Json(_) | project::FromBytesError::TooDeep,
                ) => ReadError::DamagedView,
                other => other.into(),
            })
    });
    for (kept, read) in [("entries waiting for others", waiting), ("view", viewer)] {
        if let Some(Err(e)) = read {
            log::error!("dropping the {kept} kept in {}: {e}", folder.display());
        }
    }
}
