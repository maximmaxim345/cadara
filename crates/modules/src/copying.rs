//! Copying a document into another project (`docs/specs/copy-to-project.md`).

use project::{
    ApplyError, AttachmentId, DataId, DocumentId, ModuleRegistry, PlanDocumentsError, Project,
    ProjectView, ProjectViewError, TakeDocumentsError, WriteRefusal,
};

/// Error of [`copy_document`], which then changed nothing.
#[derive(thiserror::Error, Debug)]
pub enum CopyDocumentError {
    #[error(transparent)]
    Refused(#[from] WriteRefusal),
    #[error(transparent)]
    View(#[from] ProjectViewError),
    #[error(transparent)]
    Take(#[from] TakeDocumentsError),
    #[error(transparent)]
    Plan(#[from] PlanDocumentsError),
    #[error(transparent)]
    Material(#[from] materials::CopyMaterialsError),
    #[error(transparent)]
    Apply(#[from] ApplyError),
}

/// What [`copy_document`] made in the other project.
#[derive(Debug, Clone)]
pub struct Copied {
    /// The copy of the document asked for.
    pub document: DocumentId,
    /// How many documents were copied, that one among them.
    pub count: usize,
    /// The data copied, each with its copy.
    pub data: Vec<(DataId, DataId)>,
}

/// Copies `document` of `source` into the open branch of `target`.
///
/// Every document it reads comes along, with the files they name and the materials they use, as
/// one change that Undo takes back. The materials it adds are a change of their own, which stays
/// like after every use of a material, also when a merge that brought one is undone. A file the
/// source was not given, as `is_given` tells, is only shown in the target too
/// ([`Project::is_given`]).
///
/// # Errors
/// Returns [`CopyDocumentError`] when `target` takes no change now or a part of the copy can't be
/// made. Then nothing was written.
pub fn copy_document(
    source: &ProjectView,
    document: DocumentId,
    is_given: impl Fn(AttachmentId) -> bool,
    target: &mut Project,
    reg: &ModuleRegistry,
) -> Result<Copied, CopyDocumentError> {
    if let Some(refusal) = target.write_refusal() {
        return Err(refusal.into());
    }
    let mut taken = source.take_documents(document, reg)?;
    let view = target.create_view(reg)?;
    let library = materials::library_id(target);
    let materials = materials::plan_copied(source, &mut taken, target, &view)?;
    let planned = target.plan_documents(&view, &taken, is_given, reg)?;
    // Whatever refuses a change refuses this one first, and both are checked by now.
    target.apply_changes_in(materials, library, reg)?;
    target.apply_changes(planned.changes, reg)?;
    Ok(Copied {
        document: planned.document,
        count: taken.count(),
        data: planned.data,
    })
}
