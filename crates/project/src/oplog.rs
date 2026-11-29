//! On-disk log entry shape for the CRDT layer.
//!
//! Each [`LogEntry`] carries a totally-ordered `(lamport, session)` key.
//! Replicas that have seen the same set of entries produce identical
//! `Vec<LogEntry>` after sort by `(lamport, session)`.

use crate::attachment::{Attachment, AttachmentId};
use crate::branch::BranchId;
use crate::checkpoint::CheckpointId;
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
    pub(crate) payload: LogPayload,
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
    NewSession { user: UserId, branch: BranchId },
    /// Named position in the log. Display/audit only.
    // Future: rich metadata (title, description, author note) could live in a
    // dedicated `CheckpointModule` whose persistent data is a
    // `HashMap<CheckpointId, CheckpointInfo>`, matching the existing module
    // pattern. The id stays opaque; modules attach the rest.
    Checkpoint(CheckpointId),
    /// Declare a one-shot snapshot import of `from` into `into`. Undoable.
    MergeBranch { from: BranchId, into: BranchId },
}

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
}

impl Change {
    /// The data and arguments of a transaction on the persistent data of module `M`.
    #[must_use]
    pub fn transaction<M: Module>(
        &self,
    ) -> Option<(DataId, &<M::PersistentData as DataSection>::Args)> {
        match self {
            Self::Transaction { id, args } => args.downcast_ref::<M>().map(|args| (*id, &args.0)),
            _ => None,
        }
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
    AddAttachment(AttachmentId, std::sync::Arc<Attachment>),
}
