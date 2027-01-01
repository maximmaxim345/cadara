//! What each edit of a drawing writes and refuses, without a UI and without a model.

mod common;

use common::{data_id, dimension, edge, finite, front, note, side};
use drawing_module::tool::place::number_goes_across;
use drawing_module::tool::{
    changes, fit, middle, paper_side, scale, DimensionEdit, DrawingTool, Fit, Moved, NoteEdit,
    Refusal, SheetChoice, ViewEdit, Writes, OWN_LETTERS,
};
use drawing_module::{
    Area, Cut, DimensionText, Direction, Drawing, DrawingTransaction, Finite, LengthUnit, Measures,
    Paper, Ray, Scale, Sheet, SheetChange, Shows, Side, TitleField, Tolerance, View, ViewChange,
};
use module::DataSection;
use std::collections::BTreeSet;
use uuid::Uuid;

const SHEET: Uuid = Uuid::from_u128(1);
const FRONT: Uuid = Uuid::from_u128(2);
const RIGHT: Uuid = Uuid::from_u128(3);
const LENGTH: Uuid = Uuid::from_u128(4);
const NOTE: Uuid = Uuid::from_u128(5);
const OTHER: Uuid = Uuid::from_u128(99);

/// A landscape A4 sheet with a front view, the view from the right of it, a dimension and a note.
fn drawn() -> Drawing {
    let mut drawing = Drawing::default();
    let tool = DrawingTool::new(&drawing);
    let sheet = tool
        .new_sheet(SHEET, None, Some([80.0, 8.0, 50.0]))
        .unwrap();
    let writes = tool.add_sheet(sheet, front(2, data_id(1))).unwrap();
    drawing = tool.applied(writes);
    drawing = edited(&drawing, |tool| {
        tool.move_view(FRONT, [100.0, 116.0].map(finite))
    });
    drawing = edited(&drawing, |tool| {
        tool.add_view(SHEET, side(3, 2, Side::Right), None)
    });
    drawing = edited(&drawing, |tool| tool.add_dimension(dimension(4, 2)));
    edited(&drawing, |tool| tool.add_note(SHEET, note(5, "Deburr")))
}

fn edited(
    drawing: &Drawing,
    edit: impl FnOnce(DrawingTool<'_>) -> Result<Writes, Refusal>,
) -> Drawing {
    let tool = DrawingTool::new(drawing);
    tool.applied(edit(tool).expect("the drawing takes the edit"))
}

fn count(writes: Result<Writes, Refusal>) -> usize {
    changes(writes.expect("the drawing takes the edit")).count()
}

/// Every view 40 mm wide and 20 mm high.
fn size(_: &Drawing, _: &View) -> [f64; 2] {
    [40.0, 20.0]
}

#[test]
fn the_first_sheet_leaves_room_for_two_more_views() {
    let empty = Drawing::default();
    let tool = DrawingTool::new(&empty);
    let seen = Some([400.0, 100.0, 100.0]);
    let sheet = tool.new_sheet(SHEET, None, seen).unwrap();
    assert_eq!((sheet.paper, sheet.landscape), (Paper::A4, true));
    assert_eq!(Some(sheet.scale), Scale::new(1, 5));
    assert_eq!(sheet.name, "Sheet 1");
    assert_eq!(tool.new_sheet(SHEET, None, None), Err(Refusal::NoShape));

    let huge = tool.new_sheet(SHEET, None, Some([1e6; 3])).unwrap();
    assert_eq!(
        Some(huge.scale),
        Scale::new(1, 100),
        "the smallest there is"
    );
    let alone = tool.add_sheet(sheet, side(3, 2, Side::Right));
    assert_eq!(alone, Err(Refusal::OtherKind), "a side of no view");
}

#[test]
fn sheets_have_names_of_their_own_and_are_removed_with_what_is_on_them() {
    let drawing = drawn();
    let tool = DrawingTool::new(&drawing);
    let seen = Some([10.0; 3]);
    assert_eq!(tool.new_sheet(OTHER, None, seen).unwrap().name, "Sheet 2");
    let taken = tool.new_sheet(OTHER, Some(" Sheet 1 "), seen);
    assert_eq!(taken, Err(Refusal::NameTaken));
    let empty = tool.new_sheet(OTHER, Some(" "), seen);
    assert_eq!(empty, Err(Refusal::NoName));
    assert_eq!(tool.new_sheet(NOTE, None, seen), Err(Refusal::Taken));

    let named = tool.new_sheet(OTHER, Some("Details"), seen).unwrap();
    let two = edited(&drawing, |tool| {
        tool.add_sheet(named, front(98, data_id(1)))
    });
    let tool = DrawingTool::new(&two);
    assert_eq!(tool.rename_sheet(SHEET, "Details"), Err(Refusal::NameTaken));
    assert_eq!(count(tool.rename_sheet(SHEET, "Sheet 1")), 0);
    let renamed = tool.applied(tool.rename_sheet(SHEET, "Plate").unwrap());
    assert_eq!(renamed.sheets()[0].name, "Plate");
    let one = tool.applied(tool.remove_sheet(SHEET).unwrap());
    assert_eq!(one.sheets().len(), 1);
    assert!(one.view(FRONT).is_none() && one.note(NOTE).is_none());
    assert_eq!(
        DrawingTool::new(&one).remove_sheet(SHEET),
        Err(Refusal::Gone)
    );
}

#[test]
fn another_sheet_has_the_paper_and_the_title_block_of_the_last_one() {
    let first = edited(&drawn(), |tool| {
        tool.set_title(SHEET, TitleField::Author, "Kim".into())
    });
    let large = edited(&first, |tool| {
        let opened = SheetChoice::of(tool.drawing(), &tool.drawing().sheets()[0]);
        let now = SheetChoice {
            landscape: false,
            ..opened.on(Paper::A2)
        };
        tool.set_sheet(SHEET, &opened, &now)
    });
    let tool = DrawingTool::new(&large);
    let sheet = tool.new_sheet(OTHER, None, Some([10.0; 3])).unwrap();
    assert_eq!((sheet.paper, sheet.landscape), (Paper::A2, false));
    assert_eq!(sheet.title.author, "Kim");
    assert_eq!(sheet.scale, Scale::new(10, 1).unwrap(), "its own view's");
}

#[test]
fn a_sheet_moves_to_a_place_among_the_others() {
    let mut drawing = Drawing::default();
    for id in 1..=3 {
        drawing.apply(DrawingTransaction::AddSheet(common::sheet(id)));
    }
    let moved = |id, place| {
        let tool = DrawingTool::new(&drawing);
        let writes = tool.move_sheet(Uuid::from_u128(id), place)?;
        let count = writes.iter().count();
        let sheets = tool.applied(writes);
        let order: Vec<_> = sheets.sheets().iter().map(|s| s.id.as_u128()).collect();
        Ok((order, count))
    };
    assert_eq!(moved(1, 1), Ok((vec![2, 1, 3], 1)));
    assert_eq!(moved(1, 2), Ok((vec![2, 3, 1], 1)));
    assert_eq!(moved(3, 0), Ok((vec![3, 1, 2], 1)));
    assert_eq!(moved(2, 1), Ok((vec![1, 2, 3], 0)));
    assert_eq!(moved(3, 9), Ok((vec![1, 2, 3], 0)));
    assert_eq!(moved(9, 0), Err(Refusal::Gone));
}

#[test]
fn other_paper_moves_what_lies_on_it_and_a_side_view_with_its_view() {
    let drawing = drawn();
    let tool = DrawingTool::new(&drawing);
    let opened = SheetChoice::of(&drawing, &drawing.sheets()[0]);
    assert_eq!(count(tool.set_sheet(SHEET, &opened, &opened)), 0);

    let now = SheetChoice {
        scale: Scale::new(1, 2).unwrap(),
        ..opened.on(Paper::A3)
    };
    let writes = tool.set_sheet(SHEET, &opened, &now).unwrap();
    // The paper, the front view, the note and the scale.
    assert_eq!(writes.iter().count(), 4);
    let moved = tool.applied(writes);
    let share = |drawing: &Drawing| {
        let (sheet, view) = drawing.view(FRONT).unwrap();
        let Shows::Model { at, .. } = view.shows else {
            panic!("the front view shows the model")
        };
        (at[0].get() - sheet.room().low[0]) / sheet.room().size()[0]
    };
    assert!((share(&moved) - share(&drawing)).abs() < 1e-4);
    assert_eq!(tool.set_sheet(FRONT, &opened, &now), Err(Refusal::Gone));

    let upright = Paper::Custom {
        width: finite(200.0),
        height: finite(300.0),
    };
    assert!(
        !opened.on(upright).on(Paper::A4).landscape,
        "lies as its sides"
    );
}

#[test]
fn numbers_out_of_bounds_are_refused() {
    assert_eq!(paper_side(50.0), Ok(finite(50.0)));
    assert_eq!(paper_side(123.456), Ok(finite(123.46)));
    for side in [49.99, 5000.01, f64::NAN, f64::INFINITY] {
        assert_eq!(paper_side(side), Err(Refusal::PaperSide), "{side}");
    }
    assert_eq!(scale(1000, 1).ok(), Scale::new(1000, 1));
    for (paper, model) in [(0, 1), (1, 0), (1001, 1), (1, 1001)] {
        assert_eq!(scale(paper, model), Err(Refusal::Scale), "{paper}:{model}");
    }
}

#[test]
fn an_edit_keeps_the_bounds_of_paper_scales_and_names() {
    let drawing = drawn();
    let tool = DrawingTool::new(&drawing);
    let opened = SheetChoice::of(&drawing, &drawing.sheets()[0]);
    let custom = |width: f64, height: f64| Paper::Custom {
        width: finite(width),
        height: finite(height),
    };
    let set = |paper| tool.set_sheet(SHEET, &opened, &opened.on(paper));
    for [width, height] in [[0.0, 210.0], [297.0, 1.0], [9000.0, 210.0]] {
        assert_eq!(set(custom(width, height)), Err(Refusal::PaperSide));
    }
    assert!(set(custom(50.0, 5000.0)).is_ok());

    let tiny = Scale::new(1, 5000).unwrap();
    let mut now = opened;
    now.scale = tiny;
    let refused = Err(Refusal::Scale);
    assert_eq!(tool.set_sheet(SHEET, &opened, &now), refused);
    let scaled = |scale| ViewEdit {
        scale: Some(Some(scale)),
        ..ViewEdit::default()
    };
    assert_eq!(tool.edit_view(FRONT, scaled(tiny)), refused);
    let mut view = front(99, data_id(1));
    view.scale = Some(tiny);
    assert_eq!(tool.add_view(SHEET, view, None), refused);

    let sheet = |name: &str| {
        let mut sheet = Sheet::new(name, Paper::A4, Scale::FULL);
        sheet.id = Uuid::from_u128(98);
        sheet
    };
    let add = |sheet| tool.add_sheet(sheet, front(99, data_id(1)));
    assert!(add(sheet("Detail")).is_ok());
    assert_eq!(add(sheet(" ")), Err(Refusal::NoName));
    assert_eq!(add(sheet("Sheet 1")), Err(Refusal::NameTaken));
    let mut flat = sheet("Detail");
    flat.paper = custom(0.0, 210.0);
    assert_eq!(add(flat), Err(Refusal::PaperSide));
    let mut same = sheet("Detail");
    same.id = OTHER;
    assert_eq!(add(same), Err(Refusal::Taken), "its first view has that id");
    assert_eq!(tool.rename_sheet(SHEET, "  "), Err(Refusal::NoName));
    let named = tool.new_sheet(OTHER, Some(" "), Some([80.0; 3]));
    assert_eq!(named, Err(Refusal::NoName));
}

#[test]
fn a_drawing_saved_out_of_bounds_stays_editable() {
    let mut drawing = drawn();
    let tiny = Scale::new(1, 5000).unwrap();
    let paper = Paper::Custom {
        width: finite(9000.0),
        height: finite(210.0),
    };
    for change in [SheetChange::SetPaper(paper), SheetChange::SetScale(tiny)] {
        drawing.apply(DrawingTransaction::EditSheet { id: SHEET, change });
    }
    let change = ViewChange::SetScale(Some(tiny));
    drawing.apply(DrawingTransaction::EditView { id: FRONT, change });
    let tool = DrawingTool::new(&drawing);
    let opened = SheetChoice::of(&drawing, &drawing.sheets()[0]);
    let mut now = opened;
    now.length = LengthUnit::Inches;
    assert_eq!(count(tool.set_sheet(SHEET, &opened, &now)), 1);
    let next = tool.new_sheet(OTHER, None, Some([80.0; 3])).unwrap();
    assert_eq!(next.paper, paper);
    assert!(tool.add_sheet(next, front(98, data_id(1))).is_ok());
    let hidden = ViewEdit {
        scale: Some(Some(tiny)),
        hidden: Some(true),
        ..ViewEdit::default()
    };
    assert!(tool.edit_view(FRONT, hidden).is_ok());
}

#[test]
fn the_title_block_takes_what_differs_and_no_text_over_its_limit() {
    let drawing = drawn();
    let tool = DrawingTool::new(&drawing);
    let opened = &drawing.sheets()[0].title;
    let mut now = opened.clone();
    assert_eq!(count(tool.set_titles(SHEET, opened, &now)), 0);
    now[TitleField::Author] = "B".repeat(100);
    now[TitleField::Date] = "Today".into();
    assert_eq!(count(tool.set_titles(SHEET, opened, &now)), 2);
    now[TitleField::Author].push('B');
    let long = tool.set_titles(SHEET, opened, &now);
    assert_eq!(long, Err(Refusal::LongTitle));
}

#[test]
fn each_kind_of_view_takes_its_own_fields_alone() {
    let drawing = drawn();
    let tool = DrawingTool::new(&drawing);
    let gap = ViewEdit {
        gap: Some(finite(5.0)),
        hidden: Some(true),
        ..ViewEdit::default()
    };
    assert_eq!(count(tool.edit_view(RIGHT, gap.clone())), 2);
    assert_eq!(tool.edit_view(FRONT, gap), Err(Refusal::OtherKind));
    let at = [1.0, 2.0].map(finite);
    assert_eq!(tool.move_view(RIGHT, at), Err(Refusal::OtherKind));
    assert_eq!(tool.set_gap(OTHER, finite(1.0)), Err(Refusal::Gone));
}

#[test]
fn a_view_takes_the_parts_to_leave_out_after_another_source() {
    let drawing = drawn();
    let [one, two] = [70, 71].map(Uuid::from_u128);
    let parts: BTreeSet<_> = [one].into();
    let out = |tool: &DrawingTool<'_>, parts: &BTreeSet<Uuid>| ViewEdit {
        parts: tool.leaving_out(FRONT, None, parts),
        ..ViewEdit::default()
    };
    let without = edited(&drawing, |tool| tool.edit_view(FRONT, out(&tool, &parts)));
    assert_eq!(without.left_out(RIGHT), &parts, "its side too");
    let tool = DrawingTool::new(&without);
    let first = out(&DrawingTool::new(&drawing), &parts);
    assert_eq!(tool.edit_view(RIGHT, first), Err(Refusal::OtherKind));
    // Only the parts that differ, all of them for another source.
    let other = [two].into();
    let differ = tool.leaving_out(FRONT, None, &other);
    assert_eq!(differ, [(one, true), (two, false)].into());
    let differ = tool.leaving_out(FRONT, Some(data_id(8)), &other);
    assert_eq!(differ, [(two, false)].into());

    // The dialog with both in one go.
    let opened = without.view(FRONT).unwrap().1;
    let mut now = opened.clone();
    let Shows::Model { source, .. } = &mut now.shows else {
        panic!("the front view shows a model")
    };
    *source = data_id(8);
    let other = edited(&without, |tool| tool.change_view(opened, &now));
    assert_eq!(other.left_out(FRONT), &parts);
    if let Shows::Model { left_out, .. } = &mut now.shows {
        left_out.clear();
    }
    assert_eq!(
        count(tool.change_view(opened, &now)),
        1,
        "the source ends it"
    );
    let back = edited(&without, |tool| {
        tool.edit_view(FRONT, out(&tool, &BTreeSet::new()))
    });
    assert_eq!(back, drawing);
}

#[test]
fn assembled_still_applies_when_the_new_source_arrived_exploded() {
    let mut drawing = drawn();
    let set = |change| DrawingTransaction::EditView { id: FRONT, change };
    drawing.apply(set(ViewChange::SetExplosion(Some(Uuid::from_u128(10)))));
    let opened = drawing.view(FRONT).unwrap().1.clone();
    let mut now = opened.clone();
    let other = data_id(8);
    if let Shows::Model {
        source, explosion, ..
    } = &mut now.shows
    {
        *source = other;
        *explosion = None;
    }
    // Normally changing the source assembles the view on its own.
    assert_eq!(
        count(DrawingTool::new(&drawing).change_view(&opened, &now)),
        1
    );

    drawing.apply(set(ViewChange::SetSource(other)));
    drawing.apply(set(ViewChange::SetExplosion(Some(Uuid::from_u128(11)))));
    let saved = edited(&drawing, |tool| tool.change_view(&opened, &now));
    assert_eq!(saved.view(FRONT).unwrap().1, &now);
}

#[test]
fn a_paper_change_places_views_on_the_orientation_that_arrived() {
    let drawing = drawn();
    let opened = SheetChoice::of(&drawing, &drawing.sheets()[0]);
    let upright = SheetChoice {
        landscape: false,
        ..opened
    };
    let arrived = edited(&drawing, |tool| tool.set_sheet(SHEET, &opened, &upright));
    let resized = |from: SheetChoice| {
        edited(&arrived, |tool| {
            tool.set_sheet(SHEET, &from, &from.on(Paper::A3))
        })
    };
    assert_eq!(resized(opened), resized(upright));
}

#[test]
fn a_view_with_sides_keeps_from_turning_to_iso() {
    let drawing = drawn();
    let tool = DrawingTool::new(&drawing);
    assert!(tool.has_sides(FRONT) && !tool.has_sides(RIGHT));
    let iso = ViewEdit {
        direction: Some(Direction::Iso),
        ..ViewEdit::default()
    };
    assert_eq!(tool.edit_view(FRONT, iso.clone()), Err(Refusal::HasSides));

    // A dialog that chose Iso before someone else added the side writes the rest.
    let opened = drawing.view(FRONT).unwrap().1;
    let mut now = opened.clone();
    now.hidden = true;
    if let Shows::Model { direction, .. } = &mut now.shows {
        *direction = Direction::Iso;
    }
    assert_eq!(count(tool.change_view(opened, &now)), 1);

    let alone = edited(&drawing, |tool| tool.remove_view(RIGHT));
    let turned = edited(&alone, |tool| tool.edit_view(FRONT, iso));
    let tool = DrawingTool::new(&turned);
    assert!(!tool.takes_sides(FRONT));
    let gap = finite(20.0);
    let refused = tool.side_view(OTHER, FRONT, Side::Left, gap);
    assert_eq!(refused, Err(Refusal::Iso));
    let refused = tool.add_view(SHEET, side(98, 2, Side::Left), None);
    assert_eq!(refused, Err(Refusal::Iso));
}

#[test]
fn a_side_view_needs_a_view_that_takes_sides() {
    let empty = Drawing::default();
    let parent = |drawing: &Drawing, selected| {
        DrawingTool::new(drawing).side_parent(drawing.sheets().first(), selected)
    };
    assert_eq!(parent(&empty, None), Err(Refusal::NoBaseView));
    let drawing = drawn();
    assert_eq!(parent(&drawing, None), Ok(FRONT));
    assert_eq!(parent(&drawing, Some(RIGHT)), Ok(RIGHT));
    let iso = View {
        id: OTHER,
        ..View::new(Shows::Model {
            source: data_id(1),
            direction: Direction::Iso,
            at: [200.0, 150.0].map(finite),
            explosion: None,
            left_out: BTreeSet::new(),
        })
    };
    let with_iso = edited(&drawing, |tool| tool.add_view(SHEET, iso, None));
    assert_eq!(parent(&with_iso, Some(OTHER)), Err(Refusal::Iso));
    let only = edited(&with_iso, |tool| tool.remove_view(FRONT));
    assert_eq!(parent(&only, None), Err(Refusal::OnlyIso));
}

#[test]
fn a_new_side_view_takes_after_its_view_and_what_makes_room_moves_first() {
    let mut drawing = drawn();
    drawing = edited(&drawing, |tool| {
        let lines = ViewEdit {
            hidden: Some(true),
            centers: Some(false),
            axes: Some(true),
            ..ViewEdit::default()
        };
        tool.edit_view(FRONT, lines)
    });
    let tool = DrawingTool::new(&drawing);
    let view = tool.side_view(OTHER, FRONT, Side::Below, finite(20.0));
    let view = view.unwrap();
    assert!(view.hidden && !view.smooth && !view.centers && view.axes);
    assert!(view.scale.is_none());
    let at = [100.0, 150.0].map(finite);
    let moved = Some(Moved { view: FRONT, at });
    let writes: Vec<_> = changes(tool.add_view(SHEET, view, moved).unwrap()).collect();
    assert!(matches!(
        writes[..],
        [
            DrawingTransaction::EditView { id: FRONT, .. },
            DrawingTransaction::AddView { .. }
        ]
    ));
    // The step is still called after the view.
    assert_eq!(DrawingTransaction::naming(&writes), Some(&writes[1]));
}

#[test]
fn a_side_view_takes_the_first_side_with_room_and_else_moves_its_view() {
    let drawing = drawn();
    let tool = DrawingTool::new(&drawing);
    let gap = finite(20.0);
    let (free, moved) = tool.free_side(FRONT, gap, None, &size);
    assert_eq!((free, moved), (Side::Above, None), "Right is taken");
    let areas = tool.areas(SHEET, &size);
    // In first angle the view from the right lies on the left.
    assert_eq!(areas[1].1, Area::around([40.0, 116.0], [40.0, 20.0]));

    // At the right border the view from the left finds room once the views moved.
    let near = edited(&drawing, |tool| {
        tool.move_view(FRONT, [250.0, 116.0].map(finite))
    });
    let tool = DrawingTool::new(&near);
    let fit = tool.fit_side(FRONT, Side::Left, gap, None, &size);
    let Some(Moved { view, at }) = fit.moved() else {
        panic!("{fit:?}")
    };
    assert_eq!(view, FRONT);
    assert!(at[0].get() < 250.0 && at[1] == finite(116.0), "{at:?}");
    let huge = |_: &Drawing, _: &View| [500.0, 500.0];
    let fit = tool.fit_side(FRONT, Side::Left, gap, None, &huge);
    assert_eq!(fit, Fit::Not);
}

/// Up the front view at X 10.
fn line() -> [[Finite; 2]; 2] {
    [[10.0, 0.0], [10.0, 50.0]].map(|end| end.map(finite))
}

/// The drawing with the section `id` of the front view, and that view.
fn cut_open(drawing: &Drawing, id: u128) -> (Drawing, View) {
    let tool = DrawingTool::new(drawing);
    let id = Uuid::from_u128(id);
    let view = tool.section_view(id, FRONT, Cut::along(line())).unwrap();
    let writes = tool.add_view(SHEET, view.clone(), None).unwrap();
    (tool.applied(writes), view)
}

fn letter(drawing: &Drawing, id: u128) -> &str {
    let (_, view) = drawing.view(Uuid::from_u128(id)).unwrap();
    view.section().unwrap().0
}

#[test]
fn a_section_gets_the_first_letter_no_other_has() {
    let mut drawing = drawn();
    for id in 50..59 {
        drawing = cut_open(&drawing, id).0;
    }
    let letters: String = (50..59).map(|id| letter(&drawing, id)).collect();
    assert_eq!(letters, "ABCDEFGHJ", "I reads as a one");
    drawing = edited(&drawing, |tool| tool.remove_view(Uuid::from_u128(51)));
    assert_eq!(letter(&drawing, 52), "C", "the others keep theirs");
    let (drawing, again) = cut_open(&drawing, 60);
    assert_eq!(letter(&drawing, 60), "B");
    let twice = View { id: OTHER, ..again };
    let refused = DrawingTool::new(&drawing).add_view(SHEET, twice, None);
    assert_eq!(refused, Err(Refusal::Taken));
}

#[test]
fn two_sections_never_get_the_same_letter() {
    let drawing = drawn();
    let section = |id| {
        let tool = DrawingTool::new(&drawing);
        let id = Uuid::from_u128(id);
        tool.section_view(id, FRONT, Cut::along(line())).unwrap()
    };
    let add = |view: View| DrawingTransaction::AddView { sheet: SHEET, view };
    let (one, two) = (section(50), section(51));
    // Two people each add one without having seen the other.
    let mut drawing = drawing.clone();
    drawing.apply(add(one.clone()));
    drawing.apply(add(two));
    assert_eq!([50, 51].map(|id| letter(&drawing, id)), ["A", "B"]);
    // A goes, another one takes the letter, and an undo brings the first back.
    drawing.apply(DrawingTransaction::RemoveView(one.id));
    let (mut drawing, _) = cut_open(&drawing, 52);
    drawing.apply(add(one));
    assert_eq!([50, 51, 52].map(|id| letter(&drawing, id)), ["C", "B", "A"]);
}

#[test]
fn a_letter_nobody_can_read_is_replaced() {
    let mut drawing = drawn();
    let tool = DrawingTool::new(&drawing);
    let view = |id| {
        let id = Uuid::from_u128(id);
        tool.section_view(id, FRONT, Cut::along(line())).unwrap()
    };
    let bad = [String::new(), "  ".into(), "A".repeat(10_000)];
    let views = [50, 51, 52].map(view);
    for (mut view, bad) in views.into_iter().zip(bad) {
        if let Shows::Section { letter, .. } = &mut view.shows {
            *letter = bad;
        }
        drawing.apply(DrawingTransaction::AddView { sheet: SHEET, view });
    }
    assert_eq!([50, 51, 52].map(|id| letter(&drawing, id)), ["A", "B", "C"]);
}

#[test]
fn a_section_takes_after_its_view_but_for_hidden_lines_and_goes_with_it() {
    let lines = ViewEdit {
        hidden: Some(true),
        centers: Some(false),
        axes: Some(true),
        ..ViewEdit::default()
    };
    let drawing = edited(&drawn(), |tool| tool.edit_view(FRONT, lines));
    let (cut, view) = cut_open(&drawing, 99);
    assert!(!view.hidden && !view.centers && view.axes && !view.smooth);
    assert_eq!(cut.scale_of(OTHER), cut.scale_of(FRONT));
    let without = |tool: &DrawingTool<'_>| ViewEdit {
        parts: tool.leaving_out(FRONT, None, &[NOTE].into()),
        ..ViewEdit::default()
    };
    let cut = edited(&cut, |tool| tool.edit_view(FRONT, without(&tool)));
    assert_eq!(cut.left_out(OTHER), &[NOTE].into());
    let gone = edited(&cut, |tool| tool.remove_view(FRONT));
    assert!(gone.view(OTHER).is_none());
}

#[test]
fn a_view_that_can_not_be_cut_and_a_line_without_length_are_refused() {
    let drawing = drawn();
    let (cut, _) = cut_open(&drawing, 99);
    let tool = DrawingTool::new(&cut);
    let new = Uuid::from_u128(98);
    let along = |line| Cut::along(line);
    let refused = |of, line| tool.section_view(new, of, along(line)).err();
    assert_eq!(refused(OTHER, line()), Some(Refusal::NoCut), "a section");
    assert_eq!(refused(new, line()), Some(Refusal::Gone));
    assert_eq!(refused(FRONT, [line()[0]; 2]), Some(Refusal::NoLine));
    assert!(tool.has_sides(FRONT) && !tool.takes_sides(OTHER));
    let iso = ViewEdit {
        direction: Some(Direction::Iso),
        ..ViewEdit::default()
    };
    let alone = edited(&cut, |tool| tool.remove_view(RIGHT));
    let refused = DrawingTool::new(&alone).edit_view(FRONT, iso);
    assert_eq!(refused, Err(Refusal::HasSides), "its section needs it");
}

#[test]
fn a_section_is_edited_field_by_field() {
    let (drawing, _) = cut_open(&drawn(), 99);
    let tool = DrawingTool::new(&drawing);
    let flip = ViewEdit {
        flipped: Some(true),
        ..ViewEdit::default()
    };
    assert_eq!(count(tool.edit_view(OTHER, flip.clone())), 1);
    assert_eq!(tool.edit_view(FRONT, flip.clone()), Err(Refusal::OtherKind));
    assert_eq!(tool.edit_view(RIGHT, flip), Err(Refusal::OtherKind));
    assert_eq!(tool.set_gap(OTHER, finite(9.0)), Err(Refusal::OtherKind));
    assert_eq!(count(tool.move_view(OTHER, [9.0; 2].map(finite))), 1);
    let nowhere = ViewEdit {
        cut_line: Some([line()[1]; 2]),
        ..ViewEdit::default()
    };
    assert_eq!(tool.edit_view(OTHER, nowhere), Err(Refusal::NoLine));

    // Each part that is to stay whole is a change of its own, and so is each that no longer is.
    let [one, two] = [70, 71].map(Uuid::from_u128);
    let whole = |tool: &DrawingTool<'_>, parts: BTreeSet<Uuid>| ViewEdit {
        whole: tool.keeping_whole(OTHER, &parts),
        ..ViewEdit::default()
    };
    let first = edited(&drawing, |tool| {
        tool.edit_view(OTHER, whole(&tool, [one].into()))
    });
    let tool = DrawingTool::new(&first);
    assert_eq!(
        tool.keeping_whole(OTHER, &[two].into()),
        [(one, false), (two, true)].into()
    );
    // The dialog writes the same.
    let opened = first.view(OTHER).unwrap().1;
    let mut now = opened.clone();
    if let Shows::Section { cut, .. } = &mut now.shows {
        cut.whole = [two].into();
    }
    let dialog = tool.change_view(opened, &now);
    assert_eq!(dialog, tool.edit_view(OTHER, whole(&tool, [two].into())));
    assert_eq!(count(dialog), 2);
}

#[test]
fn a_new_section_lies_where_its_arrows_point_in_first_angle_and_across_in_third() {
    let drawing = edited(&drawn(), |tool| tool.remove_view(RIGHT));
    let place = |drawing: &Drawing, flipped| {
        let tool = DrawingTool::new(drawing);
        let cut = Cut {
            flipped,
            ..Cut::along(line())
        };
        let view = tool.section_view(OTHER, FRONT, cut).unwrap();
        let at = tool.section_place(&view, &size, &[]).unwrap();
        at.map(Finite::get)
    };
    // The front view lies at 100, 116 and each takes 40 mm across.
    assert_eq!(place(&drawing, true), [160.0, 116.0]);
    assert_eq!(place(&drawing, false), [40.0, 116.0]);
    let mut third = drawing.clone();
    let angle = drawing_module::ProjectionAngle::Third;
    third.apply(DrawingTransaction::SetAngle(angle));
    assert_eq!(place(&third, false), [160.0, 116.0]);
}

#[test]
fn a_view_waits_for_a_model_it_can_show() {
    let nothing = || None;
    let blocker = DrawingTool::source_blocker;
    assert_eq!(blocker(None, true, nothing), Some(Refusal::NoSource));
    let gone = blocker(Some(false), true, nothing);
    assert_eq!(gone, Some(Refusal::SourceGone));
    let unbuilt = blocker(Some(true), true, nothing);
    assert_eq!(unbuilt, Some(Refusal::NotBuilt));
    let built = DrawingTool::source_blocker(Some(true), true, || Some([1.0; 3]));
    assert_eq!(built, None);
    // A sheet that is there has its scale.
    assert_eq!(blocker(Some(true), false, nothing), None);
}

#[test]
fn a_note_needs_words_and_loses_the_empty_lines_at_its_end() {
    let drawing = drawn();
    let tool = DrawingTool::new(&drawing);
    let new = |text| tool.add_note(SHEET, note(98, text));
    assert_eq!(new(" \n "), Err(Refusal::NoText));
    let added = tool.applied(new("One\n\nTwo\n\n").unwrap());
    let id = Uuid::from_u128(98);
    assert_eq!(added.note(id).unwrap().text, "One\n\nTwo");
    let text = NoteEdit {
        text: Some(String::new()),
        at: None,
    };
    assert_eq!(tool.edit_note(NOTE, text.clone()), Err(Refusal::NoText));
    // The sheet shows it all the same while its dialog is open.
    let shown = DrawingTool::previewing(&drawing).edit_note(NOTE, text);
    assert_eq!(count(shown), 1);
    assert_eq!(tool.add_note(OTHER, note(98, "A")), Err(Refusal::Gone));
    assert_eq!(tool.add_note(SHEET, note(2, "A")), Err(Refusal::Taken));
}

#[test]
fn a_dimension_belongs_to_a_view_and_goes_with_it() {
    let drawing = drawn();
    let tool = DrawingTool::new(&drawing);
    let stray = tool.add_dimension(dimension(98, 77));
    assert_eq!(stray, Err(Refusal::Gone));
    let again = tool.add_dimension(dimension(4, 2));
    assert_eq!(again, Err(Refusal::Taken));
    let edit = DimensionEdit {
        measures: None,
        at: Some([1.0, 2.0].map(finite)),
        decimals: Some(Some(3)),
        tolerance: None,
        text: None,
    };
    let changed = tool.applied(tool.edit_dimension(LENGTH, edit).unwrap());
    let changed = changed.dimension(LENGTH).unwrap();
    assert_eq!(changed.at, [1.0, 2.0].map(finite));
    assert_eq!(changed.decimals, Some(3));

    let without = tool.applied(tool.remove(FRONT).unwrap());
    assert!(without.view(RIGHT).is_none() && without.dimension(LENGTH).is_none());
    assert!(DrawingTool::check_measurable(without.sheets().first()).is_err());
    assert!(DrawingTool::check_measurable(drawing.sheets().first()).is_ok());
}

/// The dimension [`LENGTH`] with `tolerance`, or why it can't have it.
fn toleranced(drawing: &Drawing, tolerance: Tolerance) -> Result<Drawing, Refusal> {
    let tool = DrawingTool::new(drawing);
    let edit = DimensionEdit {
        tolerance: Some(Some(tolerance)),
        ..DimensionEdit::default()
    };
    Ok(tool.applied(tool.edit_dimension(LENGTH, edit)?))
}

fn worded(drawing: &Drawing, text: DimensionText) -> Result<Drawing, Refusal> {
    let tool = DrawingTool::new(drawing);
    let edit = DimensionEdit {
        text: Some(Some(text)),
        ..DimensionEdit::default()
    };
    Ok(tool.applied(tool.edit_dimension(LENGTH, edit)?))
}

fn measuring(drawing: &Drawing, measures: Measures) -> Drawing {
    let edit = DimensionEdit {
        measures: Some(measures),
        ..DimensionEdit::default()
    };
    edited(drawing, |tool| tool.edit_dimension(LENGTH, edit))
}

fn angle() -> Measures {
    Measures::Angle {
        from: edge(1),
        to: edge(2),
        rays: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].map(|way| Ray::Toward(way.map(finite))),
    }
}

fn limits(upper: f64, lower: f64) -> Tolerance {
    let [upper, lower] = [upper, lower].map(finite);
    Tolerance::Limits { upper, lower }
}

fn instead(text: &str) -> DimensionText {
    DimensionText::Instead(text.into())
}

fn around(before: &str, after: &str) -> DimensionText {
    let [before, after] = [before, after].map(str::to_owned);
    DimensionText::Around { before, after }
}

#[test]
fn a_fit_is_a_zone_and_a_grade() {
    let known = [
        ("H7", "H7"),
        ("g6", "g6"),
        (" H 11 ", "H11"),
        ("js5", "js5"),
        ("ZC18", "ZC18"),
        ("h01", "h01"),
        ("H7/g6", "H7/g6"),
        ("H7 / g6", "H7/g6"),
    ];
    for (typed, code) in known {
        assert_eq!(fit(typed).as_deref(), Ok(code), "{typed}");
    }
    let unknown = [
        "", "H", "7", "H19", "H07", "I7", "Js5", "g6/H7", "H7/", "/g6", "H7/g6/h5", "H+7", "H7.5",
        "Ä7",
    ];
    for typed in unknown {
        assert_eq!(fit(typed), Err(Refusal::Fit), "{typed}");
    }
}

#[test]
fn a_tolerance_leaves_room_and_goes_with_what_is_measured() {
    let drawing = drawn();
    let symmetric = |off| Tolerance::Symmetric(finite(off));
    for tolerance in [
        symmetric(0.1),
        limits(0.2, -0.1),
        limits(0.2, 0.1),
        limits(0.0, -0.1),
        Tolerance::Fit("H7".into()),
    ] {
        let changed = toleranced(&drawing, tolerance.clone()).expect("it can have it");
        let changed = changed.dimension(LENGTH).unwrap();
        assert_eq!(changed.applied_tolerance(), Some(&tolerance));
    }
    for off in [0.0, -0.1, 1001.0] {
        let refused = toleranced(&drawing, symmetric(off));
        assert_eq!(refused, Err(Refusal::Deviation), "{off}");
    }
    for (upper, lower) in [(0.1, 0.1), (-0.1, 0.1), (1001.0, 0.0), (0.0, 0.0)] {
        let refused = toleranced(&drawing, limits(upper, lower));
        assert_eq!(refused, Err(Refusal::Limits), "{upper} {lower}");
    }
    let refused = toleranced(&drawing, Tolerance::Fit("Q7".into()));
    assert_eq!(refused, Err(Refusal::Fit));

    let turned = measuring(&drawing, angle());
    let refused = toleranced(&turned, Tolerance::Fit("H7".into()));
    assert_eq!(refused, Err(Refusal::FitKind));
    assert!(toleranced(&turned, symmetric(0.5)).is_ok());
    let radius = measuring(&drawing, Measures::Radius(edge(1)));
    let refused = toleranced(&radius, Tolerance::Fit("H7".into()));
    assert_eq!(refused, Err(Refusal::FitKind));
}

#[test]
fn a_tolerance_goes_when_it_would_mean_something_else() {
    let drawing = drawn();
    let kept = |drawing: &Drawing| drawing.dimension(LENGTH).unwrap().tolerance.clone();
    let off = Tolerance::Symmetric(finite(0.1));
    let of_length = toleranced(&drawing, off.clone()).unwrap();
    let radius = Measures::Radius(edge(1));
    // The same number on a radius would allow twice as much.
    assert_eq!(kept(&measuring(&of_length, radius.clone())), None);
    assert_eq!(kept(&measuring(&of_length, angle())), None);
    let of_radius = toleranced(&measuring(&drawing, radius.clone()), off).unwrap();
    let diameter = Measures::Diameter(edge(1));
    assert_eq!(kept(&measuring(&of_radius, diameter.clone())), None);
    assert!(kept(&measuring(&of_length, diameter)).is_some());
    let fits = toleranced(&drawing, Tolerance::Fit("H7".into())).unwrap();
    assert!(kept(&measuring(&fits, Measures::Diameter(edge(1)))).is_some());
    assert_eq!(kept(&measuring(&fits, radius)), None);
    assert_eq!(kept(&worded(&fits, instead("see note")).unwrap()), None);
    assert!(kept(&worded(&fits, around("2x ", "")).unwrap()).is_some());
}

#[test]
fn a_tolerance_has_no_digits_that_no_drawing_writes() {
    let drawing = drawn();
    let symmetric = |off| Tolerance::Symmetric(finite(off));
    for tolerance in [
        symmetric(0.12345),
        symmetric(0.00015),
        limits(0.10002, 0.1),
        limits(0.1, -0.10001),
        symmetric(0.00635),
    ] {
        let refused = toleranced(&drawing, tolerance.clone());
        assert_eq!(refused, Err(Refusal::DeviationDigits), "{tolerance:?}");
    }
    let mut inches = drawing.clone();
    inches.apply(DrawingTransaction::SetLength(LengthUnit::Inches));
    let quarter = symmetric(0.00635);
    let of_inches = toleranced(&inches, quarter.clone()).expect("0.00025 inches");
    let refused = toleranced(&inches, symmetric(0.123_456_7));
    assert_eq!(refused, Err(Refusal::DeviationDigits));

    // Back in millimeters it stays what it was.
    let mut millimeters = of_inches;
    millimeters.apply(DrawingTransaction::SetLength(LengthUnit::Millimeters));
    let typed = worded(&millimeters, around("2x ", "")).unwrap();
    let typed = typed.dimension(LENGTH).unwrap();
    assert_eq!(typed.applied_tolerance(), Some(&quarter));
}

#[test]
fn the_unit_of_another_sheet_cannot_hide_a_difference_between_limits() {
    let mut inches = edited(&drawn(), |tool| {
        let other = tool.new_sheet(OTHER, None, Some([80.0, 8.0, 50.0]))?;
        tool.add_sheet(other, front(98, data_id(1)))
    });
    inches.apply(DrawingTransaction::SetLength(LengthUnit::Inches));
    let change = |drawing: &Drawing| {
        let opened = SheetChoice::of(drawing, drawing.sheet(OTHER).unwrap());
        let now = SheetChoice {
            length: LengthUnit::Millimeters,
            ..opened
        };
        DrawingTool::new(drawing).set_sheet(OTHER, &opened, &now)
    };
    let narrow = toleranced(&inches, limits(0.001_001 * 25.4, 0.001 * 25.4)).unwrap();
    assert_eq!(change(&narrow), Err(Refusal::DeviationDigits));
    let wider = toleranced(&inches, limits(0.001_010 * 25.4, 0.001 * 25.4)).unwrap();
    assert_eq!(count(change(&wider)), 1);
}

#[test]
fn an_own_text_stands_around_the_number_or_in_its_place() {
    let drawing = drawn();
    let text = |drawing: Drawing| drawing.dimension(LENGTH).unwrap().text.clone();
    let shown = text(worded(&drawing, around(" 2x ", " typ. ")).unwrap());
    assert_eq!(shown, Some(around("2x ", " typ.")));
    assert_eq!(text(worded(&drawing, around(" ", "  ")).unwrap()), None);
    let shown = text(worded(&drawing, instead(" see note ")).unwrap());
    assert_eq!(shown, Some(instead("see note")));

    let refused = |text| worded(&drawing, text).err();
    assert_eq!(refused(instead(" ")), Some(Refusal::NoOwnText));
    let long = "a".repeat(OWN_LETTERS + 1);
    assert_eq!(refused(instead(&long)), Some(Refusal::LongOwnText));
    assert_eq!(refused(around("a\nb", "")), Some(Refusal::LongOwnText));

    for hidden in ["\u{202e}", "a\u{2066}b", "\u{200b}"] {
        assert_eq!(refused(around(hidden, "")), Some(Refusal::HiddenLetters));
        assert_eq!(refused(instead(hidden)), Some(Refusal::HiddenLetters));
    }

    let replaced = worded(&drawing, instead("see note")).unwrap();
    let refused = toleranced(&replaced, Tolerance::Fit("H7".into()));
    assert_eq!(refused, Err(Refusal::ToleranceOfText));

    // The preview of an open dialog leaves out what is not finished.
    let tool = DrawingTool::previewing(&drawing);
    let edit = DimensionEdit {
        tolerance: Some(Some(Tolerance::Fit("H".into()))),
        text: Some(Some(instead(""))),
        ..DimensionEdit::default()
    };
    let shown = tool.applied(tool.edit_dimension(LENGTH, edit).unwrap());
    let shown = shown.dimension(LENGTH).unwrap();
    assert_eq!((&shown.tolerance, &shown.text), (&None, &None));
}

#[test]
fn delete_removes_whatever_has_the_id() {
    let drawing = drawn();
    for id in [LENGTH, NOTE, RIGHT, FRONT, SHEET] {
        let left = edited(&drawing, |tool| tool.remove(id));
        assert_ne!(left, drawing, "{id}");
        assert!(DrawingTool::new(&left).check_unused(id).is_ok(), "{id}");
    }
    let tool = DrawingTool::new(&drawing);
    assert_eq!(tool.remove(OTHER), Err(Refusal::Gone));
}

#[test]
fn a_number_goes_across_only_from_the_title_block_to_a_free_place() {
    let drawing = drawn();
    let sheet = &drawing.sheets()[0];
    let around = |at| Some(Area::around(at, [10.0, 5.0]));
    let (block, free) = (
        around(sheet.title_block().middle()),
        around(middle(sheet).map(Finite::get)),
    );
    assert!(number_goes_across(sheet, [block, free], &[]));
    assert!(!number_goes_across(sheet, [free, block], &[]));
    assert!(!number_goes_across(sheet, [block, block], &[]));
    assert!(!number_goes_across(sheet, [block, around([-50.0; 2])], &[]));
    let taken: Vec<_> = free.into_iter().collect();
    assert!(!number_goes_across(sheet, [block, free], &taken));
}

#[test]
fn every_refusal_says_why() {
    use Refusal as R;
    let all = [
        R::Gone,
        R::Taken,
        R::NameTaken,
        R::NoName,
        R::NoShape,
        R::NotBuilt,
        R::NoSource,
        R::SourceGone,
        R::NoSheet,
        R::NoView,
        R::NoBaseView,
        R::Iso,
        R::OnlyIso,
        R::HasSides,
        R::OtherKind,
        R::PaperSide,
        R::Scale,
        R::LongTitle,
        R::NoText,
        R::Deviation,
        R::DeviationDigits,
        R::Limits,
        R::Fit,
        R::FitKind,
        R::ToleranceOfText,
        R::NoOwnText,
        R::LongOwnText,
        R::HiddenLetters,
        R::NoCut,
        R::NoLine,
        R::CutsNothing,
        R::HasPartsTable,
        R::NoParts,
    ];
    let mut said = std::collections::BTreeSet::new();
    for refusal in all {
        assert_eq!(refusal.to_string(), refusal.text());
        assert!(said.insert(refusal.text()), "{refusal:?} says its own");
    }
}
