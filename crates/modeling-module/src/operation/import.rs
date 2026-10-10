//! Import steps: the solids of a file attached to the project.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Import {
    /// The STEP file, stored as a project attachment.
    pub attachment: project::AttachmentId,
    /// Name of the imported file.
    pub file_name: String,
}
