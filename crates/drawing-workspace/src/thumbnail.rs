//! The thumbnail of a drawing: its first sheet, laid out and drawn as in its tab.

use crate::layout::wanted;
use crate::lines::{Lines, Trouble};
use crate::sheet_view::whole_sheet;
use drawing_module::DrawingModule;
use model_cache::ModelCache;
use project::{DataId, ProjectView};
use std::sync::Arc;
use workspace_kit::background;
use workspace_kit::ui::thumbnail::{Rendered, HEIGHT, WIDTH};

/// Draws the drawing `data` of `view` once `cache` worked out the lines of its views, or gives up
/// when what they show was dropped before, as after a delete.
pub async fn render(cache: Arc<ModelCache>, view: Arc<ProjectView>, data: DataId) -> Rendered {
    let mut lines = Lines::of_one_view();
    loop {
        // Listened for before looking, so nothing lands unnoticed in between.
        let landed = background::landed();
        if let Some(rendered) = rendered(&mut lines, &cache, &view, data) {
            return rendered;
        }
        landed.await;
    }
}

/// The thumbnail, `None` while `lines` waits for a model or its lines.
fn rendered(
    lines: &mut Lines,
    cache: &Arc<ModelCache>,
    view: &Arc<ProjectView>,
    data: DataId,
) -> Option<Rendered> {
    let Some(drawing) = view.open_data_by_id::<DrawingModule>(data) else {
        return Some(Rendered::Failed);
    };
    let drawing = drawing.persistent;
    let Some(sheet) = drawing.sheets().first() else {
        return Some(Rendered::Empty);
    };
    lines.catch_up(cache, view, &wanted(drawing, sheet));
    if !lines.settled() {
        return None;
    }
    let (mut sheet, troubles) = lines.lay_out(drawing, sheet);
    let failed = troubles.iter().any(|(_, trouble)| {
        matches!(
            trouble,
            Some(Trouble::Build | Trouble::Lines | Trouble::Part(_))
        )
    });
    if failed {
        return Some(Rendered::Failed);
    }
    sheet.views.retain(|view| view.picture.0.is_some());
    if sheet.views.is_empty() {
        return Some(Rendered::Empty);
    }
    // What was deleted or has no shape yet marks its view only in the tab.
    for view in &mut sheet.views {
        view.failed = false;
    }
    Some(Rendered::Image(whole_sheet(sheet, WIDTH, HEIGHT)))
}
