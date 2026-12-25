//! The one user of an install, kept in `.library/user.json` of the projects folder
//! (`docs/specs/saved-format.md` section 14.10).

use super::library::{free_unreadable, relative};
use iced::time::{Duration, Instant};
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use storage::files::Autosave;
use storage::layout::library_dir;

/// The user of an install, with the display name its sessions record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallUser {
    pub id: project::UserId,
    /// `None` until the name is set where a session asks for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl InstallUser {
    /// A new user nobody named yet.
    #[must_use]
    pub fn new_random() -> Self {
        Self {
            id: project::UserId::new(),
            name: None,
        }
    }

    /// Sets `project` to write its sessions as this user.
    pub fn write_as(&self, project: &mut project::Project) {
        project.set_user(self.id, self.name.clone());
    }

    /// The user a file holds, `None` for one that does not read or names `local`, as whom no
    /// session of version 2 writes.
    fn read(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes)
            .ok()
            .filter(|user: &Self| user.id != project::UserId::local())
    }
}

/// Error reading or storing the user of an install.
#[derive(Debug, thiserror::Error)]
pub enum InstallUserError {
    #[error("{0}.")]
    Io(#[from] std::io::Error),
    #[error("{0}.")]
    Format(#[from] serde_json::Error),
    #[error("Another window stored an unreadable user.")]
    Unusable,
}

/// The user file held no user, so the install goes on as a new one.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum UserReset {
    #[error("The user of this install could not be read, so CADara made a new one and the cameras, sections and shown or hidden parts saved before no longer show. The file is kept as {0}.")]
    Kept(String),
    /// Kept where the user can't open it, in the browser's storage.
    #[error("The user of this install could not be read, so CADara made a new one and the cameras, sections and shown or hidden parts saved before no longer show.")]
    KeptUnseen,
}

/// What [`install_user`] found or stored.
#[derive(Debug)]
pub struct Installed {
    /// `None` while browser storage does not know yet, see [`storage::fs::Store::create_file`].
    pub user: Option<InstallUser>,
    /// Where a file that held no user is kept when `user` replaced it.
    pub kept: Option<PathBuf>,
}

/// The user of the install whose projects root is `root`: the one its file holds, else `new`.
///
/// `new` is stored unless another window stores one first, whose user this then gives. A file
/// that holds no user is kept as `user.unreadable.json` and replaced.
///
/// # Errors
/// Returns [`InstallUserError`] when the file can not be read, which leaves it as it is, or a
/// new one can not be stored.
pub fn install_user(root: &Path, new: &InstallUser) -> Result<Installed, InstallUserError> {
    let path = library_dir(root).join("user.json");
    let unusable = match storage::fs::store().read(&path) {
        Ok(bytes) => match InstallUser::read(&bytes) {
            Some(user) => {
                return Ok(Installed {
                    user: Some(user),
                    kept: None,
                })
            }
            None => Some((bytes, free_unreadable(root, "user"))),
        },
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let stored = storage::fs::store().create_file(
        &path,
        &serde_json::to_vec_pretty(new)?,
        unusable.as_ref().map(|(bytes, kept)| (&bytes[..], &**kept)),
    )?;
    let user = stored
        .map(|bytes| InstallUser::read(&bytes).ok_or(InstallUserError::Unusable))
        .transpose()?;
    Ok(Installed {
        user,
        kept: unusable.map(|(_, kept)| kept),
    })
}

/// The user this run of the app writes projects as, a new one until the install's is read or stored.
///
/// Projects may write changes as the new one but no user state, since the next start would not know
/// the user again.
#[derive(Debug, Clone)]
pub struct CurrentUser {
    user: InstallUser,
    stored: bool,
    /// Whether the app said that this user is not stored.
    told: bool,
    /// Where a file that held no user is kept since this user replaces it.
    kept: Option<String>,
    /// Earliest next attempt after a failed one, and the wait that led to it.
    retry: Option<(Instant, Duration)>,
}

impl Default for CurrentUser {
    fn default() -> Self {
        Self {
            user: InstallUser::new_random(),
            stored: false,
            told: false,
            kept: None,
            retry: None,
        }
    }
}

impl CurrentUser {
    #[must_use]
    pub const fn id(&self) -> project::UserId {
        self.user.id
    }

    #[must_use]
    pub const fn user(&self) -> &InstallUser {
        &self.user
    }

    /// Calls the user `name` from now on, also after the next start once the user is stored.
    ///
    /// # Errors
    /// Returns [`InstallUserError`] when the name can not be stored, which this run uses anyway.
    pub fn set_name(&mut self, root: &Path, name: String) -> Result<(), InstallUserError> {
        if self.user.name.as_ref() == Some(&name) {
            return Ok(());
        }
        self.user.name = Some(name);
        if self.stored {
            self.write(root)?;
        }
        Ok(())
    }

    fn write(&self, root: &Path) -> Result<(), InstallUserError> {
        let path = library_dir(root).join("user.json");
        storage::fs::store().write_atomic(&path, &serde_json::to_vec_pretty(&self.user)?)?;
        Ok(())
    }

    /// Whether the next start finds this user again.
    #[must_use]
    pub const fn stored(&self) -> bool {
        self.stored
    }

    /// Whether to say that this user is not stored, `true` once.
    pub const fn tells_error(&mut self) -> bool {
        !std::mem::replace(&mut self.told, true)
    }

    /// What to tell once this user replaced a file that held none, given once.
    pub fn take_reset(&mut self) -> Option<UserReset> {
        let kept = self.kept.take_if(|_| self.stored)?;
        Some(if cfg!(target_arch = "wasm32") {
            UserReset::KeptUnseen
        } else {
            UserReset::Kept(kept)
        })
    }

    /// Sets `project` to write its sessions as this user, its user state once the user is
    /// stored.
    pub fn write_as(&self, project: &mut project::Project) {
        self.user.write_as(project);
        project.hold_user_state(!self.stored);
    }

    /// Reads or stores the user when an attempt is due, waiting like autosave after a failed
    /// one. `None` when there was nothing to do.
    pub fn poll(&mut self, root: &Path, now: Instant) -> Option<Result<(), InstallUserError>> {
        let waits = self.retry.is_some_and(|(next, _)| now < next);
        (!self.stored && !waits).then(|| self.store(root, now))
    }

    /// Reads or stores the user right away unless it is stored.
    ///
    /// # Errors
    /// Returns [`InstallUserError`] when that fails, after which [`Self::poll`] tries again.
    pub fn store(&mut self, root: &Path, now: Instant) -> Result<(), InstallUserError> {
        if self.stored {
            return Ok(());
        }
        match install_user(root, &self.user) {
            Ok(Installed { user, kept }) => {
                if let Some(kept) = kept {
                    self.kept = Some(relative(root, &kept));
                }
                if let Some(user) = user {
                    // The window that stored its user is the one to tell of the file it replaced.
                    if user.id != self.user.id {
                        self.kept = None;
                    }
                    let named = self.user.name.take();
                    self.user = user;
                    self.stored = true;
                    self.retry = None;
                    if let Some(name) = named {
                        self.set_name(root, name)?;
                    }
                }
                Ok(())
            }
            Err(e) => {
                let wait = self.retry.map_or(Autosave::QUIET, |(_, wait)| {
                    (wait * 2).min(Autosave::MAX_RETRY_WAIT)
                });
                self.retry = Some((now + wait, wait));
                Err(e)
            }
        }
    }
}
