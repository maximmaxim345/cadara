//! Dimensions and notes on the sheets of a drawing.

mod common;

use common::{data_id, dimension, edge, finite, front, note, sheet, side};
use drawing_module::{
    Along, DimensionChange, Drawing, DrawingTransaction, Finite, LengthUnit, Measures, NoteChange,
    Ray, Side, ViewChange,
};
use module::DataSection;
use uuid::Uuid;

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn on(sheet: u128, view: drawing_module::View) -> DrawingTransaction {
    DrawingTransaction::AddView {
        sheet: id(sheet),
        view,
    }
}

/// Sheet 1 with view 10, its right side 11 and view 20, each with a dimension, and a note. Sheet
/// 2 with view 30.
fn drawing() -> Drawing {
    let mut drawing = Drawing::default();
    for change in [
        DrawingTransaction::AddSheet(sheet(1)),
        DrawingTransaction::AddSheet(sheet(2)),
        on(1, front(10, data_id(7))),
        on(1, side(11, 10, Side::Right)),
        on(1, front(20, data_id(8))),
        on(2, front(30, data_id(8))),
        DrawingTransaction::AddDimension(Box::new(dimension(100, 10))),
        DrawingTransaction::AddDimension(Box::new(dimension(110, 11))),
        DrawingTransaction::AddDimension(Box::new(dimension(200, 20))),
        DrawingTransaction::AddNote {
            sheet: id(1),
            note: note(500, "Deburr all edges"),
        },
    ] {
        drawing.apply(change);
    }
    drawing
}

fn dimensions(drawing: &Drawing) -> Vec<Vec<u128>> {
    let sheets = drawing.sheets().iter();
    sheets
        .map(|sheet| sheet.dimensions().iter().map(|d| d.id.as_u128()).collect())
        .collect()
}

#[test]
fn a_dimension_lies_on_the_sheet_of_its_view_and_goes_with_it() {
    let mut drawing = drawing();
    drawing.apply(DrawingTransaction::AddDimension(Box::new(dimension(
        300, 30,
    ))));
    assert_eq!(dimensions(&drawing), [vec![100, 110, 200], vec![300]]);
    drawing.apply(DrawingTransaction::RemoveView(id(10)));
    assert_eq!(
        dimensions(&drawing),
        [vec![200], vec![300]],
        "the side view went too"
    );
    drawing.apply(DrawingTransaction::RemoveDimension(id(200)));
    assert_eq!(dimensions(&drawing), [vec![], vec![300]]);
    drawing.apply(DrawingTransaction::RemoveSheet(id(2)));
    assert_eq!(drawing.dimension(id(300)), None);
}

#[test]
fn a_dimension_or_note_is_added_once_and_only_to_what_is_there() {
    let mut drawing = drawing();
    let before = drawing.clone();
    let mut again = dimension(100, 20);
    again.decimals = Some(1);
    for change in [
        DrawingTransaction::AddDimension(Box::new(again)),
        DrawingTransaction::AddDimension(Box::new(dimension(101, 99))),
        DrawingTransaction::AddNote {
            sheet: id(2),
            note: note(500, "Again"),
        },
        DrawingTransaction::AddNote {
            sheet: id(99),
            note: note(501, "Nowhere"),
        },
        DrawingTransaction::EditDimension {
            id: id(99),
            change: DimensionChange::SetDecimals(Some(1)),
        },
        DrawingTransaction::RemoveDimension(id(99)),
        DrawingTransaction::EditNote {
            id: id(99),
            change: NoteChange::SetText("Nothing".into()),
        },
        DrawingTransaction::RemoveNote(id(99)),
    ] {
        drawing.apply(change);
    }
    assert_eq!(drawing, before);
}

#[test]
fn an_edit_sets_one_thing_and_leaves_the_rest() {
    let mut drawing = drawing();
    let mut expected = dimension(100, 10);
    let edit = |change| DrawingTransaction::EditDimension {
        id: id(100),
        change,
    };
    expected.at = [30.0, 4.0].map(finite);
    drawing.apply(edit(DimensionChange::SetPlace(expected.at)));
    assert_eq!(drawing.dimension(id(100)), Some(&expected));
    expected.decimals = Some(0);
    drawing.apply(edit(DimensionChange::SetDecimals(Some(0))));
    assert_eq!(drawing.dimension(id(100)), Some(&expected));
    expected.measures = Measures::Diameter(edge(2));
    let measures = Box::new(expected.measures.clone());
    drawing.apply(edit(DimensionChange::SetMeasures(measures)));
    assert_eq!(drawing.dimension(id(100)), Some(&expected));

    let edit = |change| DrawingTransaction::EditNote {
        id: id(500),
        change,
    };
    let mut expected = note(500, "Break sharp edges\nPaint black");
    drawing.apply(edit(NoteChange::SetText(expected.text.clone())));
    expected.at = [70.0, 80.0].map(finite);
    drawing.apply(edit(NoteChange::SetPlace(expected.at)));
    assert_eq!(drawing.note(id(500)), Some(&expected));
    drawing.apply(DrawingTransaction::RemoveNote(id(500)));
    assert_eq!(drawing.note(id(500)), None);
}

#[test]
fn a_sheet_brings_its_dimensions_and_notes() {
    let first = drawing();
    let mut copy = Drawing::default();
    for sheet in first.sheets() {
        copy.apply(DrawingTransaction::AddSheet(sheet.clone()));
    }
    assert_eq!(copy, first);

    // A view the drawing already holds stays on its sheet, and so do its dimensions.
    let mut other = first.sheets()[0].clone();
    other.id = id(3);
    copy.apply(DrawingTransaction::AddSheet(other));
    let added = copy.sheet(id(3)).expect("the sheet is new");
    assert!(added.views().is_empty() && added.dimensions().is_empty() && added.notes().is_empty());
}

#[test]
fn center_marks_and_the_unit_are_switched_on_their_own() {
    let mut drawing = drawing();
    let centers = |drawing: &Drawing| drawing.view(id(10)).expect("the view exists").1.centers;
    assert!(centers(&drawing), "a new view has them");
    drawing.apply(DrawingTransaction::EditView {
        id: id(10),
        change: ViewChange::SetCenters(false),
    });
    assert!(!centers(&drawing));
    assert_eq!(drawing.length(), LengthUnit::Millimeters);
    drawing.apply(DrawingTransaction::SetLength(LengthUnit::Inches));
    assert_eq!(drawing.length(), LengthUnit::Inches);
    assert_eq!(dimensions(&drawing)[0], [100, 110, 200]);
}

/// Version 1 wrote views without center marks and sheets without dimensions.
#[test]
fn a_sheet_saved_by_version_1_reads_as_it_looked() {
    let saved = serde_json::json!({ "AddSheet": {
        "id": id(1),
        "name": "Sheet 1",
        "paper": "A4",
        "landscape": false,
        "scale": { "paper": 1, "model": 2 },
        "title": { "title": "", "number": "", "author": "", "date": "", "material": "" },
        "views": [{
            "id": id(10),
            "shows": { "Model": { "source": data_id(7), "direction": "Front", "at": [1.0, 2.0] } },
            "scale": null,
            "hidden": false,
            "smooth": true,
        }],
    }});
    let mut drawing = Drawing::default();
    drawing.apply(serde_json::from_value(saved).expect("version 1 wrote this"));
    let sheet = &drawing.sheets()[0];
    assert!(sheet.dimensions().is_empty() && sheet.notes().is_empty());
    assert!(!sheet.views()[0].centers);
}

#[test]
fn the_items_of_a_measure_come_in_order_and_are_replaced_in_place() {
    let two = Measures::Distance {
        from: edge(1),
        to: Some(edge(2)),
        along: Along::Horizontal,
    };
    let angle = Measures::Angle {
        from: edge(1),
        to: edge(2),
        rays: [Ray::Toward([Finite::ZERO; 3]), Ray::Away([Finite::ZERO; 3])],
    };
    for (measures, count) in [
        (two, 2),
        (angle, 2),
        (Measures::Radius(edge(1)), 1),
        (Measures::Diameter(edge(1)), 1),
        (dimension(1, 1).measures, 1),
    ] {
        let items: Vec<_> = measures.items().cloned().collect();
        assert_eq!(items, [edge(1), edge(2)][..count]);
        assert_eq!(measures.with_items(Clone::clone), measures);
        let mut next = 2;
        let moved = measures.with_items(|_| {
            next += 1;
            edge(next)
        });
        let items: Vec<_> = moved.items().cloned().collect();
        assert_eq!(items, [edge(3), edge(4)][..count]);
    }
}
