//! Where a new view goes on its sheet.

use drawing_module::{Area, Paper, Scale, Sheet};
use drawing_workspace::place::{clear_place, over, snapped, way_clear, Over};

/// A landscape A4 sheet: its border goes from 20, 10 to 287, 200 and its title block is 180 mm
/// wide and 22 mm high.
fn a4() -> Sheet {
    let mut sheet = Sheet::new("Sheet 1", Paper::A4, Scale::FULL);
    sheet.landscape = true;
    sheet
}

/// The middle of the room above the title block.
const MIDDLE: [f64; 2] = [153.5, 116.0];

#[test]
fn the_first_view_goes_to_the_middle() {
    assert_eq!(clear_place(&a4(), &[], &[], [80.0, 50.0]), MIDDLE);
}

#[test]
fn a_view_goes_right_of_the_last_one_when_it_fits() {
    let first = Area::around([60.0, 150.0], [40.0, 30.0]);
    let last = Area::around([80.0, 90.0], [60.0, 20.0]);
    let at = clear_place(&a4(), &[first, last], &[], [50.0, 40.0]);
    assert_eq!(at, [80.0 + 30.0 + 10.0 + 25.0, 90.0]);
}

#[test]
fn a_view_goes_below_the_last_one_without_room_on_its_right() {
    let last = Area::around([200.0, 160.0], [100.0, 40.0]);
    let at = clear_place(&a4(), &[last], &[], [80.0, 50.0]);
    assert_eq!(at, [200.0, 160.0 - 20.0 - 10.0 - 25.0]);
}

#[test]
fn a_view_takes_other_free_room_over_covering_a_view_or_the_title_block() {
    // Right of the last view is the border, below it the title block.
    let last = Area::around([220.0, 100.0], [100.0, 100.0]);
    let size = [80.0, 60.0];
    let at = clear_place(&a4(), &[last], &[], size);
    let new = Area::around(at, size);
    assert!(!last.grown(10.0).overlaps(&new), "{at:?}");
    assert_eq!(over(&a4(), &new.grown(5.0)), None, "{at:?}");
}

#[test]
fn a_view_fits_beside_the_title_block() {
    // Only the lower left corner is free.
    let last = Area::around([153.5, 130.0], [260.0, 120.0]);
    let at = clear_place(&a4(), &[last], &[], [60.0, 30.0]);
    assert_eq!(
        over(&a4(), &Area::around(at, [60.0, 30.0]).grown(5.0)),
        None
    );
    assert!(at[0] < 77.0 && at[1] <= 45.0, "{at:?}");
}

#[test]
fn a_view_without_free_room_goes_to_the_middle() {
    let taken = Area::around(MIDDLE, [200.0, 140.0]);
    assert_eq!(clear_place(&a4(), &[taken], &[], [80.0, 50.0]), MIDDLE);
    assert_eq!(clear_place(&a4(), &[], &[], [400.0, 300.0]), MIDDLE);
}

#[test]
fn a_view_over_the_border_or_the_title_block_is_told() {
    let view = |at| over(&a4(), &Area::around(at, [40.0, 20.0]));
    assert_eq!(view([40.0, 20.0]), None);
    assert_eq!(view([39.0, 20.0]), Some(Over::Border));
    assert_eq!(view([200.0, 42.0]), None);
    assert_eq!(view([200.0, 41.0]), Some(Over::TitleBlock));
}

#[test]
fn a_view_finds_room_on_the_largest_paper() {
    let side = 5000.0.try_into().expect("finite");
    let paper = Paper::Custom {
        width: side,
        height: side,
    };
    let sheet = Sheet::new("Sheet 1", paper, Scale::FULL);
    let last = Area::around([2500.0, 2600.0], [4700.0, 4500.0]);
    let size = [400.0, 180.0];
    let new = Area::around(clear_place(&sheet, &[last], &[], size), size);
    assert!(!last.grown(10.0).overlaps(&new), "{new:?}");
    assert_eq!(over(&sheet, &new.grown(5.0)), None, "{new:?}");
}

#[test]
fn views_move_only_as_far_as_clears_the_title_block() {
    // The front of a block of 80 x 60 x 50 in the middle and its top 20 mm below it.
    let front = Area::around(MIDDLE, [80.0, 50.0]);
    let top = Area::around([MIDDLE[0], MIDDLE[1] - 75.0], [80.0, 60.0]);
    assert_eq!(over(&a4(), &top), Some(Over::TitleBlock));
    let way = way_clear(&a4(), &[front, top], &[]).expect("there is room");
    assert_eq!(way, [0.0, 26.0], "up to 5 mm above the block");

    // A view in the way sends them left of the title block instead.
    let other = Area::around([240.0, 180.0], [80.0, 20.0]);
    let way = way_clear(&a4(), &[front, top], &[other]);
    assert_ne!(way, Some([0.0, 26.0]));
}

#[test]
fn views_without_room_for_all_of_them_stay() {
    let high = Area::around([153.5, 105.0], [80.0, 185.0]);
    assert_eq!(way_clear(&a4(), &[high], &[]), None);
}

/// Whether a view of `size` at `at` keeps 5 mm from `mark`.
fn clear_of(mark: Area, at: [f64; 2], size: [f64; 2]) -> bool {
    !mark.overlaps(&Area::around(at, size).grown(5.0))
}

#[test]
fn a_view_goes_past_a_note_on_its_right_and_stays_in_line() {
    let last = Area::around([60.0, 116.0], [60.0, 40.0]);
    let note = Area::around([110.0, 120.0], [20.0, 3.5]);
    let size = [60.0, 40.0];
    let at = clear_place(&a4(), &[last], &[note], size);
    assert!(clear_of(note, at, size) && at[0] > note.high[0], "{at:?}");
    assert_eq!(at[1], 116.0);
    // One that is out of the way moves nothing.
    let above = Area::around([110.0, 180.0], [20.0, 3.5]);
    let at = clear_place(&a4(), &[last], &[above], size);
    assert_eq!(at, [130.0, 116.0]);
}

#[test]
fn a_view_goes_below_when_a_note_leaves_too_little_room_on_the_right() {
    let last = Area::around([110.0, 160.0], [100.0, 40.0]);
    let note = Area::around([215.0, 160.0], [60.0, 3.5]);
    let size = [80.0, 50.0];
    let at = clear_place(&a4(), &[last], &[note], size);
    assert_eq!(at, [110.0, 160.0 - 20.0 - 10.0 - 25.0]);
}

#[test]
fn a_view_covers_a_note_rather_than_a_view() {
    let last = Area::around([80.0, 116.0], [110.0, 150.0]);
    let note = Area::around([215.0, 120.0], [130.0, 140.0]);
    let size = [80.0, 60.0];
    let at = clear_place(&a4(), &[last], &[note], size);
    let new = Area::around(at, size);
    assert!(!last.grown(10.0).overlaps(&new), "{at:?}");
    assert_eq!(over(&a4(), &new.grown(5.0)), None, "{at:?}");
}

#[test]
fn the_line_of_a_section_goes_through_middles_and_stays_level_or_upright() {
    let marks = [[10.0, 10.0], [40.0, 10.5]];
    let snap = |at, first| snapped(at, &marks, first, 2.0);
    // Its start beside the view takes the X of a middle, and a place near none stays.
    assert_eq!(snap([11.0, -20.0], None), [10.0, -20.0]);
    assert_eq!(snap([25.0, -20.0], None), [25.0, -20.0]);
    assert_eq!(snap([11.0, 11.0], None), marks[0]);
    // A crooked hand still draws an upright line, whatever lies beside it.
    let first = Some([10.0, -20.0]);
    assert_eq!(snap([12.5, 40.0], first), [10.0, 40.0]);
    assert_eq!(snap([60.0, -18.0], first), [60.0, -20.0]);
    // From middle to middle it is slanted by a little, as asked for.
    assert_eq!(snap([39.0, 10.0], Some(marks[0])), marks[1]);
    // The start is no end.
    assert_eq!(snap([10.5, 10.0], Some(marks[0]))[0], 10.5);
    assert_eq!(snap([41.0, 80.0], first), [40.0, 80.0]);
}
