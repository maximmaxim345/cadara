//! The reads a build makes, kept to repeat them on a caller's tracked view.

use crate::Kinds;
use assembly_module::references::insertable;
use assembly_module::AssemblyModule;
use project::{AttachmentId, DataId, TrackedProjectView};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Read {
    /// The module and persistent data of a part or assembly.
    Data(DataId),
    Session(DataId),
    Attachment(AttachmentId),
    /// The parameters of the assembly `part` sits inline in.
    Outer(DataId),
    /// Whether `host` may place `source`.
    Placeable {
        host: DataId,
        source: DataId,
    },
}

impl Read {
    /// Makes this read on `view`, so its recorder holds it.
    pub fn repeat(self, view: &TrackedProjectView, kinds: &Kinds) {
        match self {
            Self::Data(data) => {
                if let Some(kind) = view.module_of(data).and_then(|module| kinds.of(module)) {
                    kind.read(view, data, false);
                }
            }
            Self::Session(data) => {
                if let Some(kind) = view.module_of(data).and_then(|module| kinds.of(module)) {
                    kind.read(view, data, true);
                }
            }
            Self::Attachment(id) => {
                let _ = view.attachment(id);
            }
            Self::Outer(part) => {
                let host = view
                    .owner_of(part)
                    .and_then(|document| Some(view.open_document(document)?.primary()));
                if let Some(assembly) = host.and_then(|h| view.open_data_by_id::<AssemblyModule>(h))
                {
                    let _ = assembly.persistent();
                }
            }
            Self::Placeable { host, source } => {
                let _ = insertable(view, host, source);
            }
        }
    }
}
