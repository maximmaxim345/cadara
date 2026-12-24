//! The lines of a bent part laid flat, drawn beside the folded one.

use glam::Vec3;

/// What the Flat pattern tool shows of a part, as polylines in the space of the model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FlatLines {
    /// The outline of the flat sheet with its openings and pockets.
    pub outline: Vec<Vec<Vec3>>,
    /// The middle of each bend, drawn dashed.
    pub bends: Vec<Vec<Vec3>>,
    /// What the bend or status line under the pointer is about.
    pub lit: Vec<Vec<Vec3>>,
    /// The edges of the folded part that errors and warnings are about.
    pub doubted: Vec<Vec<Vec3>>,
}

impl FlatLines {
    /// The least and the greatest corner of the flat sheet.
    #[must_use]
    pub fn bounds(&self) -> super::state::SceneBounds {
        let mut points = self.outline.iter().flatten();
        let first = *points.next()?;
        Some(points.fold((first, first), |(low, high), p| (low.min(*p), high.max(*p))))
    }
}
