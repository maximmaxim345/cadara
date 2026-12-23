//! STEP files imported as new documents of a project.

use modeling_module::operation::import::Import;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use project::{
    Attachment, ChangeBuilder, DocumentId, FolderPath, Path as DocPath, PathCreationError,
    ProjectView,
};
use std::path::Path;
use std::sync::Arc;

/// Records in `cb` a document named after `file` in `folder`, numbered when
/// the name is taken, whose Import step holds `contents`, read ahead or not.
/// Returns the id of the new document.
///
/// # Errors
/// Returns [`PathCreationError`] when no document path can be made of the
/// name in `folder`.
///
/// # Panics
/// If a [`ChangeBuilder`] of a different project was passed.
pub fn add_document(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    folder: &FolderPath,
    file: &Path,
    contents: Arc<Attachment>,
) -> Result<DocumentId, PathCreationError> {
    let file_name = file
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let stem = file
        .file_stem()
        .map_or_else(|| "Imported".into(), |s| s.to_string_lossy().into_owned());
    let taken: Vec<String> = view.documents().map(|d| d.name().into_owned()).collect();
    let name = std::iter::once(stem.clone())
        .chain((2..=taken.len() + 1).map(|n| format!("{stem} {n}")))
        .find(|n| !taken.contains(n))
        .expect("one more name than documents leaves one free");
    let attachment = cb.add_shared_attachment(contents);
    let mut doc = view.create_document::<ModelingModule>(cb, DocPath::in_folder(folder, &name)?);
    let id = doc.id;
    doc.primary_data::<ModelingModule>()
        .apply_persistent(ModelingTransaction::Create(Create {
            id: uuid::Uuid::new_v4(),
            before: None,
            name: file_name.clone(),
            operation: ModelingOperation::Import(Import {
                attachment,
                file_name,
                placed_as_written: true,
                part: None,
            }),
            part_number: None,
        }));
    Ok(id)
}
