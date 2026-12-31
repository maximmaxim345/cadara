//! Creating a Drawing document in a project.

use crate::{model_size, NoShape};
use drawing_module::{Direction, DrawingModule, DrawingTransaction};
use modeling_module::persistent_data::BuiltModel;
use project::{ChangeBuilder, DataId, DocumentId, ProjectView};

pub use design_tools::layout::{extent, first_sheet, middle, SCALES};

/// Plans the drawing `at` of `source`, which built to `model`: a sheet with its front view.
///
/// # Errors
/// Returns [`NoShape`] when `model` is empty.
pub fn start(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    at: project::Path,
    source: DataId,
    model: &BuiltModel,
) -> Result<(DocumentId, DataId), NoShape> {
    let (sheet, front) = first_sheet(source, Direction::Front, model_size(model))?;
    let mut document = view.create_document::<DrawingModule>(cb, at);
    let ids = (document.id, document.primary);
    let mut drawing = document.primary_data::<DrawingModule>();
    let id = sheet.id;
    drawing.apply_persistent(DrawingTransaction::AddSheet(sheet));
    drawing.apply_persistent(DrawingTransaction::AddView {
        sheet: id,
        view: front,
    });
    Ok(ids)
}
