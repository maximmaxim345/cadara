//! On-disk log entry shape for the CRDT layer.
//!
//! Each [`LogEntry`] carries a totally-ordered `(lamport, session)` key.
//! Replicas that have seen the same set of entries produce identical
//! `Vec<LogEntry>` after sort by `(lamport, session)`.

use crate::attachment::{Attachment, AttachmentId};
use crate::branch::BranchId;
use crate::checkpoint::CheckpointId;
use crate::history::LogKey;
use crate::module_data::{
    ErasedDataTransactionArgs, ErasedSessionDataTransactionArgs, ErasedSharedDataTransactionArgs,
    ErasedUserDataTransactionArgs, ModuleId,
};
use crate::user::{SessionId, UserId};
use crate::{DataId, DocumentId, FolderPath, Path};
use module::{DataSection, Module};
use serde::{Deserialize, Serialize};

/// Single entry in the project's log.
///
/// Replicas converge by sorting their union by `(lamport, session)`.
/// `wall_clock` is display-only and never read by replay.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogEntry {
    pub(crate) lamport: u64,
    pub(crate) session: SessionId,
    /// Milliseconds since the Unix epoch when the entry was made.
    pub(crate) wall_clock: u64,
    /// Data whose undo history holds this entry, `None` for the project's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) scope: Option<DataId>,
    /// The heads of its writer's history and the previous entry of its session, in key order.
    /// `None` for an entry of format version 1, which names no history.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) seen: Option<Vec<LogKey>>,
    pub(crate) payload: LogPayload,
}

impl LogEntry {
    /// An entry as another peer wrote it, which [`Project::receive`](crate::Project::receive)
    /// checks before it joins the log.
    #[must_use]
    pub const fn new(
        key: LogKey,
        wall_clock: u64,
        scope: Option<DataId>,
        seen: Option<Vec<LogKey>>,
        payload: LogPayload,
    ) -> Self {
        Self {
            lamport: key.lamport,
            session: key.session,
            wall_clock,
            scope,
            seen,
            payload,
        }
    }

    /// The entry as the file holds it.
    ///
    /// # Errors
    /// Returns the [`serde_json::Error`] of an entry that fails to serialize.
    pub fn to_json(&self) -> Result<Vec<u8>, serde_json::Error> {
        crate::deep::to_vec(self)
    }

    /// The entries of `json`, an array as the log of a file of this build holds them.
    ///
    /// # Errors
    /// Returns the [`serde_json::Error`] of a malformed entry or one of a module `reg` lacks.
    pub fn read_all(
        json: &[u8],
        reg: &crate::ModuleRegistry,
    ) -> Result<Vec<Self>, serde_json::Error> {
        let json = crate::deep::fold(json).map_err(serde::de::Error::custom)?;
        crate::saved::with_registry(reg, || serde_json::from_slice(&json))
    }

    /// Whether it changes what everybody sees of the project, unlike a session, a checkpoint or
    /// what a user hid, cut or turned for themselves.
    #[must_use]
    pub const fn changes_the_design(&self) -> bool {
        match self.payload {
            LogPayload::Changes(_)
            | LogPayload::Undo
            | LogPayload::Redo
            | LogPayload::MergeBranch { .. } => true,
            LogPayload::UserState(_)
            | LogPayload::NewSession { .. }
            | LogPayload::Checkpoint(_) => false,
        }
    }

    /// The bytes it takes in memory, without what a single change holds beside it.
    #[must_use]
    pub fn size(&self) -> usize {
        let (changes, taken) = match &self.payload {
            LogPayload::Changes(changes) | LogPayload::UserState(changes) => (changes.len(), 0),
            LogPayload::MergeBranch { taken, .. } => (0, taken.as_ref().map_or(0, Vec::len)),
            _ => (0, 0),
        };
        let keys = taken + self.seen.as_ref().map_or(0, Vec::len);
        size_of::<Self>() + changes * size_of::<Change>() + keys * size_of::<LogKey>()
    }

    /// The attachments this entry adds to the project, which it needs to show.
    pub fn attachments(&self) -> impl Iterator<Item = AttachmentId> + '_ {
        let changes = match &self.payload {
            LogPayload::Changes(changes) => changes.as_slice(),
            _ => &[],
        };
        changes.iter().filter_map(|change| match change {
            Change::AddAttachment(id) => Some(*id),
            _ => None,
        })
    }

    /// The rule of the stored form this entry breaks on its own (`docs/specs/saved-format.md`
    /// section 14.11). Whether its fixed ids derive from the root of its history is judged once
    /// that history is known.
    #[must_use]
    pub fn invalid(&self) -> Option<crate::Invalid> {
        crate::receive::invalid(self)
    }

    /// The bound of what another peer takes that this entry passes: a text longer than
    /// [`MAX_TEXT`](crate::MAX_TEXT), names nested deeper than
    /// [`MAX_NESTED`](crate::deep::MAX_NESTED), a number that is not finite, or args their module refuses
    /// (`module::DataSection::check`).
    #[must_use]
    pub fn past_bounds(&self, reg: &crate::ModuleRegistry) -> Option<crate::Invalid> {
        crate::bounds::past_bounds(self, reg)
    }

    /// The key that orders this entry in the log.
    #[must_use]
    pub const fn key(&self) -> LogKey {
        LogKey {
            lamport: self.lamport,
            session: self.session,
        }
    }

    /// The history its writer had, `None` for an entry of format version 1.
    #[must_use]
    pub fn seen(&self) -> Option<&[LogKey]> {
        self.seen.as_deref()
    }

    /// What it carries.
    #[must_use]
    pub const fn payload(&self) -> &LogPayload {
        &self.payload
    }

    /// The changes it groups, none for an undo, a redo or a merge.
    #[must_use]
    pub fn changes(&self) -> &[Change] {
        crate::receive::changes(self)
    }

    /// The data whose undo history holds it, `None` for the project's own.
    #[must_use]
    pub const fn scope(&self) -> Option<DataId> {
        self.scope
    }

    /// When it was written, by its writer's own clock.
    #[must_use]
    pub fn time(&self) -> std::time::SystemTime {
        std::time::UNIX_EPOCH + std::time::Duration::from_millis(self.wall_clock)
    }
}

/// What a [`LogEntry`] carries.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum LogPayload {
    /// Atomic group of changes recorded by one [`ChangeBuilder`](crate::ChangeBuilder)
    /// application. Undoable as one unit.
    Changes(Vec<Change>),
    /// Per-user state of `UserTransaction`s only: always active, never taking undo or clearing redo.
    UserState(Vec<Change>),
    /// Cancel the most recent live `Changes` or `MergeBranch` from this session.
    Undo,
    /// Reinstate the most recently cancelled entry from this session (LIFO).
    Redo,
    /// Declare a new session belonging to `user` on `branch`. Must appear in
    /// the log before any other entry referring to its `SessionId`.
    NewSession {
        user: UserId,
        branch: BranchId,
        /// The root of fixed ids, recorded when the writer's history held none.
        #[serde(skip_serializing_if = "Option::is_none")]
        root: Option<uuid::Uuid>,
        /// The writer's display name when the session started.
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Named position in the log. Display/audit only.
    // Future: rich metadata (title, description, author note) could live in a
    // dedicated `CheckpointModule` whose persistent data is a
    // `HashMap<CheckpointId, CheckpointInfo>`, matching the existing module
    // pattern. The id stays opaque; modules attach the rest.
    Checkpoint(CheckpointId),
    /// Declare a one-shot snapshot import of `from` into `into`. Undoable.
    MergeBranch {
        from: BranchId,
        into: BranchId,
        /// The heads of the source history the review showed. `None` for a merge of format
        /// version 1, which takes the source below its clock.
        #[serde(skip_serializing_if = "Option::is_none")]
        taken: Option<Vec<LogKey>>,
    },
}

/// The kind of review item every choice of this version settles.
pub const FIELD: &str = "field";

/// One change to the persistent state of a [`Project`](crate::Project).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Change {
    /// The primary data enters the document by a `CreateData` or `MoveData` in the same entry.
    CreateDocument {
        id: DocumentId,
        path: Path,
        primary: DataId,
    },
    DeleteDocument(DocumentId),
    RenameDocument {
        id: DocumentId,
        new_name: String,
    },
    MoveDocument {
        id: DocumentId,
        new_folder: FolderPath,
    },
    MoveFolder {
        old_path: Path,
        new_path: Path,
    },
    CreateFolder(Path),
    /// Removes the folder and its subfolders, after a `DeleteDocument` per document inside.
    DeleteFolder(Path),
    CreateData {
        id: DataId,
        module: ModuleId,
        owner: Option<DocumentId>,
    },
    DeleteData(DataId),
    MoveData {
        id: DataId,
        new_owner: Option<DocumentId>,
    },
    Transaction {
        id: DataId,
        args: ErasedDataTransactionArgs,
    },
    UserTransaction {
        id: DataId,
        args: ErasedUserDataTransactionArgs,
    },
    /// Records that the project holds this attachment. Replay ignores it.
    AddAttachment(AttachmentId),
    /// Creates data with an id fixed by its purpose and owner, keeping it when it exists.
    EnsureData {
        id: DataId,
        module: ModuleId,
        owner: Option<DocumentId>,
        purpose: String,
    },
    /// A choice settling a review item, which applies `args` to `id`.
    Resolve {
        /// The kind of item, `field` for every choice this version writes.
        kind: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<DataId>,
        /// The field, as the module's field hook names it.
        #[serde(
            default,
            deserialize_with = "present",
            skip_serializing_if = "Option::is_none"
        )]
        target: Option<serde_json::Value>,
        /// The competing writes the item held.
        settles: Vec<LogKey>,
        #[serde(skip_serializing_if = "Option::is_none")]
        args: Option<ErasedDataTransactionArgs>,
    },
    /// A copy of the document `source` as `branch` showed it at the history `taken`.
    DuplicateDocument {
        source: DocumentId,
        branch: BranchId,
        taken: Vec<LogKey>,
        document: DocumentId,
        path: Path,
        /// The id of the copy of every data with a random id the source holds, in its order.
        data: Vec<(DataId, DataId)>,
    },
}

/// Reads a field the file holds, so a JSON `null` stays a value and only a missing field is `None`.
fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<serde_json::Value>, D::Error> {
    serde_json::Value::deserialize(deserializer).map(Some)
}

impl Change {
    /// The module replaying and saving this change needs registered.
    #[must_use]
    pub const fn module(&self) -> Option<ModuleId> {
        match self {
            Self::CreateData { module, .. } | Self::EnsureData { module, .. } => Some(*module),
            Self::Transaction { args, .. }
            | Self::Resolve {
                args: Some(args), ..
            } => Some(args.module),
            Self::UserTransaction { args, .. } => Some(args.module),
            Self::Resolve { args: None, .. }
            | Self::CreateDocument { .. }
            | Self::DeleteDocument(_)
            | Self::RenameDocument { .. }
            | Self::MoveDocument { .. }
            | Self::MoveFolder { .. }
            | Self::CreateFolder(_)
            | Self::DeleteFolder(_)
            | Self::DeleteData(_)
            | Self::MoveData { .. }
            | Self::AddAttachment(_)
            | Self::DuplicateDocument { .. } => None,
        }
    }

    /// A transaction of module `M` on the persistent data `id`.
    #[must_use]
    pub fn new_transaction<M: Module>(
        id: DataId,
        args: <M::PersistentData as DataSection>::Args,
    ) -> Self {
        Self::Transaction {
            id,
            args: crate::module_data::DataTransactionArgs::<M>(args).into(),
        }
    }

    /// A transaction of module `M` on the user data `id`.
    #[must_use]
    pub fn new_user_transaction<M: Module>(
        id: DataId,
        args: <M::PersistentUserData as DataSection>::Args,
    ) -> Self {
        Self::UserTransaction {
            id,
            args: crate::module_data::UserDataTransactionArgs::<M>(args).into(),
        }
    }

    /// A choice settling the competing writes `settles` of `target` of the data `id`, which
    /// applies `args` of module `M`.
    #[must_use]
    pub fn new_choice<M: Module>(
        id: DataId,
        target: serde_json::Value,
        settles: Vec<LogKey>,
        args: <M::PersistentData as DataSection>::Args,
    ) -> Self {
        Self::Resolve {
            kind: FIELD.to_string(),
            id: Some(id),
            target: Some(target),
            settles,
            args: Some(crate::module_data::DataTransactionArgs::<M>(args).into()),
        }
    }

    /// The transaction on persistent data it applies, its own or that of a choice.
    pub(crate) const fn applied(&self) -> Option<(DataId, &ErasedDataTransactionArgs)> {
        match self {
            Self::Transaction { id, args }
            | Self::Resolve {
                id: Some(id),
                args: Some(args),
                ..
            } => Some((*id, args)),
            _ => None,
        }
    }

    /// The data and arguments of a transaction on the persistent data of module `M`, also of one a
    /// choice of a review writes.
    #[must_use]
    pub fn transaction<M: Module>(
        &self,
    ) -> Option<(DataId, &<M::PersistentData as DataSection>::Args)> {
        let (id, args) = self.applied()?;
        args.downcast_ref::<M>().map(|args| (id, &args.0))
    }
}

/// Non-persistent pending change recorded in a [`ChangeBuilder`](crate::ChangeBuilder).
///
/// `SessionTransaction` and `SharedTransaction` are applied to in-memory
/// shared/session state at `apply_changes` time without going into the log.
// Only used within this crate; pub(crate) is the right visibility but
// clippy's redundant_pub_crate fires inside a private module.
#[allow(clippy::redundant_pub_crate)]
#[derive(Clone, Debug)]
pub(crate) enum PendingChange {
    Change(Change),
    SessionTransaction {
        id: DataId,
        args: ErasedSessionDataTransactionArgs,
    },
    SharedTransaction {
        id: DataId,
        args: ErasedSharedDataTransactionArgs,
    },
    AddAttachment {
        attachment: std::sync::Arc<Attachment>,
        /// Whether the project is given the file with it ([`crate::Project::is_given`]).
        given: bool,
    },
}
