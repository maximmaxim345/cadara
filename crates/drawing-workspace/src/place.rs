//! Where a new view goes on its sheet, and what a view lies on that it should not.

use crate::sheet_view::Place;
use drawing_module::{Area, Finite, Sheet};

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

/// The place on `sheet` for a new view of `size`, clear of its title block and of the views in
/// `taken`.
///
/// It is right of the last of them, else below it, else the free place nearest to the middle of
/// the room above the title block. Without a free place it is that middle.
#[must_use]
pub fn clear_place(sheet: &Sheet, taken: &[Area], size: [f64; 2]) -> Place {
    let middle = sheet.room().middle();
    let border = sheet.border().grown(-INSET);
    let block = sheet.title_block().grown(INSET);
    let clear = |at: &Place| {
        let new = Area::around(*at, size);
        border.holds(&new)
            && !block.overlaps(&new)
            && !taken.iter().any(|other| other.grown(GAP).overlaps(&new))
    };
    let beside = taken.last().and_then(|last| {
        let ([x, y], beside) = (last.middle(), last.size());
        let away = [0, 1].map(|axis| beside[axis].midpoint(size[axis]) + GAP);
        [[x + away[0], y], [x, y - away[1]]].into_iter().find(clear)
    });
    let [width, height] = sheet.size();
    let step = STEP.max(width.max(height) / STEPS);
    let steps = |axis: usize| {
        #[expect(clippy::cast_possible_truncation, reason = "a sheet is small")]
        let count = (sheet.size()[axis] / step) as i32;
        (-count..=count).map(move |index| f64::from(index).mul_add(step, middle[axis]))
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
