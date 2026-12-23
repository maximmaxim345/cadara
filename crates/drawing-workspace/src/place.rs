//! Where a new view goes on its sheet, and what keeps a view from fitting on it.

use crate::sheet_view::{Place, PlacedView, BINDING, BORDER};
use uuid::Uuid;

/// Millimeters of paper between a new view and the others.
const GAP: f64 = 10.0;
/// Millimeters of paper between a new view and the border.
const INSET: f64 = 5.0;
/// Millimeters of paper between the places tried for a new view.
const STEP: f64 = 5.0;

/// A view as it lies on its sheet: its middle, width and height in millimeters of paper.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Taken {
    pub at: Place,
    pub size: [f64; 2],
}

impl Taken {
    /// Whether the two overlap.
    #[must_use]
    pub fn covers(&self, other: &Self) -> bool {
        (0..2).all(|axis| {
            let reach = self.size[axis].midpoint(other.size[axis]);
            (self.at[axis] - other.at[axis]).abs() < reach - 1e-6
        })
    }

    /// Whether the two lie closer than [`GAP`] to each other.
    fn near(&self, other: &Self) -> bool {
        (0..2).all(|axis| {
            let reach = self.size[axis].midpoint(other.size[axis]) + GAP;
            // Room for rounding, so a view exactly at the gap is clear.
            (self.at[axis] - other.at[axis]).abs() < reach - 1e-6
        })
    }
}

/// Whether a view of `size` at `at` lies inside the border of `sheet`.
#[must_use]
pub fn inside(sheet: [f64; 2], at: Place, size: [f64; 2]) -> bool {
    within([BINDING, BORDER], sheet.map(|side| side - BORDER), at, size)
}

fn within(low: Place, high: Place, at: Place, size: [f64; 2]) -> bool {
    (0..2).all(|axis| {
        at[axis] - size[axis] / 2.0 >= low[axis] && at[axis] + size[axis] / 2.0 <= high[axis]
    })
}

/// The place inside the border of `sheet` for a new view of `size`, clear of the views in
/// `taken`.
///
/// It is right of the last of them, else below it, else the free place nearest to the middle of
/// the sheet. Without a free place it is the middle.
#[must_use]
pub fn clear_place(sheet: [f64; 2], taken: &[Taken], size: [f64; 2]) -> Place {
    let middle = sheet.map(|side| side / 2.0);
    let low = [BINDING, BORDER].map(|edge| edge + INSET);
    let high = sheet.map(|side| side - BORDER - INSET);
    let clear = |at: &Place| {
        let new = Taken { at: *at, size };
        within(low, high, *at, size) && !taken.iter().any(|other| other.near(&new))
    };
    let beside = taken.last().and_then(|last| {
        let away = [0, 1].map(|axis| last.size[axis].midpoint(size[axis]) + GAP);
        [
            [last.at[0] + away[0], last.at[1]],
            [last.at[0], last.at[1] - away[1]],
        ]
        .into_iter()
        .find(clear)
    });
    let steps = |axis: usize| {
        #[expect(clippy::cast_possible_truncation, reason = "a sheet is small")]
        let count = (sheet[axis] / 2.0 / STEP) as i32;
        (-count..=count).map(move |step| f64::from(step).mul_add(STEP, middle[axis]))
    };
    let from_middle = |at: &Place| (at[0] - middle[0]).hypot(at[1] - middle[1]);
    beside
        .or_else(|| {
            steps(0)
                .flat_map(|x| steps(1).map(move |y| [x, y]))
                .filter(clear)
                .min_by(|a, b| from_middle(a).total_cmp(&from_middle(b)))
        })
        .unwrap_or(middle)
}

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
