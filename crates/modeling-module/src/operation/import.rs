//! Import steps: the solids of a file attached to the project.

use crate::step_error::ImportError;
use occara::step::{ReadWatch, StepReadError, StepTree};
use project::Attachment;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Import {
    /// The STEP file, stored as a project attachment.
    pub attachment: project::AttachmentId,
    /// Name of the imported file.
    pub file_name: String,
}

/// What reading an imported file gives.
pub type FileContents = Result<StepTree, StepReadError>;

/// What `file` holds, read on the first call and kept as long as `file`.
#[must_use]
pub fn contents(file: &Attachment) -> Arc<FileContents> {
    file.memo(|bytes| occara::step::read_tree(bytes, &ReadWatch::new()))
}

/// Reads `file` ahead of the steps that import it, seen and stopped through `watch`, and says
/// whether a step can. `None` when `watch` stopped it, which keeps nothing.
#[must_use]
pub fn read_ahead(file: &Attachment, watch: &ReadWatch) -> Option<Result<(), ImportError>> {
    let read = occara::step::read_tree(file, watch);
    if matches!(read, Err(StepReadError::Stopped)) {
        return None;
    }
    let kept = file.memo::<FileContents>(|_| read);
    Some(solids_of(&kept).map(|_| ()))
}

/// The contents of a file a step can import.
pub(crate) fn solids_of(contents: &FileContents) -> Result<&StepTree, ImportError> {
    let tree = contents.as_ref().map_err(|_| ImportError::Unreadable)?;
    if tree.flat.solids.is_empty() {
        return Err(if tree.missing_files.is_empty() {
            ImportError::NoSolids
        } else {
            ImportError::OtherFiles(tree.missing_files.clone())
        });
    }
    Ok(tree)
}
