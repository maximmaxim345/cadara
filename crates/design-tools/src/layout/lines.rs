//! Projecting views of a drawing.

use drawing_module::Seen;
use std::sync::Arc;
use view_lines::{Frame, ViewLine};

/// Projected lines shared by the sheet preview and file builder.
pub type SheetLines = Arc<Vec<ViewLine>>;

/// The direction as the line work knows it.
///
/// # Panics
/// Panics if a caller supplies axes that are not perpendicular.
#[must_use]
pub fn frame_of(seen: Seen) -> Frame {
    match seen {
        Seen::Iso => view_lines::Direction::Iso.frame(),
        Seen::Along { right, up } => Frame::new(right.map(f64::from), up.map(f64::from))
            .expect("the axes of a view are square to each other"),
    }
}
