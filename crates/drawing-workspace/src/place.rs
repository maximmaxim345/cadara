//! Where a new view goes on its sheet, what a view lies on that it should not, and what keeps one
//! from fitting.

use crate::sheet_view::{Place, PlacedView};
use drawing_module::{Area, Finite, Sheet};
use uuid::Uuid;

/// Millimeters of paper between a new view and the others.
const GAP: f64 = 10.0;
/// Millimeters of paper between a new view and the border or the title block.
const INSET: f64 = 5.0;
/// Millimeters of paper between the places tried for a new view, more on paper so long that it
/// would have more than [`STEPS`].
const STEP: f64 = 5.0;
const STEPS: f64 = 250.0;

/// `at` in hundredths of a millimeter, finer than any printer.
#[must_use]
pub fn fine(at: f64) -> Finite {
    Finite::try_from((at * 100.0).round() / 100.0).unwrap_or_default()
}

/// What a view lies on that it should not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    Border,
    TitleBlock,
}

/// Whether `view` passes the border of `sheet` or lies on its title block, `None` when it does
/// neither.
#[must_use]
pub fn over(sheet: &Sheet, view: &Area) -> Option<Over> {
    if !sheet.border().holds(view) {
        return Some(Over::Border);
    }
    sheet
        .title_block()
        .overlaps(view)
        .then_some(Over::TitleBlock)
}

/// The place on `sheet` for a new view of `size`, clear of its title block, of the views in `taken`
/// and of the notes and dimensions in `marks`.
///
/// It is right of the last view, else below it, past the marks there, else the free place nearest
/// to the middle of the room above the title block. Without one it lies on marks, and without
/// room between the views it is that middle.
#[must_use]
pub fn clear_place(sheet: &Sheet, taken: &[Area], marks: &[Area], size: [f64; 2]) -> Place {
    let middle = sheet.room().middle();
    let border = sheet.border().grown(-INSET);
    let block = sheet.title_block().grown(INSET);
    let fits = |at: &Place| {
        let new = Area::around(*at, size);
        border.holds(&new)
            && !block.overlaps(&new)
            && !taken.iter().any(|other| other.grown(GAP).overlaps(&new))
    };
    let marked = |at: &Place| {
        let new = Area::around(*at, size).grown(INSET);
        marks.iter().any(|mark| mark.overlaps(&new))
    };
    let [width, height] = sheet.size();
    let step = STEP.max(width.max(height) / STEPS);
    let beside = taken.last().and_then(|last| {
        let ([x, y], beside) = (last.middle(), last.size());
        let away = [0, 1].map(|axis| beside[axis].midpoint(size[axis]) + GAP);
        let past = |start: Place, by: [f64; 2]| {
            let next = |at: &Place| Some([0, 1].map(|axis| at[axis] + by[axis]));
            std::iter::successors(Some(start), next)
                .take_while(fits)
                .find(|at| !marked(at))
        };
        past([x + away[0], y], [step, 0.0]).or_else(|| past([x, y - away[1]], [0.0, -step]))
    });
    let steps = |axis: usize| {
        #[expect(clippy::cast_possible_truncation, reason = "a sheet is small")]
        let count = (sheet.size()[axis] / step) as i32;
        (-count..=count).map(move |index| f64::from(index).mul_add(step, middle[axis]))
    };
    let rank = |at: &Place| (marked(at), (at[0] - middle[0]).hypot(at[1] - middle[1]));
    beside
        .or_else(|| {
            steps(0)
                .flat_map(|x| steps(1).map(move |y| [x, y]))
                .filter(fits)
                .map(|at| (rank(&at), at))
                .min_by(|(a, _), (b, _)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
                .map(|(_, at)| at)
        })
        .unwrap_or(middle)
}

/// The shortest way that brings all of `along`, which keep their places to each other, 5 mm inside
/// the border of `sheet`, clear of its title block and 10 mm from `others`, `None` without one.
#[must_use]
pub fn way_clear(sheet: &Sheet, along: &[Area], others: &[Area]) -> Option<[f64; 2]> {
    let border = sheet.border().grown(-INSET);
    let block = sheet.title_block().grown(INSET);
    // As far as the border lets them go either way.
    let ends = [0, 1].map(|axis| {
        let down = along.iter().map(|view| border.low[axis] - view.low[axis]);
        let up = along.iter().map(|view| border.high[axis] - view.high[axis]);
        [
            down.fold(f64::NEG_INFINITY, f64::max),
            up.fold(f64::INFINITY, f64::min),
        ]
    });
    if ends.iter().any(|[least, most]| least > most) {
        return None;
    }
    let ways = |axis: usize, past_block: fn(&Area, &Area) -> f64| {
        let [least, most] = ends[axis];
        let past = along.iter().map(move |view| past_block(&block, view));
        (std::iter::once(0.0).chain(past)).map(move |way| way.clamp(least, most))
    };
    let clear = |way: &[f64; 2]| {
        along.iter().all(|view| {
            let moved = Area {
                low: [0, 1].map(|axis| view.low[axis] + way[axis]),
                high: [0, 1].map(|axis| view.high[axis] + way[axis]),
            };
            !block.overlaps(&moved) && !others.iter().any(|other| other.grown(GAP).overlaps(&moved))
        })
    };
    let length = |way: &[f64; 2]| way[0].hypot(way[1]);
    ways(0, |block, view| block.low[0] - view.high[0])
        .flat_map(|x| ways(1, |block, view| block.high[1] - view.low[1]).map(move |y| [x, y]))
        .filter(clear)
        .min_by(|a, b| length(a).total_cmp(&length(b)))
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
