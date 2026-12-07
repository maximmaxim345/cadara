//! Moving an inline part of an assembly into a Part document of its own.

use crate::assembly::AssemblyTransaction;
use crate::AssemblyModule;
use modeling_module::ModelingModule;
use project::{
    ChangeBuilder, DataId, DocumentId, FolderPath, MoveDataError, Path, PathCreationError,
    ProjectView,
};

/// Why an inline part can't move to its own document.
#[derive(Debug, thiserror::Error)]
pub enum OwnDocumentError {
    #[error("Only a part inside this assembly can move to its own document.")]
    NotInlinePart,
    #[error(transparent)]
    Name(#[from] PathCreationError),
    #[error(transparent)]
    Move(#[from] MoveDataError),
}

/// Plans moving the inline part `part` of `assembly` into a new Part
/// document beside the assembly's, named after the part, as one entry.
/// Its instances keep placing it.
///
/// # Errors
/// Returns [`OwnDocumentError`] when `part` is not an inline part of
/// `assembly` or the new document can't be created.
///
/// # Panics
/// If a [`ChangeBuilder`] of a different project was passed.
pub fn move_to_own_document(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    assembly: DataId,
    part: DataId,
) -> Result<DocumentId, OwnDocumentError> {
    let host = view
        .open_data_by_id::<AssemblyModule>(assembly)
        .ok_or(OwnDocumentError::NotInlinePart)?;
    let inline = host
        .persistent
        .parts()
        .iter()
        .find(|p| p.data == part)
        .ok_or(OwnDocumentError::NotInlinePart)?;
    let data = view
        .open_data_by_id::<ModelingModule>(part)
        .ok_or(OwnDocumentError::NotInlinePart)?;
    let folder = view
        .owner_of(assembly)
        .and_then(|document| Some(view.open_document(document)?.path()?.parent()))
        .unwrap_or(FolderPath::Root);
    let mut path = Path::in_folder(&folder, &inline.name)?;
    while view.path_taken(&path) {
        path = path.increment_name_suffix();
    }
    let document = data.move_to_new_document(cb, path)?;
    host.apply_persistent(AssemblyTransaction::RemoveInlinePart(part), cb);
    Ok(document)
}
