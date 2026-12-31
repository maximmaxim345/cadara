//! The attachments of this device, lent to a [`sync::Peer`].

use project::AttachmentId;
use std::collections::BTreeSet;
use std::path::Path;
use sync::{FileRead, Files};

/// The store of attachments in the projects root, which all projects of this device share.
pub struct DeviceFiles<'a> {
    pub root: &'a Path,
    /// Files the app is reading for its open projects, which a browser does in the background.
    pub loading: &'a BTreeSet<AttachmentId>,
}

impl<'a> DeviceFiles<'a> {
    #[must_use]
    pub const fn new(root: &'a Path, loading: &'a BTreeSet<AttachmentId>) -> Self {
        Self { root, loading }
    }
}

impl Files for DeviceFiles<'_> {
    fn read(&mut self, id: AttachmentId) -> FileRead {
        if self.loading.contains(&id) {
            return FileRead::Later;
        }
        // A browser reads blobs on request alone. The app requests those of an open project, and
        // one of another project comes over the connection.
        let path = storage::layout::attachment_path(self.root, id);
        let read = storage::fs::store().read(&path);
        let read = read.and_then(|stored| storage::layout::stored_attachment(&stored));
        match read {
            Ok(bytes) if AttachmentId::of(&bytes) == id => FileRead::Bytes(bytes),
            _ => FileRead::Missing,
        }
    }

    fn write(&mut self, id: AttachmentId, bytes: &[u8]) -> std::io::Result<()> {
        storage::layout::store_sent_attachment(self.root, id, bytes)
    }

    fn remove(&mut self, _id: AttachmentId) {
        // It stays, since a project that is closed may have the same file by now.
    }
}
