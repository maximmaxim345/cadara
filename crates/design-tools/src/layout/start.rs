//! The first sheet of a drawing and the scale that fits the model.

use drawing_module::{Direction, Finite, Paper, Scale, Seen, Sheet, Shows, View};
use modeling_module::persistent_data::BuiltModel;
use project::DataId;

texts::area!(words, "drawing");

/// The sides of the box around a model along X, Y and Z, `None` for an empty one.
pub type Sides = Option<[f64; 3]>;

/// The sides of the exact box around `model`.
#[must_use]
pub fn model_size(model: &BuiltModel) -> Sides {
    model.shape.faces().next()?;
    let (low, high) = model.shape.bounding_box()?;
    Some([0, 1, 2].map(|axis| high[axis] - low[axis]))
}

/// The scales drawings are made at, largest first, as paper and model.
pub const SCALES: [(u32, u32); 10] = [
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
/// The share of the room above the title block that the first view with one beside and one below it
/// fill at most either way.
const FILL: f64 = 0.8;

/// What a drawing was asked of has nothing to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", words::drawing_no_shape())]
pub struct NoShape;

/// The first sheet of a drawing, level A4, with a view of `source`, a model of `sides`, in the
/// middle of the room above the title block.
///
/// # Errors
/// Returns [`NoShape`] for an empty model.
pub fn first_sheet(
    source: DataId,
    direction: Direction,
    sides: Sides,
) -> Result<(Sheet, View), NoShape> {
    let mut sheet = Sheet::new(texts::untranslated("Sheet 1"), Paper::A4, Scale::FULL);
    sheet.landscape = true;
    let [width, height, depth] = extent(sides.ok_or(NoShape)?, direction.into());
    sheet.scale = fitting([width + depth, height + depth], sheet.room().size());
    let view = View::new(Shows::Model {
        source,
        direction,
        at: middle(&sheet),
        explosion: None,
    });
    Ok((sheet, view))
}

/// Center of the space above the title block.
#[must_use]
pub fn middle(sheet: &Sheet) -> [Finite; 2] {
    sheet
        .room()
        .middle()
        .map(|at| Finite::try_from(at).unwrap_or_default())
}

/// The largest scale at which `size` fills no more than [`FILL`] of `room` either way.
fn fitting(size: [f64; 2], room: [f64; 2]) -> Scale {
    let fits = |scale: &Scale| (0..2).all(|axis| size[axis] * scale.factor() <= room[axis] * FILL);
    let mut scales = SCALES
        .into_iter()
        .filter_map(|(paper, model)| Scale::new(paper, model));
    scales
        .clone()
        .find(fits)
        .or_else(|| scales.next_back())
        .unwrap_or(Scale::FULL)
}

/// Width, height and depth of a box with `sides` as it is `seen`.
#[must_use]
pub fn extent(sides: [f64; 3], seen: Seen) -> [f64; 3] {
    let frame = super::lines::frame_of(seen);
    [frame.right(), frame.up(), frame.toward_viewer()]
        .map(|axis| (0..3).map(|i| sides[i] * axis[i].abs()).sum())
}
