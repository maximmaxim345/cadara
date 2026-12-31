mod common;

use common::{data_id, finite, front, sheet, side};
use drawing_module::{
    Direction, Drawing, DrawingTransaction, Finite, NotFinite, Paper, Scale, SheetChange, Shows,
    Side, ViewChange,
};
use module::DataSection;
use std::collections::BTreeSet;
use uuid::Uuid;

const SHEET: Uuid = Uuid::from_u128(1);

fn add(view: drawing_module::View) -> DrawingTransaction {
    DrawingTransaction::AddView { sheet: SHEET, view }
}

fn edit(view: u128, change: ViewChange) -> DrawingTransaction {
    DrawingTransaction::EditView {
        id: Uuid::from_u128(view),
        change,
    }
}

/// A front view 10, its right side 11, the view above that 12 and a second front view 20.
fn drawing() -> Drawing {
    let mut drawing = Drawing::default();
    for change in [
        DrawingTransaction::AddSheet(sheet(1)),
        add(front(10, data_id(7))),
        add(side(11, 10, Side::Right)),
        add(side(12, 11, Side::Above)),
        add(front(20, data_id(8))),
    ] {
        drawing.apply(change);
    }
    drawing
}

fn views(drawing: &Drawing) -> Vec<u128> {
    drawing
        .sheets()
        .iter()
        .flat_map(drawing_module::Sheet::views)
        .map(|view| view.id.as_u128())
        .collect()
}

#[test]
fn removing_a_view_removes_its_sides_and_theirs() {
    let mut drawing = drawing();
    drawing.apply(DrawingTransaction::RemoveView(Uuid::from_u128(10)));
    assert_eq!(views(&drawing), [20]);
}

#[test]
fn a_side_view_needs_the_view_it_belongs_to_on_its_sheet() {
    let mut drawing = drawing();
    drawing.apply(add(side(30, 99, Side::Left)));
    drawing.apply(add(side(31, 31, Side::Left)));
    drawing.apply(DrawingTransaction::AddSheet(sheet(2)));
    drawing.apply(DrawingTransaction::AddView {
        sheet: Uuid::from_u128(2),
        view: side(32, 10, Side::Left),
    });
    assert_eq!(views(&drawing), [10, 11, 12, 20]);
}

#[test]
fn an_iso_view_has_no_sides() {
    let mut drawing = drawing();
    let before = drawing.clone();
    drawing.apply(edit(10, ViewChange::SetDirection(Direction::Iso)));
    assert_eq!(drawing, before, "view 10 has sides");

    drawing.apply(edit(20, ViewChange::SetDirection(Direction::Iso)));
    let iso = drawing.clone();
    assert_ne!(iso, before, "view 20 has none");
    drawing.apply(add(side(21, 20, Side::Left)));
    assert_eq!(drawing, iso);

    drawing.apply(DrawingTransaction::RemoveView(Uuid::from_u128(11)));
    drawing.apply(edit(10, ViewChange::SetDirection(Direction::Iso)));
    let (_, view) = drawing.view(Uuid::from_u128(10)).expect("the view exists");
    assert!(matches!(
        view.shows,
        Shows::Model {
            direction: Direction::Iso,
            ..
        }
    ));
}

#[test]
fn a_sheet_moves_before_another_one_or_last() {
    let mut drawing = Drawing::default();
    for id in 1..=3 {
        drawing.apply(DrawingTransaction::AddSheet(sheet(id)));
    }
    let mut moves = |id, before: Option<u128>| {
        drawing.apply(DrawingTransaction::MoveSheet {
            id: Uuid::from_u128(id),
            before: before.map(Uuid::from_u128),
        });
        let sheets = drawing.sheets().iter();
        sheets.map(|sheet| sheet.id.as_u128()).collect::<Vec<_>>()
    };
    assert_eq!(moves(3, Some(1)), [3, 1, 2]);
    assert_eq!(moves(3, Some(2)), [1, 3, 2]);
    assert_eq!(moves(1, None), [3, 2, 1]);
    assert_eq!(moves(2, Some(2)), [3, 2, 1], "before itself");
    assert_eq!(moves(3, Some(9)), [3, 2, 1], "before one that is gone");
    assert_eq!(moves(9, None), [3, 2, 1], "one that is gone");
}

#[test]
fn a_view_or_sheet_is_added_once() {
    let mut drawing = drawing();
    let before = drawing.clone();
    drawing.apply(DrawingTransaction::AddSheet(sheet(1)));
    drawing.apply(add(front(10, data_id(9))));
    assert_eq!(drawing, before);
}

#[test]
fn an_added_sheet_brings_its_views() {
    let first = drawing();
    let mut copy = Drawing::default();
    copy.apply(DrawingTransaction::AddSheet(first.sheets()[0].clone()));
    assert_eq!(copy, first);
}

#[test]
fn a_change_to_what_is_gone_does_nothing() {
    let mut drawing = drawing();
    let before = drawing.clone();
    let gone = Uuid::from_u128(99);
    for change in [
        DrawingTransaction::EditSheet {
            id: gone,
            change: SheetChange::SetLandscape(true),
        },
        DrawingTransaction::RemoveSheet(gone),
        DrawingTransaction::AddView {
            sheet: gone,
            view: front(30, data_id(7)),
        },
        edit(99, ViewChange::SetHidden(true)),
        DrawingTransaction::RemoveView(gone),
    ] {
        drawing.apply(change);
    }
    assert_eq!(drawing, before);
}

#[test]
fn a_change_that_does_not_fit_what_the_view_shows_does_nothing() {
    let mut drawing = drawing();
    let before = drawing.clone();
    for change in [
        edit(10, ViewChange::SetSide(Side::Left)),
        edit(10, ViewChange::SetGap(finite(5.0))),
        edit(11, ViewChange::SetSource(data_id(9))),
        edit(11, ViewChange::SetDirection(Direction::Iso)),
        edit(11, ViewChange::SetPlace([0.0, 0.0].map(finite))),
    ] {
        drawing.apply(change);
    }
    assert_eq!(drawing, before);
}

#[test]
fn a_paper_without_a_size_is_refused() {
    let mut drawing = drawing();
    let before = drawing.clone();
    let empty = Paper::Custom {
        width: finite(0.0),
        height: finite(100.0),
    };
    drawing.apply(DrawingTransaction::EditSheet {
        id: SHEET,
        change: SheetChange::SetPaper(empty),
    });
    let mut other = sheet(2);
    other.paper = empty;
    drawing.apply(DrawingTransaction::AddSheet(other));
    assert_eq!(drawing, before);
}

#[test]
fn a_view_takes_the_scale_of_the_view_it_is_a_side_of_then_of_the_sheet() {
    let mut drawing = drawing();
    let id = Uuid::from_u128;
    assert_eq!(drawing.scale_of(id(12)), Scale::new(1, 2));
    drawing.apply(edit(10, ViewChange::SetScale(Some(Scale::FULL))));
    assert_eq!(drawing.scale_of(id(12)), Some(Scale::FULL));
    assert_eq!(drawing.scale_of(id(20)), Scale::new(1, 2));
    drawing.apply(edit(12, ViewChange::SetScale(Scale::new(5, 1))));
    assert_eq!(drawing.scale_of(id(12)).map(Scale::factor), Some(5.0));
    assert_eq!(drawing.scale_of(id(99)), None);
}

#[test]
fn a_drawing_reads_each_part_its_views_show_once() {
    let mut drawing = drawing();
    drawing.apply(add(front(21, data_id(7))));
    assert_eq!(drawing.sources(), [data_id(7), data_id(8)]);
    drawing.apply(edit(20, ViewChange::SetSource(data_id(7))));
    assert_eq!(drawing.sources(), [data_id(7)]);
}

#[test]
fn landscape_turns_paper_with_a_name_and_no_other() {
    let mut a3 = sheet(1);
    a3.paper = Paper::A3;
    a3.landscape = true;
    assert_eq!(a3.size(), [420.0, 297.0]);
    a3.paper = Paper::Custom {
        width: finite(100.0),
        height: finite(300.0),
    };
    assert_eq!(a3.size(), [100.0, 300.0]);
}

#[test]
fn a_number_a_file_can_not_hold_is_refused() {
    for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(Finite::try_from(number), Err(NotFinite));
    }
    assert_eq!(finite(-0.0).get().to_bits(), 0);
    assert_eq!(Scale::new(0, 1), None);
    assert_eq!(Scale::new(1, 0), None);
}

#[test]
fn a_moved_view_keeps_what_it_shows() {
    let mut drawing = drawing();
    drawing.apply(edit(10, ViewChange::SetPlace([5.0, 6.0].map(finite))));
    let (_, view) = drawing.view(Uuid::from_u128(10)).expect("the view exists");
    assert_eq!(
        view.shows,
        Shows::Model {
            source: data_id(7),
            direction: Direction::Front,
            at: [5.0, 6.0].map(finite),
            explosion: None,
            left_out: BTreeSet::new(),
        }
    );
}

#[test]
fn a_side_view_shows_the_exploded_view_of_the_view_it_belongs_to() {
    let mut drawing = drawing();
    let apart = Some(Uuid::from_u128(70));
    let shown =
        |drawing: &Drawing| [10, 11, 12, 20].map(|id| drawing.explosion(Uuid::from_u128(id)));
    assert_eq!(shown(&drawing), [None; 4]);
    drawing.apply(edit(10, ViewChange::SetExplosion(apart)));
    assert_eq!(shown(&drawing), [apart, apart, apart, None]);

    let before = drawing.clone();
    drawing.apply(edit(12, ViewChange::SetExplosion(None)));
    assert_eq!(drawing, before, "a side view has none of its own");
}

#[test]
fn a_side_view_leaves_out_what_the_view_it_belongs_to_does() {
    let mut drawing = drawing();
    let show = |part, shown| {
        let part = Uuid::from_u128(part);
        ViewChange::SetPartShown { part, shown }
    };
    let shown =
        |drawing: &Drawing| [10, 11, 12, 20].map(|id| drawing.left_out(Uuid::from_u128(id)).len());
    assert_eq!(shown(&drawing), [0; 4]);
    drawing.apply(edit(10, show(70, false)));
    drawing.apply(edit(10, show(71, false)));
    assert_eq!(shown(&drawing), [2, 2, 2, 0]);

    let before = drawing.clone();
    drawing.apply(edit(12, show(70, true)));
    assert_eq!(drawing, before, "a side view has none of its own");
    drawing.apply(edit(10, ViewChange::SetSource(data_id(7))));
    assert_eq!(drawing, before, "the same source");
    drawing.apply(edit(10, show(70, true)));
    assert_eq!(shown(&drawing), [1, 1, 1, 0], "the other one stays out");
    drawing.apply(edit(10, ViewChange::SetSource(data_id(8))));
    assert_eq!(shown(&drawing), [0; 4], "another one has other parts");
}

#[test]
fn another_source_ends_the_exploded_view() {
    let mut drawing = drawing();
    let apart = Some(Uuid::from_u128(70));
    drawing.apply(edit(10, ViewChange::SetExplosion(apart)));
    drawing.apply(edit(10, ViewChange::SetSource(data_id(7))));
    assert_eq!(
        drawing.explosion(Uuid::from_u128(10)),
        apart,
        "the same one"
    );
    drawing.apply(edit(10, ViewChange::SetSource(data_id(8))));
    assert_eq!(drawing.explosion(Uuid::from_u128(10)), None);
}

#[test]
fn a_view_without_an_exploded_view_is_stored_as_before() {
    let view = front(10, data_id(7));
    let stored = format!(
        r#"{{"id":"{}","shows":{{"Model":{{"source":"{}","direction":"Front","at":[100.0,150.0]}}}},"scale":null,"hidden":false,"smooth":false,"centers":true}}"#,
        Uuid::from_u128(10),
        Uuid::from_u128(7),
    );
    assert_eq!(serde_json::to_string(&view).unwrap(), stored);
    let read: drawing_module::View = serde_json::from_str(&stored).unwrap();
    assert_eq!(read, view);
}
