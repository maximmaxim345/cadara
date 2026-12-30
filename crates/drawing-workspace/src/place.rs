//! Why a view does not fit on screen, and where views can go on paper.

use crate::sheet_view::PlacedView;
use uuid::Uuid;

pub use drawing_module::tool::place::{clear_place, fine, over, way_clear, Over};

/// Why a sheet does not show all of a view, or shows it over the view it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Misfit {
    /// It is larger than the sheet.
    TooLarge,
    /// Part of it lies off the sheet until the view `root` moves, which is the view itself unless
    /// it is a side view.
    OffSheet { root: Uuid },
    /// A side view that lies over the view `of` it belongs to or off the sheet beside it.
    NoRoom {
        of: Uuid,
        /// The view to move for more room, `None` when the sheet is too small for them anyway.
        root: Option<Uuid>,
    },
}

/// What keeps `view` from fitting on a sheet of size `sheet` with all its `views`.
#[must_use]
pub fn misfit(sheet: [f64; 2], views: &[PlacedView], view: &PlacedView) -> Option<Misfit> {
    // Room for rounding, so a view that ends at the edge of the paper fits.
    const NEAR: f64 = 1e-6;
    let off = |axis: usize| {
        let half = view.size[axis] / 2.0;
        view.at[axis] - half < -NEAR || view.at[axis] + half > sheet[axis] + NEAR
    };
    if (0..2).any(|axis| view.size[axis] > sheet[axis] + NEAR) {
        return Some(Misfit::TooLarge);
    }
    let parent_of =
        |view: &PlacedView| views.iter().find(|v| Some(v.id) == view.rail.map(|r| r.of));
    let (Some(rail), Some(parent)) = (view.rail, parent_of(view)) else {
        return (off(0) || off(1)).then_some(Misfit::OffSheet { root: view.id });
    };
    // What the views in a row with it take at least, up to the one all of them move with.
    let mut row = view.size[rail.axis];
    let mut straight = true;
    let mut root = view;
    while let Some((beside, next)) = root.rail.zip(parent_of(root)) {
        straight &= (beside.axis, beside.way) == (rail.axis, rail.way);
        row += if straight { next.size[rail.axis] } else { 0.0 };
        root = next;
    }
    let apart = (view.at[rail.axis] - parent.at[rail.axis]) * rail.way;
    if apart < rail.touching - NEAR || off(rail.axis) {
        return Some(Misfit::NoRoom {
            of: rail.of,
            root: (row <= sheet[rail.axis] + NEAR).then_some(root.id),
        });
    }
    off(1 - rail.axis).then_some(Misfit::OffSheet { root: root.id })
}
