//! How large a model is, as a view sees it.

use drawing_module::Seen;
use modeling_module::persistent_data::BuiltModel;

/// The sides of the box around a model along X, Y and Z, `None` for an empty one.
pub type Sides = Option<[f64; 3]>;

/// The sides of the exact box around `model`.
#[must_use]
pub fn model_size(model: &BuiltModel) -> Sides {
    model.shape.faces().next()?;
    let (low, high) = model.shape.bounding_box()?;
    Some([0, 1, 2].map(|axis| high[axis] - low[axis]))
}

/// Width, height and depth of a box with `sides` as it is `seen`.
#[must_use]
pub fn extent(sides: [f64; 3], seen: Seen) -> [f64; 3] {
    let frame = super::lines::frame_of(seen);
    [frame.right(), frame.up(), frame.toward_viewer()]
        .map(|axis| (0..3).map(|i| sides[i] * axis[i].abs()).sum())
}
