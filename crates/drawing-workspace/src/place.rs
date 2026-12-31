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

/// How level or upright a line has to be to become it, as the tangent of 5 degrees.
const STRAIGHT: f64 = 0.0875;

/// The end of a line at `at`, which started at `first`, or its start without one.
///
/// Within `reach` it goes to one of `marks`, else a line close to level or upright becomes that. A
/// start or a slanted line takes the X or the Y of a mark within `reach` as well.
#[must_use]
pub fn snapped(at: [f64; 2], marks: &[[f64; 2]], first: Option<[f64; 2]>, reach: f64) -> [f64; 2] {
    let far = |mark: &[f64; 2]| (mark[0] - at[0]).hypot(mark[1] - at[1]);
    let on_it = |mark: &&[f64; 2]| far(mark) <= reach && Some(**mark) != first;
    let near = marks.iter().filter(on_it);
    if let Some(mark) = near.min_by(|a, b| far(a).total_cmp(&far(b))) {
        return *mark;
    }
    let along = |axis: usize| {
        let near = marks.iter().map(|mark| mark[axis]);
        let near = near.filter(|mark| (mark - at[axis]).abs() <= reach);
        near.min_by(|a, b| (a - at[axis]).abs().total_cmp(&(b - at[axis]).abs()))
            .unwrap_or(at[axis])
    };
    let Some(first) = first else {
        return [along(0), along(1)];
    };
    let [x, y] = [0, 1].map(|axis: usize| (at[axis] - first[axis]).abs());
    if y <= x * STRAIGHT {
        [at[0], first[1]]
    } else if x <= y * STRAIGHT {
        [first[0], at[1]]
    } else {
        [along(0), along(1)]
    }
}
