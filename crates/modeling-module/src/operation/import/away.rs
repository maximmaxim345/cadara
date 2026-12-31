//! Where STEP files are read. A damaged one can crash the kernel, which ends the process, so an
//! app reads them in another one and takes over what that one read.

use super::{kept, FileContents};
use crate::step_error::ImportError;
use occara::step::{ReadWatch, StepReadError};
use project::{Attachment, AttachmentId};
use std::sync::OnceLock;

/// Has another process answer for the bytes of a STEP file with [`answer`]. The flag asks for
/// placements as the kernel reads them. What it gives once the watch stopped it doesn't matter.
pub type Away = fn(&[u8], bool, &ReadWatch) -> Result<Vec<u8>, ImportError>;

/// Where every STEP file is read once an app set it, else in the process that asks. On the web that
/// is a worker, which may end.
pub static AWAY: OnceLock<Away> = OnceLock::new();

/// What the STEP file `file` holds, or any error once `watch` stopped the read.
pub(super) fn read(file: &Attachment, as_kernel: bool, watch: &ReadWatch) -> FileContents {
    AWAY.get().map_or_else(
        || here(file, as_kernel, watch),
        |away| {
            let read = away(file, as_kernel, watch)?;
            // A program of another version than this one writes something else.
            kept::read(file.id(), &read).ok_or(ImportError::NoReader)
        },
    )
}

fn here(file: &[u8], as_kernel: bool, watch: &ReadWatch) -> FileContents {
    let read = if as_kernel {
        occara::step::read_tree_as_kernel(file, watch)
    } else {
        occara::step::read_tree(file, watch)
    };
    read.map_err(|error| match error {
        StepReadError::NotFinite => ImportError::Damaged,
        StepReadError::NoMemory => ImportError::NoMemory,
        StepReadError::Kernel(_) | StepReadError::Stopped => ImportError::Unreadable,
    })
}

/// Reads the bytes of a STEP file in this process for the one that asked through [`Away`].
///
/// # Errors
/// Returns why no step can import the file.
pub fn answer(file: &[u8], as_kernel: bool, watch: &ReadWatch) -> Result<Vec<u8>, ImportError> {
    let tree = here(file, as_kernel, watch)?;
    kept::write(AttachmentId::of(file), &tree).map_err(|_| ImportError::Damaged)
}
