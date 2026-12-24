//! A new drawing of a part or an assembly, and the scale that fits it on its sheet.

use crate::sizes::{measure, Sides};
use drawing_module::{
    Direction, DrawingModule, DrawingTransaction, Finite, Paper, Scale, Sheet, Shows, View,
};
use modeling_module::persistent_data::BuiltModel;
use project::{ChangeBuilder, DataId, DocumentId, ProjectView};

/// The scales drawings are made at, largest first, as paper and model.
const SCALES: [(u32, u32); 10] = [
    (10, 1),
    (5, 1),
    (2, 1),
    (1, 1),
    (1, 2),
    (1, 5),
    (1, 10),
    (1, 20),
    (1, 50),
    (1, 100),
];
/// The share of a sheet's width and height that the first view with one beside and one below it
/// fill at most.
const FILL: f64 = 0.7;

/// What a drawing was asked of has nothing to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("There is nothing to draw yet. Model something first.")]
pub struct NoShape;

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
    let (sheet, front) = first_sheet(source, Direction::Front, measure(model))?;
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

/// The first sheet of a drawing, level A4, with a view of `source`, a model of `sides`, in its
/// middle.
pub fn first_sheet(
    source: DataId,
    direction: Direction,
    sides: Sides,
) -> Result<(Sheet, View), NoShape> {
    let mut sheet = Sheet::new("Sheet 1", Paper::A4, Scale::FULL);
    sheet.landscape = true;
    let [width, height, depth] = extent(sides.ok_or(NoShape)?, direction);
    sheet.scale = fitting([width + depth, height + depth], sheet.size());
    let view = View::new(Shows::Model {
        source,
        direction,
        at: middle(&sheet),
    });
    Ok((sheet, view))
}

pub fn middle(sheet: &Sheet) -> [Finite; 2] {
    sheet
        .size()
        .map(|side| Finite::try_from(side / 2.0).unwrap_or_default())
}

/// The largest scale at which `size` fills no more than [`FILL`] of `sheet` either way.
fn fitting(size: [f64; 2], sheet: [f64; 2]) -> Scale {
    let fits = |scale: &Scale| (0..2).all(|axis| size[axis] * scale.factor() <= sheet[axis] * FILL);
    let mut scales = SCALES
        .into_iter()
        .filter_map(|(paper, model)| Scale::new(paper, model));
    scales
        .clone()
        .find(fits)
        .or_else(|| scales.next_back())
        .unwrap_or(Scale::FULL)
}

/// Width, height and depth of a box with `sides` seen from `direction`.
pub fn extent(sides: [f64; 3], direction: Direction) -> [f64; 3] {
    let frame = crate::lines::frame_of(direction).frame();
    [frame.right(), frame.up(), frame.toward_viewer()]
        .map(|axis| (0..3).map(|i| sides[i] * axis[i].abs()).sum())
}
