//! What a walk reads from the rest of its project.

use crate::operation::insert::InsertError;
use crate::persistent_data::BuiltModel;
use std::sync::Arc;

/// Builds the documents insert steps bring in.
pub trait ProjectInputs {
    /// The model of `document` built to its end.
    ///
    /// # Errors
    /// Returns [`InsertError`] when `document` can't be built for an insert.
    fn built(&self, document: project::DocumentId) -> Result<Arc<BuiltModel>, InsertError>;
}

/// [`ProjectInputs`] without a project, for building a model alone.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoProject;

impl ProjectInputs for NoProject {
    fn built(&self, _document: project::DocumentId) -> Result<Arc<BuiltModel>, InsertError> {
        Err(InsertError::Missing)
    }
}
