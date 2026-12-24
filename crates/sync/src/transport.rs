//! What the caller lends a peer: the connection to another one and the files of this device.

use project::AttachmentId;

/// The most bytes of one message a [`Transport`] is given, what every `WebRTC` data channel takes.
pub const MAX_FRAME: usize = 64 * 1024;

/// Which promise a message needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    /// Every message arrives once and in order, or the connection is lost.
    Reliable,
    /// A message may arrive late, twice or never, since a newer one replaces it.
    Unsaved,
}

/// The connection is lost. Connecting again carries on where it stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("The connection is lost.")]
pub struct Disconnected;

/// One connection to one other peer, which moves whole messages of at most [`MAX_FRAME`] bytes.
pub trait Transport {
    /// Whether it takes another message now. A transport with a full buffer answers `false`, so
    /// a large file is read as it is sent and an edit made meanwhile goes in between.
    fn ready(&mut self) -> bool {
        true
    }

    /// # Errors
    /// Returns [`Disconnected`] when the connection is lost.
    fn send(&mut self, channel: Channel, message: Vec<u8>) -> Result<(), Disconnected>;

    /// The next message that arrived, `None` when there is none now.
    ///
    /// # Errors
    /// Returns [`Disconnected`] when the connection is lost and every message was given out.
    fn receive(&mut self) -> Result<Option<(Channel, Vec<u8>)>, Disconnected>;
}

/// What reading a file of this device gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileRead {
    Bytes(Vec<u8>),
    Missing,
    /// It is being read, as in the browser: a later call has it.
    Later,
}

/// The attachments this device has stored, named by the hash of their bytes. They may hold files
/// of other projects: a peer only sends those its log names.
pub trait Files {
    fn read(&mut self, id: AttachmentId) -> FileRead;

    /// Stores a file whose bytes match `id`, before the entry that needs it joins the log.
    ///
    /// # Errors
    /// Returns the [`std::io::Error`] of a failed write, which a later pump tries again.
    fn write(&mut self, id: AttachmentId, bytes: &[u8]) -> std::io::Result<()>;

    /// Removes a file stored with [`Files::write`] whose entry the project refused or never got.
    /// A device whose projects share their files keeps one that another project names.
    fn remove(&mut self, id: AttachmentId);
}

/// Keeps no file, for a project whose attachments are all in memory.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoFiles;

impl Files for NoFiles {
    fn read(&mut self, _id: AttachmentId) -> FileRead {
        FileRead::Missing
    }

    fn write(&mut self, _id: AttachmentId, _bytes: &[u8]) -> std::io::Result<()> {
        Ok(())
    }

    fn remove(&mut self, _id: AttachmentId) {}
}
