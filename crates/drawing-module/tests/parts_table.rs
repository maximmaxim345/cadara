//! The parts list of an assembly on a sheet: its numbers, and what each edit writes and refuses.

mod common;

use common::{data_id, finite, front, sheet, side};
use drawing_module::tool::{
    changes, DrawingTool, PartsTableEdit, Refusal, SheetChoice, ViewEdit, Writes,
};
use drawing_module::{
    Drawing, DrawingTransaction, Finite, Paper, Part, PartNumber, PartsTable, PartsTableChange,
    Side,
};
use modeling_module::expression::{Expression, ParameterOverrides, Units};
use module::DataSection;
use uuid::Uuid;

const SHEET: Uuid = Uuid::from_u128(1);
const FRONT: Uuid = Uuid::from_u128(2);
const RIGHT: Uuid = Uuid::from_u128(3);
const LIST: Uuid = Uuid::from_u128(4);

/// A sheet with a front view of an assembly and the view from the right of it.
fn drawn() -> Drawing {
    let mut drawing = Drawing::default();
    for change in [
        DrawingTransaction::AddSheet(sheet(1)),
        DrawingTransaction::AddView {
            sheet: SHEET,
            view: front(2, data_id(1)),
        },
        DrawingTransaction::AddView {
            sheet: SHEET,
            view: side(3, 2, Side::Right),
        },
    ] {
        drawing.apply(change);
    }
    drawing
}

fn part(source: u128) -> Part {
    Part {
        source: data_id(source),
        overrides: ParameterOverrides::new(),
    }
}

/// `part` with a parameter set to `text`.
fn made(source: u128, text: &str) -> Part {
    let length = Expression {
        text: text.into(),
        units: Units::default(),
    };
    Part {
        overrides: [(Uuid::from_u128(70), length)].into(),
        ..part(source)
    }
}

fn numbered(parts: &[Part]) -> PartsTable {
    let mut table = PartsTable::new(LIST, FRONT);
    table.numbers = table.unsaved(parts);
    table
}

fn written(
    drawing: &Drawing,
    edit: impl FnOnce(DrawingTool<'_>) -> Result<Writes, Refusal>,
) -> Drawing {
    let tool = DrawingTool::new(drawing);
    tool.applied(edit(tool).expect("the drawing takes the edit"))
}

/// The drawing with a list of the parts 11 and 12.
fn listed() -> Drawing {
    let edit = PartsTableEdit::default();
    written(&drawn(), |tool| {
        tool.add_parts_table(LIST, RIGHT, &edit, &[part(11), part(12)])
    })
}

#[test]
fn a_part_keeps_its_number_when_others_come_or_go() {
    let table = numbered(&[part(11), part(12), part(13)]);
    assert_eq!(table.numbers_of(&[part(11), part(12), part(13)]), [1, 2, 3]);
    assert_eq!(table.numbers_of(&[part(13), part(11)]), [3, 1]);
    // The number of the one that left stays free, so an old print is not wrong about it.
    assert_eq!(table.numbers_of(&[part(14), part(13), part(11)]), [4, 3, 1]);
    assert_eq!(table.numbers_of(&[part(12)]), [2], "back again");
}

#[test]
fn a_part_with_other_parameters_takes_the_number_of_its_old_self() {
    let table = numbered(&[made(11, "10"), part(12)]);
    assert_eq!(table.numbers_of(&[made(11, "20"), part(12)]), [1, 2]);
    // Beside the old one it is another part.
    let both = [made(11, "20"), part(12), made(11, "10")];
    assert_eq!(table.numbers_of(&both), [3, 2, 1]);
}

#[test]
fn two_people_who_number_a_part_each_get_two_numbers() {
    let mut drawing = listed();
    let give = |number, part| DrawingTransaction::EditPartsTable {
        id: LIST,
        change: PartsTableChange::GiveNumbers(vec![PartNumber { part, number }]),
    };
    drawing.apply(give(3, part(13)));
    drawing.apply(give(3, part(14)));
    drawing.apply(give(9, part(13)));
    let table = drawing.parts_table(LIST).unwrap();
    let numbers = table.numbers_of(&[part(11), part(12), part(13), part(14)]);
    assert_eq!(numbers, [1, 2, 3, 4]);
}

#[test]
fn every_part_has_its_own_number_whatever_an_entry_brings() {
    let numbers = |drawing: &Drawing| -> Vec<u32> {
        let table = drawing.parts_table(LIST).unwrap();
        table.numbers.iter().map(|given| given.number).collect()
    };
    let last = |source| PartNumber {
        part: part(source),
        number: u32::MAX,
    };
    let mut drawing = listed();
    for source in [21, 22, 23] {
        drawing.apply(DrawingTransaction::EditPartsTable {
            id: LIST,
            change: PartsTableChange::GiveNumbers(vec![last(source)]),
        });
    }
    assert_eq!(numbers(&drawing), [1, 2, u32::MAX, 3, 4]);
    let table = drawing.parts_table(LIST).unwrap();
    assert_eq!(table.numbers_of(&[part(30), part(31), part(22)]), [5, 6, 3]);

    // A new list with one number for all, and with the same part twice.
    let mut table = PartsTable::new(LIST, FRONT);
    table.numbers = vec![last(21), last(22), last(21), last(23)];
    let mut drawing = drawn();
    drawing.apply(DrawingTransaction::AddPartsTable(Box::new(table)));
    assert_eq!(numbers(&drawing), [u32::MAX, 1, 2]);
}

#[test]
fn a_long_list_of_one_number_is_read_at_once() {
    let mut table = PartsTable::new(LIST, FRONT);
    table.numbers = (0..50_000)
        .map(|source| PartNumber {
            part: part(source),
            number: 7,
        })
        .collect();
    let mut drawing = drawn();
    drawing.apply(DrawingTransaction::AddPartsTable(Box::new(table)));
    let table = drawing.parts_table(LIST).unwrap();
    let numbers: std::collections::BTreeSet<_> =
        table.numbers.iter().map(|given| given.number).collect();
    assert_eq!(numbers.len(), 50_000);
}

#[test]
fn a_list_belongs_to_the_view_of_a_model_and_goes_with_it() {
    let drawing = listed();
    let table = drawing.parts_table(LIST).unwrap();
    assert_eq!(
        (table.view, table.at, table.balloons),
        (FRONT, None, true),
        "also when it was started at a side view"
    );
    let tool = DrawingTool::new(&drawing);
    let edit = PartsTableEdit::default();
    let other = Uuid::from_u128(5);
    let again = tool.add_parts_table(other, FRONT, &edit, &[part(11)]);
    assert_eq!(again, Err(Refusal::HasPartsTable));
    let blank = drawn();
    let tool = DrawingTool::new(&blank);
    let empty = tool.add_parts_table(LIST, FRONT, &edit, &[]);
    assert_eq!(empty, Err(Refusal::NoParts));
    let used = tool.add_parts_table(FRONT, FRONT, &edit, &[part(11)]);
    assert_eq!(used, Err(Refusal::Taken));
    let gone = tool.add_parts_table(LIST, other, &edit, &[part(11)]);
    assert_eq!(gone, Err(Refusal::Gone));

    let deleted = written(&drawing, |tool| tool.remove_parts_table(LIST));
    assert!(deleted.parts_table(LIST).is_none());
    let without_side = written(&drawing, |tool| tool.remove_view(RIGHT));
    assert!(without_side.parts_table(LIST).is_some());
    let without_view = written(&drawing, |tool| tool.remove_view(FRONT));
    assert!(without_view.parts_table(LIST).is_none());
}

#[test]
fn an_edit_sets_the_fields_it_names_and_saves_new_numbers() {
    let at = [150.0, 80.0].map(finite);
    let parts = [part(11), part(12)];
    let drawing = listed();
    let tool = DrawingTool::new(&drawing);
    let nothing = tool.edit_parts_table(LIST, PartsTableEdit::default(), &parts);
    assert_eq!(changes(nothing.unwrap()).count(), 0);
    let all = PartsTableEdit {
        at: Some(Some(at)),
        balloons: Some(false),
        placed: [(2, Some(at)), (3, Some(at))].into(),
    };
    let more = [part(11), part(12), part(13)];
    let edited = written(&drawing, |tool| {
        tool.edit_parts_table(LIST, all.clone(), &more)
    });
    let table = edited.parts_table(LIST).unwrap();
    assert_eq!((table.at, table.balloons), (Some(at), false));
    assert_eq!(table.placed, [(2, at), (3, at)].into());
    assert_eq!(table.unsaved(&more), []);

    let back = PartsTableEdit {
        at: Some(None),
        balloons: None,
        placed: [(2, None)].into(),
    };
    let edited = written(&edited, |tool| tool.edit_parts_table(LIST, back, &more));
    let table = edited.parts_table(LIST).unwrap();
    assert_eq!((table.at, table.balloons), (None, false));
    assert_eq!(table.placed, [(3, at)].into());

    let unknown = tool.edit_parts_table(LIST, all, &parts);
    assert_eq!(unknown, Err(Refusal::Gone), "no part has the number 3");
}

#[test]
fn another_assembly_starts_the_numbers_over() {
    let drawing = listed();
    let edit = ViewEdit {
        source: Some(data_id(7)),
        ..ViewEdit::default()
    };
    let turned = written(&drawing, |tool| tool.edit_view(FRONT, edit));
    let table = turned.parts_table(LIST).unwrap();
    assert_eq!(table.numbers, []);
    assert_eq!(table.numbers_of(&[part(12)]), [1]);
}

#[test]
fn a_moved_list_stays_on_its_sheet_with_other_paper() {
    let at = [200.0, 280.0].map(finite);
    let edit = PartsTableEdit {
        at: Some(Some(at)),
        ..PartsTableEdit::default()
    };
    let drawing = written(&drawn(), |tool| {
        tool.add_parts_table(LIST, FRONT, &edit, &[part(11)])
    });
    let opened = SheetChoice::of(&drawing, &drawing.sheets()[0]);
    let larger = written(&drawing, |tool| {
        tool.set_sheet(SHEET, &opened, &opened.on(Paper::A3))
    });
    let [old, new] = [&drawing, &larger].map(|drawing| {
        let block = drawing.sheets()[0].title_block();
        let table = drawing.parts_table(LIST).unwrap();
        let place = table.at.unwrap().map(Finite::get);
        (block, place)
    });
    assert_ne!(old.1, new.1);
    assert!(larger.sheets()[0].border().high[0] >= new.1[0]);
}
