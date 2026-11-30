//! What a walk reads from the rest of its project.

use std::sync::Arc;

/// Reads the files attached to the project and the time.
pub trait ProjectInputs {
    /// The bytes of a file attached to the project, `None` when the project lacks them.
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        None
    }

    /// The time now, which bounds how long the walk spends explaining a failed step.
    fn now(&self) -> web_time::Instant {
        web_time::Instant::now()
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
