//! What a walk reads from the rest of its project.

use crate::operation::insert::InsertError;
use crate::persistent_data::BuiltModel;
use std::sync::Arc;

/// Builds the documents insert steps bring in and reads attachments.
pub trait ProjectInputs {
    /// The model of `document` built to its end.
    ///
    /// # Errors
    /// Returns [`InsertError`] when `document` can't be built for an insert.
    fn built(&self, document: project::DocumentId) -> Result<Arc<BuiltModel>, InsertError>;

    /// The bytes of a file attached to the project, `None` when the project lacks them.
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        None
    }
}

/// [`ProjectInputs`] without a project, for building a model alone.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoProject;

impl ProjectInputs for NoProject {
    fn built(&self, _document: project::DocumentId) -> Result<Arc<BuiltModel>, InsertError> {
        Err(InsertError::Missing)
    }
}
