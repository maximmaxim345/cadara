//! Immutable binary files of a project, identified by the hash of their bytes.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

/// BLAKE3 hash of an attachment's bytes, written as 64 hex digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AttachmentId([u8; blake3::OUT_LEN]);

impl AttachmentId {
    /// The id of an attachment holding `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }

    /// The id with this hash, for messages of another peer.
    #[must_use]
    pub const fn from_bytes(hash: [u8; blake3::OUT_LEN]) -> Self {
        Self(hash)
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; blake3::OUT_LEN] {
        &self.0
    }
}

impl fmt::Display for AttachmentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(blake3::Hash::from_bytes(self.0).to_hex().as_str())
    }
}

impl fmt::Debug for AttachmentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AttachmentId({self})")
    }
}

/// Error parsing an [`AttachmentId`] from text.
#[derive(thiserror::Error, Debug)]
#[error("An attachment id must be 64 hex digits.")]
pub struct ParseAttachmentIdError;

impl FromStr for AttachmentId {
    type Err = ParseAttachmentIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        blake3::Hash::from_hex(s)
            .map(|hash| Self(*hash.as_bytes()))
            .map_err(|_| ParseAttachmentIdError)
    }
}

impl Serialize for AttachmentId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for AttachmentId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// The bytes of one attachment, with values computed from them.
pub struct Attachment {
    bytes: Box<[u8]>,
    memos: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
}

impl Attachment {
    pub(crate) fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes: bytes.into_boxed_slice(),
            memos: Mutex::default(),
        }
    }

    /// The value `compute` makes from the bytes, kept per type `T` as long as the attachment.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the memo lock.
    pub fn memo<T: Any + Send + Sync>(&self, compute: impl FnOnce(&[u8]) -> T) -> Arc<T> {
        let key = TypeId::of::<T>();
        let cached = self
            .memos
            .lock()
            .expect("no code panics while holding the memo lock")
            .get(&key)
            .cloned();
        let memo = cached.unwrap_or_else(|| {
            let computed: Arc<dyn Any + Send + Sync> = Arc::new(compute(&self.bytes));
            Arc::clone(
                self.memos
                    .lock()
                    .expect("no code panics while holding the memo lock")
                    .entry(key)
                    .or_insert(computed),
            )
        });
        memo.downcast()
            .expect("memos are keyed by the type they hold")
    }
}

impl std::ops::Deref for Attachment {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl fmt::Debug for Attachment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Attachment")
            .field("len", &self.bytes.len())
            .finish_non_exhaustive()
    }
}

/// Bytes of the attachments a replica holds, shared by its views.
pub type AttachmentStore = Arc<HashMap<AttachmentId, Arc<Attachment>>>;
