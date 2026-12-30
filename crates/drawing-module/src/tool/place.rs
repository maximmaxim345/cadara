//! Where to put a view or note on a sheet of paper.

use crate::{Area, Finite, Sheet};

/// Millimeters of paper, X to the right and Y up.
pub type Place = [f64; 2];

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

/// Where a new note starts: on the left of `sheet` just above the title block, or above the notes
/// there, with room for two more lines.
#[must_use]
pub fn note_place(sheet: &Sheet) -> [Finite; 2] {
    /// Millimeters of paper from the border to a new note, and between it and the one above.
    const NOTE_INSET: f64 = 10.0;

    let room = sheet.room();
    let x = room.low[0] + NOTE_INSET;
    let taken = |y: f64| {
        (sheet.notes().iter()).any(|note| {
            let [left, top] = note.at.map(Finite::get);
            let bottom = note.text.lines().fold(top, |y, _| y - NOTE_INSET);
            (left - x).abs() < NOTE_INSET && y < top + NOTE_INSET && y > bottom
        })
    };
    let mut y = 2.0f64.mul_add(NOTE_INSET, room.low[1]);
    while taken(y) && y < room.high[1] - NOTE_INSET {
        y += NOTE_INSET;
    }
    [x, y].map(fine)
}

/// Whether the number of a new dimension takes the place across its view, not the `usual` one.
///
/// It does when the dimension covers the title block at the usual one, and at the `other` lies
/// inside the border, clear of the block and of `taken`.
#[must_use]
pub fn number_goes_across(
    sheet: &Sheet,
    [usual, other]: [Option<Area>; 2],
    taken: &[Area],
) -> bool {
    let on_title = |area: &Area| sheet.title_block().overlaps(area);
    let free = |area: &Area| {
        !on_title(area)
            && sheet.border().holds(area)
            && !taken.iter().any(|mark| mark.overlaps(area))
    };
    usual.is_some_and(|area| on_title(&area)) && other.is_some_and(|area| free(&area))
}
