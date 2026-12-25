//! `data/changes.jsonl` holds every kind of change as a project stores it, one per line. Each
//! reads back, writes the same again, and together they give the drawing of `data/drawing.json`.

use drawing_module::{
    Direction, Drawing, DrawingTransaction, LengthUnit, Paper, ProjectionAngle, SheetChange, Shows,
    Side, TitleField, View, ViewChange,
};
use module::DataSection;
use serde_json::Value;
use std::collections::BTreeSet;

const CHANGES: &str = include_str!("data/changes.jsonl");
const DRAWING: &str = include_str!("data/drawing.json");

/// Every variant [`variants`] names. A new one goes here and into a line of the file.
const ALL: [&str; 50] = [
    "A0",
    "A1",
    "A2",
    "A3",
    "A4",
    "Above",
    "AddSheet",
    "AddView",
    "AnsiA",
    "AnsiB",
    "AnsiC",
    "AnsiD",
    "AnsiE",
    "Author",
    "Back",
    "Below",
    "Bottom",
    "Custom",
    "Date",
    "First",
    "Front",
    "Inches",
    "Iso",
    "Left",
    "Left side",
    "Material",
    "Millimeters",
    "Model",
    "Number",
    "RemoveSheet",
    "RemoveView",
    "Rename",
    "Right",
    "Right side",
    "SetDirection",
    "SetExplosion",
    "SetGap",
    "SetHidden",
    "SetLandscape",
    "SetPaper",
    "SetPlace",
    "SetScale",
    "SetSide",
    "SetSmooth",
    "SetSource",
    "SetTitle",
    "Side",
    "Third",
    "Title",
    "Top",
];

const fn paper(paper: Paper) -> &'static str {
    match paper {
        Paper::A4 => "A4",
        Paper::A3 => "A3",
        Paper::A2 => "A2",
        Paper::A1 => "A1",
        Paper::A0 => "A0",
        Paper::AnsiA => "AnsiA",
        Paper::AnsiB => "AnsiB",
        Paper::AnsiC => "AnsiC",
        Paper::AnsiD => "AnsiD",
        Paper::AnsiE => "AnsiE",
        Paper::Custom { .. } => "Custom",
    }
}

const fn direction(direction: Direction) -> &'static str {
    match direction {
        Direction::Front => "Front",
        Direction::Back => "Back",
        Direction::Top => "Top",
        Direction::Bottom => "Bottom",
        Direction::Left => "Left",
        Direction::Right => "Right",
        Direction::Iso => "Iso",
    }
}

const fn side(side: Side) -> &'static str {
    match side {
        Side::Left => "Left side",
        Side::Right => "Right side",
        Side::Above => "Above",
        Side::Below => "Below",
    }
}

const fn shows(view: &View) -> [&'static str; 2] {
    match view.shows {
        Shows::Model { direction: d, .. } => ["Model", direction(d)],
        Shows::Side { side: s, .. } => ["Side", side(s)],
    }
}

/// The variants a change uses, the matches failing to compile for a new one.
fn variants(change: &DrawingTransaction) -> Vec<&'static str> {
    match change {
        DrawingTransaction::SetAngle(ProjectionAngle::First) => vec!["First"],
        DrawingTransaction::SetAngle(ProjectionAngle::Third) => vec!["Third"],
        DrawingTransaction::SetLength(LengthUnit::Millimeters) => vec!["Millimeters"],
        DrawingTransaction::SetLength(LengthUnit::Inches) => vec!["Inches"],
        DrawingTransaction::AddSheet(sheet) => ["AddSheet", paper(sheet.paper)]
            .into_iter()
            .chain(sheet.views().iter().flat_map(shows))
            .collect(),
        DrawingTransaction::EditSheet { change, .. } => match change {
            SheetChange::Rename(_) => vec!["Rename"],
            SheetChange::SetPaper(new) => vec!["SetPaper", paper(*new)],
            SheetChange::SetLandscape(_) => vec!["SetLandscape"],
            SheetChange::SetScale(_) => vec!["SetScale"],
            SheetChange::SetTitle { field, .. } => vec![
                "SetTitle",
                match field {
                    TitleField::Title => "Title",
                    TitleField::Number => "Number",
                    TitleField::Author => "Author",
                    TitleField::Date => "Date",
                    TitleField::Material => "Material",
                },
            ],
        },
        DrawingTransaction::RemoveSheet(_) => vec!["RemoveSheet"],
        DrawingTransaction::AddView { view, .. } => {
            ["AddView"].into_iter().chain(shows(view)).collect()
        }
        DrawingTransaction::EditView { change, .. } => match change {
            ViewChange::SetSource(_) => vec!["SetSource"],
            ViewChange::SetDirection(new) => vec!["SetDirection", direction(*new)],
            ViewChange::SetPlace(_) => vec!["SetPlace"],
            ViewChange::SetSide(new) => vec!["SetSide", side(*new)],
            ViewChange::SetGap(_) => vec!["SetGap"],
            ViewChange::SetScale(_) => vec!["SetScale"],
            ViewChange::SetHidden(_) => vec!["SetHidden"],
            ViewChange::SetSmooth(_) => vec!["SetSmooth"],
            ViewChange::SetExplosion(_) => vec!["SetExplosion"],
        },
        DrawingTransaction::RemoveView(_) => vec!["RemoveView"],
    }
}

fn changes() -> Vec<DrawingTransaction> {
    CHANGES
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e} in {line}")))
        .collect()
}

#[test]
fn every_change_writes_what_it_was_read_from() {
    for (line, change) in CHANGES.lines().zip(changes()) {
        assert_eq!(serde_json::to_string(&change).expect("it writes"), line);
    }
}

#[test]
fn the_changes_use_every_variant() {
    let used: BTreeSet<_> = changes().iter().flat_map(variants).collect();
    assert_eq!(used, BTreeSet::from(ALL));
}

#[test]
fn the_changes_give_the_recorded_drawing() {
    let mut drawing = Drawing::default();
    for change in changes() {
        drawing.apply(change);
    }
    let shown = serde_json::to_value(&drawing).expect("it writes");
    let recorded: Value = serde_json::from_str(DRAWING).expect("the record is JSON");
    assert_eq!(shown, recorded, "{shown:#}");
    let read: Drawing = serde_json::from_value(recorded).expect("the record reads");
    assert_eq!(read, drawing);
}
