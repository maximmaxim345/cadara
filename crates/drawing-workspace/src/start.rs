//! Creating a Drawing document in a project.

use design_tools::layout::{extent, model_size};
use drawing_module::tool::{changes, middle, DrawingTool, Refusal};
use drawing_module::{Direction, Drawing, DrawingModule, Shows, View};
use modeling_module::persistent_data::BuiltModel;
use project::{ChangeBuilder, DataId, DocumentId, ProjectView};
use std::collections::BTreeSet;
use uuid::Uuid;

/// Plans the drawing `at` of `source`, which built to `model`: a sheet with its front view.
///
/// # Errors
/// Returns [`Refusal::NoShape`] when `model` is empty.
pub fn start(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    at: project::Path,
    source: DataId,
    model: &BuiltModel,
) -> Result<(DocumentId, DataId), Refusal> {
    let direction = Direction::Front;
    let empty = Drawing::default();
    let tool = DrawingTool::new(&empty);
    let seen = model_size(model).map(|sides| extent(sides, direction.into()));
    let sheet = tool.new_sheet(Uuid::new_v4(), None, seen)?;
    let front = View::new(Shows::Model {
        source,
        direction,
        at: middle(&sheet),
        explosion: None,
        left_out: BTreeSet::new(),
    });
    let writes = tool.add_sheet(sheet, front)?;
    let mut document = view.create_document::<DrawingModule>(cb, at);
    let ids = (document.id, document.primary);
    let mut drawing = document.primary_data::<DrawingModule>();
    for change in changes(writes) {
        drawing.apply_persistent(change);
    }
    Ok(ids)
}
