//! Immutable binary files of a project, identified by the hash of their bytes.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;
use std::sync::{Arc, Mutex, OnceLock};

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
    id: OnceLock<AttachmentId>,
    memos: Mutex<HashMap<TypeId, Arc<OnceLock<Memo>>>>,
}

type Memo = Arc<dyn Any + Send + Sync>;

impl PartialEq for Attachment {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}

impl Eq for Attachment {}

/// The bytes of an attachment as a file of the store holds them.
struct Deflated(Vec<u8>);

/// What a module made of the bytes of an attachment.
pub struct KeptRead(Box<[u8]>);

impl std::ops::Deref for KeptRead {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for KeptRead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeptRead")
            .field("len", &self.len())
            .finish()
    }
}

impl Attachment {
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes: bytes.into_boxed_slice(),
            id: OnceLock::new(),
            memos: Mutex::default(),
        }
    }

    /// The id of the bytes, hashed on the first call.
    #[must_use]
    pub fn id(&self) -> AttachmentId {
        *self.id.get_or_init(|| AttachmentId::of(&self.bytes))
    }

    /// The value [`Self::memo`] keeps for `T`, `None` before the first call.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the memo lock.
    #[must_use]
    pub fn memoized<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        let memos = self
            .memos
            .lock()
            .expect("no code panics while holding the memo lock");
        let memo = memos.get(&TypeId::of::<T>());
        let memo = memo.and_then(|memo| memo.get().cloned());
        drop(memos);
        memo.map(|memo| {
            memo.downcast()
                .expect("memos are keyed by the type they hold")
        })
    }

    /// Keeps `deflated`, the bytes [`crate::format::deflate`] makes of these, until
    /// [`Self::take_deflated`] asks for them.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the memo lock.
    pub fn keep_deflated(&self, deflated: Vec<u8>) {
        self.memo(|_| Deflated(deflated));
    }

    /// The bytes [`crate::format::deflate`] makes of these, which takes a second per 50 MB in a
    /// browser unless [`Self::keep_deflated`] kept them.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the memo lock.
    #[must_use]
    pub fn take_deflated(&self) -> Vec<u8> {
        let kept = self
            .memos
            .lock()
            .expect("no code panics while holding the memo lock")
            .remove(&TypeId::of::<Deflated>());
        kept.and_then(|kept| Arc::into_inner(kept)?.into_inner())
            .and_then(|kept| kept.downcast::<Deflated>().ok())
            .and_then(Arc::into_inner)
            .map_or_else(|| crate::format::deflate(self), |kept| kept.0)
    }

    /// Keeps `read`, what a module made of the bytes and stored beside them, so it need not be
    /// made again, in place of what was kept before. It crosses to a replica with the attachment.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the memo lock.
    pub fn keep_read(&self, read: Vec<u8>) {
        let read: Memo = Arc::new(KeptRead(read.into_boxed_slice()));
        self.memos
            .lock()
            .expect("no code panics while holding the memo lock")
            .insert(TypeId::of::<KeptRead>(), Arc::new(OnceLock::from(read)));
    }

    /// The bytes of [`Self::keep_read`].
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the memo lock.
    #[must_use]
    pub fn kept_read(&self) -> Option<Arc<KeptRead>> {
        self.memoized()
    }

    /// Drops the bytes of [`Self::keep_read`], as when they turn out damaged.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the memo lock.
    pub fn forget_read(&self) {
        self.memos
            .lock()
            .expect("no code panics while holding the memo lock")
            .remove(&TypeId::of::<KeptRead>());
    }

    /// Drops the value [`Self::memo`] keeps for `T` when `is_stale` says so, so the next call
    /// computes it again.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the memo lock.
    pub fn forget_memo<T: Any + Send + Sync>(&self, is_stale: impl FnOnce(&T) -> bool) {
        let mut memos = self
            .memos
            .lock()
            .expect("no code panics while holding the memo lock");
        let kept = memos.get(&TypeId::of::<T>()).and_then(|memo| memo.get());
        let kept = kept.and_then(|kept| kept.downcast_ref::<T>());
        if kept.is_some_and(is_stale) {
            memos.remove(&TypeId::of::<T>());
        }
    }

    /// The value `compute` makes from the bytes, kept per type `T` as long as the attachment. Other
    /// threads asking for it meanwhile wait for the one computing it.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the memo lock.
    pub fn memo<T: Any + Send + Sync>(&self, compute: impl FnOnce(&[u8]) -> T) -> Arc<T> {
        let memo = Arc::clone(
            self.memos
                .lock()
                .expect("no code panics while holding the memo lock")
                .entry(TypeId::of::<T>())
                .or_default(),
        );
        let memo = memo.get_or_init(|| Arc::new(compute(&self.bytes)));
        Arc::clone(memo)
            .downcast()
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
