//! Copying a document (`docs/specs/duplicate.md` section 6).

use crate::oplog::{Change, LogPayload};
use crate::{DataId, DocumentId, ModuleRegistry, Path, Project, ProjectViewError, WriteRefusal};

/// Error of [`Project::duplicate_document`].
#[derive(thiserror::Error, Debug)]
pub enum DuplicateDocumentError {
    /// A module the log uses is not registered.
    #[error(transparent)]
    View(#[from] ProjectViewError),
    /// The document to copy is not in the open branch.
    #[error("The document {0:?} to copy is not in the project.")]
    UnknownDocument(DocumentId),
    #[error(transparent)]
    Refused(#[from] WriteRefusal),
}

impl Project {
    /// Copies the document `source` as the open branch shows it now to a new document at
    /// `path`. Data with an id fixed by its purpose takes the id fixed for the copy, the other
    /// data fresh ids.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered, `source` is missing from the
    /// open branch or the project takes no change now.
    pub fn duplicate_document(
        &mut self,
        source: DocumentId,
        path: Path,
        reg: &ModuleRegistry,
    ) -> Result<DocumentId, DuplicateDocumentError> {
        if let Some(refusal) = self.write_refusal() {
            return Err(refusal.into());
        }
        let view = self.create_view(reg)?;
        let document = view
            .open_document(source)
            .ok_or(DuplicateDocumentError::UnknownDocument(source))?;
        let data = document
            .data()
            .iter()
            .filter(|id| view.purpose_of(**id).is_none())
            .map(|id| (*id, DataId::new_v4()))
            .collect();
        let copy = DocumentId::new_v4();
        let taken = self.heads();
        self.write_entry(
            None,
            LogPayload::Changes(vec![Change::DuplicateDocument {
                source,
                branch: self.branch,
                taken,
                document: copy,
                path,
                data,
            }]),
        );
        Ok(copy)
    }
}
