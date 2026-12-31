//! Which data of a document a command edits.
use project::{DataId, DocumentId, ProjectView};
use uuid::Uuid;

/// The primary data of `document`, `None` when there is no such document or the data belongs to
/// another one.
pub fn primary(view: &ProjectView, document: Uuid) -> Option<DataId> {
    let document = view.open_document(DocumentId::from_uuid(document))?;
    let data = document.primary();
    (view.owner_of(data) == Some(document.id)).then_some(data)
}

/// The data a command on `document` edits, its primary data.
///
/// The planner, the declaration of the writes and the checks of the host all ask here, so they
/// cannot come to different data. `None` when there is none.
#[must_use]
pub fn edited(view: &ProjectView, document: Uuid) -> Option<DataId> {
    primary(view, document)
}
