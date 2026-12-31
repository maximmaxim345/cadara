//! Which data of a document a command edits.
use assembly_module::host_of;
use modeling_module::ModelingModule;
use project::{DataId, DocumentId, ProjectView};
use uuid::Uuid;

/// The primary data of `document`, `None` when there is no such document or the data belongs to
/// another one.
pub fn primary(view: &ProjectView, document: Uuid) -> Option<DataId> {
    let document = view.open_document(DocumentId::from_uuid(document))?;
    let data = document.primary();
    (view.owner_of(data) == Some(document.id)).then_some(data)
}

/// The data a command on `document` reads and edits: its primary data, or the part `inline_part`
/// modeled in the assembly that is its primary data.
///
/// The planner, the declaration of the writes and the checks of the host all ask here, so they
/// cannot come to different data. `None` when there is no such document or the assembly does not
/// list the part as its own. The primary data has no second name as an inline part.
#[must_use]
pub fn edited(view: &ProjectView, document: Uuid, inline_part: Option<Uuid>) -> Option<DataId> {
    let primary = primary(view, document)?;
    let Some(part) = inline_part.map(DataId::from_uuid) else {
        return Some(primary);
    };
    let listed = host_of(view, part).is_some_and(|(host, _)| host == primary);
    (part != primary
        && listed
        && view.owner_of(part) == view.owner_of(primary)
        && view.open_data_by_id::<ModelingModule>(part).is_some())
    .then_some(part)
}
