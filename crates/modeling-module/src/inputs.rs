//! What a walk reads from the rest of its project.

use std::sync::Arc;

/// Reads the files attached to the project.
pub trait ProjectInputs {
    /// The bytes of a file attached to the project, `None` when the project lacks them.
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        None
    }

    /// The parameters among `names` of the assembly the built part sits inline in.
    fn outer_parameters(&self, _names: &[String]) -> Vec<crate::expression::Parameter> {
        Vec::new()
    }
}

/// [`ProjectInputs`] without a project, for building a model alone.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoProject;

impl ProjectInputs for NoProject {}

impl ProjectInputs for project::ProjectView {
    fn attachment(&self, id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        Self::attachment(self, id).cloned()
    }
}
