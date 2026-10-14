//! The reads a build makes, kept to repeat them on a caller's tracked view.

use assembly_module::references::insertable;
use assembly_module::AssemblyModule;
use modeling_module::ModelingModule;
use project::{AttachmentId, DataId, DocumentId, TrackedProjectView};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read {
    /// The module and persistent data of a part or assembly.
    Data(DataId),
    Session(DataId),
    Attachment(AttachmentId),
    /// The part an old insert step places by its document.
    Document(DocumentId),
    /// Whether `host` may place `source`.
    Placeable {
        host: DataId,
        source: DataId,
    },
}

impl Read {
    /// Makes this read on `view`, so its recorder holds it.
    pub fn repeat(self, view: &TrackedProjectView) {
        match self {
            Self::Data(data) => {
                if let Some(part) = view.open_data_by_id::<ModelingModule>(data) {
                    let _ = part.persistent();
                } else if let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) {
                    let _ = assembly.persistent();
                }
            }
            Self::Session(data) => {
                if let Some(part) = view.open_data_by_id::<ModelingModule>(data) {
                    let _ = part.session_data();
                } else if let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) {
                    let _ = assembly.session_data();
                }
            }
            Self::Attachment(id) => {
                let _ = view.attachment(id);
            }
            Self::Document(document) => {
                if let Some(document) = view.open_document(document) {
                    let _ = document.open_data_by_type::<ModelingModule>().next();
                }
            }
            Self::Placeable { host, source } => {
                let _ = insertable(view, host, source);
            }
        }
    }
}
