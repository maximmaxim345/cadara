//! `data/changes.jsonl` holds every kind of change as a project stores it, one per line. Each
//! reads back, writes the same again, and together they give the drawing of `data/drawing.json`.

use drawing_module::{
    Along, Dimension, DimensionChange, DimensionText, Direction, Drawing, DrawingTransaction,
    GivenTolerance, LengthUnit, Measures, NoteChange, Paper, PartsTableChange, ProjectionAngle,
    Quantity, Ray, SheetChange, Shows, Side, TitleField, Tolerance, View, ViewChange,
};
use module::DataSection;
use serde_json::Value;
use std::collections::BTreeSet;

const CHANGES: &str = include_str!("data/changes.jsonl");
const DRAWING: &str = include_str!("data/drawing.json");

/// Every variant [`variants`] names. A new one goes here and into a line of the file.
const ALL: [&str; 94] = [
    "A0",
    "A1",
    "A2",
    "A3",
    "A4",
    "Above",
    "AddDimension",
    "AddNote",
    "AddPartsTable",
    "AddSheet",
    "AddView",
    "Aligned",
    "Along",
    "Angle",
    "AnsiA",
    "AnsiB",
    "AnsiC",
    "AnsiD",
    "AnsiE",
    "Around",
    "Author",
    "Away",
    "Back",
    "Below",
    "Bottom",
    "Custom",
    "Date",
    "Decimals",
    "Diameter",
    "Dimension place",
    "Distance",
    "End to end",
    "First",
    "Fit",
    "Front",
    "GiveNumbers",
    "Horizontal",
    "Inches",
    "Instead",
    "Iso",
    "Left",
    "Left side",
    "Limits",
    "List place",
    "Material",
    "Measures",
    "Millimeters",
    "Model",
    "MoveSheet",
    "Note place",
    "Note text",
    "Number",
    "Of a radius",
    "Of a size",
    "Of an angle",
    "PlaceBalloon",
    "Radius",
    "RemoveDimension",
    "RemoveNote",
    "RemovePartsTable",
    "RemoveSheet",
    "RemoveView",
    "Rename",
    "Right",
    "Right side",
    "Section",
    "SetAxes",
    "SetBalloons",
    "SetCenters",
    "SetCutLine",
    "SetDirection",
    "SetExplosion",
    "SetFlipped",
    "SetGap",
    "SetHidden",
    "SetLandscape",
    "SetPaper",
    "SetPartShown",
    "SetPartWhole",
    "SetPlace",
    "SetScale",
    "SetSide",
    "SetSmooth",
    "SetSource",
    "SetText",
    "SetTitle",
    "SetTolerance",
    "Side",
    "Symmetric",
    "Third",
    "Title",
    "Top",
    "Toward",
    "Vertical",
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
    match &view.shows {
        Shows::Model { direction: d, .. } => ["Model", direction(*d)],
        Shows::Side { side: s, .. } => ["Side", side(*s)],
        Shows::Section { .. } => ["Section", "Section"],
    }
}

const fn ray(ray: Ray) -> &'static str {
    match ray {
        Ray::Toward(_) => "Toward",
        Ray::Away(_) => "Away",
        Ray::Along(_) => "Along",
    }
}

fn measures(measures: &Measures) -> Vec<&'static str> {
    match measures {
        Measures::Distance { to, along, .. } => {
            let along = match along {
                Along::Horizontal => "Horizontal",
                Along::Vertical => "Vertical",
                Along::Aligned => "Aligned",
            };
            let whole = to.is_none().then_some("End to end");
            ["Distance", along].into_iter().chain(whole).collect()
        }
        Measures::Radius(_) => vec!["Radius"],
        Measures::Diameter(_) => vec!["Diameter"],
        Measures::Angle { rays, .. } => vec!["Angle", ray(rays[0]), ray(rays[1])],
    }
}

const fn tolerance(tolerance: &GivenTolerance) -> [&'static str; 2] {
    let on = match tolerance.on {
        Quantity::Size => "Of a size",
        Quantity::Radius => "Of a radius",
        Quantity::Angle => "Of an angle",
    };
    let off = match tolerance.off {
        Tolerance::Symmetric(_) => "Symmetric",
        Tolerance::Limits { .. } => "Limits",
        Tolerance::Fit(_) => "Fit",
    };
    [on, off]
}

const fn text(text: &DimensionText) -> &'static str {
    match text {
        DimensionText::Around { .. } => "Around",
        DimensionText::Instead(_) => "Instead",
    }
}

fn dimension(dimension: &Dimension) -> Vec<&'static str> {
    let mut used = measures(&dimension.measures);
    used.extend(dimension.tolerance.iter().flat_map(tolerance));
    used.extend(dimension.text.as_ref().map(text));
    used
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
            .chain(sheet.dimensions().iter().flat_map(dimension))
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
            ViewChange::SetPartShown { .. } => vec!["SetPartShown"],
            ViewChange::SetCutLine(_) => vec!["SetCutLine"],
            ViewChange::SetFlipped(_) => vec!["SetFlipped"],
            ViewChange::SetPartWhole { .. } => vec!["SetPartWhole"],
            ViewChange::SetAxes(_) => vec!["SetAxes"],
            ViewChange::SetCenters(_) => vec!["SetCenters"],
        },
        DrawingTransaction::RemoveView(_) => vec!["RemoveView"],
        DrawingTransaction::AddDimension(new) => {
            ["AddDimension"].into_iter().chain(dimension(new)).collect()
        }
        DrawingTransaction::EditDimension { change, .. } => match change {
            DimensionChange::SetMeasures(new) => {
                ["Measures"].into_iter().chain(measures(new)).collect()
            }
            DimensionChange::SetPlace(_) => vec!["Dimension place"],
            DimensionChange::SetDecimals(_) => vec!["Decimals"],
            DimensionChange::SetTolerance(new) => ["SetTolerance"]
                .into_iter()
                .chain(new.iter().flat_map(tolerance))
                .collect(),
            DimensionChange::SetText(new) => ["SetText"]
                .into_iter()
                .chain(new.as_ref().map(text))
                .collect(),
        },
        DrawingTransaction::RemoveDimension(_) => vec!["RemoveDimension"],
        DrawingTransaction::AddNote { .. } => vec!["AddNote"],
        DrawingTransaction::EditNote { change, .. } => match change {
            NoteChange::SetText(_) => vec!["Note text"],
            NoteChange::SetPlace(_) => vec!["Note place"],
        },
        DrawingTransaction::RemoveNote(_) => vec!["RemoveNote"],
        DrawingTransaction::AddPartsTable(_) => vec!["AddPartsTable"],
        DrawingTransaction::EditPartsTable { change, .. } => match change {
            PartsTableChange::SetPlace(_) => vec!["List place"],
            PartsTableChange::GiveNumbers(_) => vec!["GiveNumbers"],
            PartsTableChange::SetBalloons(_) => vec!["SetBalloons"],
            PartsTableChange::PlaceBalloon { .. } => vec!["PlaceBalloon"],
        },
        DrawingTransaction::RemovePartsTable(_) => vec!["RemovePartsTable"],
        DrawingTransaction::MoveSheet { .. } => vec!["MoveSheet"],
    }
}

fn changes() -> Vec<DrawingTransaction> {
    CHANGES
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e} in {line}")))
        .collect()
}

/// `line` as it is written again: a view of version 1 says that it has no center marks.
fn rewritten(line: &str) -> String {
    [true, false].into_iter().fold(line.to_owned(), |line, on| {
        let end = format!("\"smooth\":{on}}}");
        line.replace(&end, &format!("\"smooth\":{on},\"centers\":false}}"))
    })
}

#[test]
fn every_change_writes_what_it_was_read_from() {
    for (line, change) in CHANGES.lines().zip(changes()) {
        let written = serde_json::to_string(&change).expect("it writes");
        assert_eq!(written, rewritten(line));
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
