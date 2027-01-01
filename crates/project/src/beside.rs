//! What a project keeps beside its log, each in a file of its own, so a restart loses neither the
//! entries waiting for their history nor what a viewer turned and hid
//! (`docs/specs/saved-format.md` section 14.16). Neither is part of the project: a file that is
//! gone or no longer reads is dropped, and the project opens without it.

use crate::admission::SessionKey;
use crate::format;
use crate::history::LogKey;
use crate::module_data::{ModuleVersions, VersionError};
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::private::{Access, PrivateChange};
use crate::saved::{entry_modules, payload_modules, read_body, FromBytesError, ToBytesError};
use crate::user::UserId;
use crate::{BranchId, ModuleRegistry, Project};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Version of the body of both files.
const BESIDE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Waiting {
    version: u32,
    modules: ModuleVersions,
    uuid: uuid::Uuid,
    log: Vec<LogEntry>,
    /// The refused keys in the order they were refused, with the hash of the content refused.
    refused: Vec<(LogKey, String)>,
    /// The build whose bounds the refused keys were judged by, `None` from a build before them.
    #[serde(default)]
    judged_by: Option<Judge>,
    /// The keys this guest let go of, since the host refused their entries.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    let_go: BTreeSet<LogKey>,
}

/// What decides whether an entry is refused.
#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Judge {
    format: u16,
    modules: ModuleVersions,
}

impl Judge {
    fn of(reg: &ModuleRegistry) -> Self {
        Self {
            format: format::FORMAT_VERSION,
            modules: reg.versions(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Viewer {
    version: u32,
    modules: ModuleVersions,
    uuid: uuid::Uuid,
    user: UserId,
    access: Access,
    /// What the host gave a guest to make session ids from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<SessionKey>,
    /// Under the name the log of a project has, so the args upgrade the same way.
    log: Vec<Kept>,
}

/// User state of one branch, or of every branch.
#[derive(Serialize, Deserialize)]
struct Kept {
    branch: Option<BranchId>,
    payload: LogPayload,
}

/// Error reading a file a project keeps beside its log.
#[derive(thiserror::Error, Debug)]
pub enum ReadBesideError {
    #[error(transparent)]
    Body(#[from] FromBytesError),
    #[error("The file was written by a newer Hinagata.")]
    Newer,
    #[error("The file belongs to another project.")]
    OtherProject,
    #[error("The file holds more than user state.")]
    NotUserState,
}

impl From<VersionError> for ReadBesideError {
    fn from(error: VersionError) -> Self {
        Self::Body(error.into())
    }
}

impl Project {
    /// Moves with every change to what [`Project::waiting_to_bytes`] and
    /// [`Project::viewer_to_bytes`] write.
    #[must_use]
    pub const fn beside_mark(&self) -> (u64, u64) {
        (self.received.mark, self.private.mark)
    }

    /// The entries waiting for their history, the refused keys and those let go of, `None` when
    /// there are none.
    ///
    /// On the web, where a replay that crashes ends the page, entries waiting only for theirs are
    /// left out, so none can crash the project each time it opens. A peer sends them again.
    ///
    /// # Errors
    /// Returns [`ToBytesError`] when an entry fails to serialize.
    pub fn waiting_to_bytes(&self, reg: &ModuleRegistry) -> Result<Option<Vec<u8>>, ToBytesError> {
        let unsafe_to_keep = if cfg!(target_arch = "wasm32") {
            self.awaiting_replay()
        } else {
            BTreeSet::new()
        };
        let log: Vec<LogEntry> = self
            .waiting()
            .filter(|entry| !unsafe_to_keep.contains(&entry.key()))
            .filter(|entry| entry_modules(entry).all(|m| reg.version(m).is_some()))
            .cloned()
            .collect();
        let refused: Vec<(LogKey, String)> = self
            .refused()
            .iter()
            .filter_map(|key| {
                let hash = self.received.refused.get(key)?;
                Some((*key, hash.to_hex().to_string()))
            })
            .collect();
        let let_go = self.received.let_go.clone();
        if log.is_empty() && refused.is_empty() && let_go.is_empty() {
            return Ok(None);
        }
        encode(&Waiting {
            version: BESIDE_VERSION,
            modules: versions(log.iter().flat_map(entry_modules), reg)?,
            uuid: self.uuid,
            log,
            refused,
            judged_by: Some(Judge::of(reg)),
            let_go,
        })
        .map(Some)
    }

    /// Takes back what [`Project::waiting_to_bytes`] wrote, by the rules of
    /// [`Project::receive`]: an entry whose history the log holds by now joins it, or waits for
    /// a replay when the project defers its arrivals. Keys another version refused are forgotten,
    /// so a peer sends their entries again and this one judges them.
    ///
    /// # Errors
    /// Returns [`ReadBesideError`] and takes nothing when `bytes` are damaged, of a newer build
    /// or of another project.
    pub fn read_waiting(
        &mut self,
        bytes: &[u8],
        reg: &ModuleRegistry,
    ) -> Result<(), ReadBesideError> {
        let waiting: Waiting = read(bytes, reg)?;
        check(waiting.version, waiting.uuid, self)?;
        let judged_here = waiting.judged_by == Some(Judge::of(reg));
        for (key, hash) in waiting.refused.into_iter().filter(|_| judged_here) {
            if let Ok(hash) = blake3::Hash::from_hex(hash) {
                self.refuse(key, hash);
            }
        }
        self.received.let_go.extend(waiting.let_go);
        self.receive_again(&waiting.log, reg);
        Ok(())
    }

    /// What this project may write, the key a host gave it and the user state it keeps beside its
    /// log, `None` for a project of this install that keeps none.
    ///
    /// # Errors
    /// Returns [`ToBytesError`] when user state of an unregistered module is kept or fails to
    /// serialize.
    pub fn viewer_to_bytes(&self, reg: &ModuleRegistry) -> Result<Option<Vec<u8>>, ToBytesError> {
        let private = &self.private;
        let own = private.access == Access::Edit && private.key.is_none();
        if own && private.changes.is_empty() {
            return Ok(None);
        }
        let log: Vec<Kept> = private
            .changes
            .iter()
            .map(|kept| Kept {
                branch: kept.branch,
                payload: LogPayload::UserState(vec![kept.change.clone()]),
            })
            .collect();
        encode(&Viewer {
            version: BESIDE_VERSION,
            modules: versions(
                log.iter().flat_map(|kept| payload_modules(&kept.payload)),
                reg,
            )?,
            uuid: self.uuid,
            user: self.user,
            access: private.access,
            key: private.key,
            log,
        })
        .map(Some)
    }

    /// Takes back what [`Project::viewer_to_bytes`] wrote: what this project may write, and its
    /// user state when the user is still the same. While user state is held it waits for its user
    /// to turn out to be the one of this install.
    ///
    /// # Errors
    /// Returns [`ReadBesideError`] and takes nothing when `bytes` are damaged, of a newer build,
    /// of another project or hold more than user state.
    pub fn read_viewer(
        &mut self,
        bytes: &[u8],
        reg: &ModuleRegistry,
    ) -> Result<(), ReadBesideError> {
        let viewer: Viewer = read(bytes, reg)?;
        check(viewer.version, viewer.uuid, self)?;
        let mut kept = Vec::new();
        for Kept { branch, payload } in viewer.log {
            let LogPayload::UserState(changes) = payload else {
                return Err(ReadBesideError::NotUserState);
            };
            for change in changes {
                if !matches!(change, Change::UserTransaction { .. }) {
                    return Err(ReadBesideError::NotUserState);
                }
                kept.push(PrivateChange { branch, change });
            }
        }
        self.set_access(viewer.access);
        self.private.key = viewer.key;
        if viewer.user == self.user {
            self.private.changes = kept;
        } else if self.private.held {
            self.private.stored = Some((viewer.user, kept));
        }
        self.private.mark += 1;
        Ok(())
    }
}

fn versions(
    modules: impl Iterator<Item = crate::ModuleId>,
    reg: &ModuleRegistry,
) -> Result<ModuleVersions, ToBytesError> {
    modules
        .map(|module| {
            let version = reg
                .version(module)
                .ok_or(ToBytesError::UnknownModule(module))?;
            Ok((module, version))
        })
        .collect()
}

pub fn encode(body: &impl Serialize) -> Result<Vec<u8>, ToBytesError> {
    Ok(format::encode(&crate::deep::to_vec(body)?))
}

pub fn read<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    reg: &ModuleRegistry,
) -> Result<T, ReadBesideError> {
    Ok(read_body(bytes, reg)?.0)
}

fn check(version: u32, uuid: uuid::Uuid, project: &Project) -> Result<(), ReadBesideError> {
    if version > BESIDE_VERSION {
        return Err(ReadBesideError::Newer);
    }
    if uuid != project.uuid {
        return Err(ReadBesideError::OtherProject);
    }
    Ok(())
}
