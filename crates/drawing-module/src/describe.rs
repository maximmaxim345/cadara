//! How the objects, fields and values of a drawing read in a review, in the words of its dialogs.

use crate::fields::{id, read};
use crate::names::words;
use crate::{
    view_name, Along, DimensionChange, DimensionText, Drawing, DrawingTransaction, Finite,
    LengthUnit, Measures, NoteChange, PartsTableChange, ProjectionAngle, Quantity, Scale,
    SheetChange, TitleField, Tolerance, ViewChange,
};
use modeling_module::expression::{self, Units};
use modeling_module::number::Unit;
use modeling_module::number_text::{
    format_decimals, format_value, value_text as number, with_unit,
};
use serde_json::Value;
use uuid::Uuid;

/// The letters of a note that name it.
const NAMING_LETTERS: usize = 32;

/// `name` of the view or note `id`, with its sheet where there are several.
fn on_sheet(data: &Drawing, id: Uuid, name: String) -> Option<String> {
    let sheet = data.sheet_with(id)?;
    Some(if data.sheets().len() > 1 {
        words::drawing_on_sheet(name, &sheet.name)
    } else {
        name
    })
}

fn view(data: &Drawing, id: Uuid) -> Option<String> {
    let name = view_name(data, data.view(id)?.1);
    on_sheet(data, id, name.into_owned())
}

/// `text` in one line, cut between two words after about `letters`.
fn shortened(text: &str, letters: usize) -> String {
    let mut line = text.lines().map(str::trim).collect::<Vec<_>>().join(" / ");
    if let Some((end, _)) = line.char_indices().nth(letters) {
        let end = line[..end].rfind(' ').unwrap_or(end);
        line.truncate(end);
        line.push('…');
    }
    line
}

/// The name of `object`.
pub fn object_name(data: &Drawing, object: &Value) -> Option<String> {
    if let Some(sheet) = id(object, "sheet") {
        return Some(data.sheet(sheet)?.name.clone());
    }
    if let Some(id) = id(object, "view") {
        return view(data, id);
    }
    if let Some(dimension) = id(object, "dimension") {
        let of = data.dimension(dimension)?.view;
        return Some(words::drawing_dimension_in(view(data, of)?));
    }
    if let Some(note) = id(object, "note") {
        let text = shortened(&data.note(note)?.text, NAMING_LETTERS);
        return on_sheet(data, note, words::drawing_note_named(text));
    }
    let list = data.parts_table(id(object, "parts_list")?)?;
    Some(words::drawing_parts_list_of(view(data, list.view)?))
}

/// The label of the field `target`.
pub fn field_name(target: &Value) -> Option<String> {
    let label = match target.get("field")?.as_str()? {
        "angle" => words::drawing_projection_angle(),
        "length_unit" => words::drawing_length_unit(),
        "name" => words::drawing_sheet_name(),
        "paper" => words::drawing_paper(),
        "landscape" => words::drawing_orientation(),
        "scale" => words::drawing_scale_label(),
        "title" => {
            let field = match serde::Deserialize::deserialize(target.get("text")?).ok()? {
                TitleField::Title => words::drawing_title(),
                TitleField::Number => words::drawing_title_number(),
                TitleField::Author => words::drawing_title_author(),
                TitleField::Date => words::drawing_title_date(),
                TitleField::Material => words::drawing_list_material(),
            };
            return Some(words::drawing_in_title_block(field));
        }
        "source" => words::drawing_model(),
        "direction" => words::drawing_direction(),
        "place" => words::drawing_position(),
        "side" => words::drawing_seen_from(),
        "gap" => words::drawing_gap(),
        "hidden" => words::drawing_hidden_lines(),
        "smooth" => words::drawing_tangent_edges(),
        "centers" => words::drawing_center_marks(),
        "axes" => words::drawing_center_lines(),
        "explosion" => words::drawing_exploded_view(),
        "part_shown" => words::drawing_part_shown(),
        "part_whole" => words::drawing_part_whole(),
        "cut_line" => words::drawing_cut_line(),
        "flipped" => words::drawing_section_flip(),
        "measures" => words::drawing_measurement(),
        "decimals" => words::drawing_decimals(),
        "tolerance" => words::drawing_tolerance(),
        "text" => words::drawing_text(),
        "balloons" => words::drawing_balloons(),
        "balloon" => {
            let number = target.get("number")?.as_u64()?;
            return Some(words::drawing_position_of_number(number.to_string()));
        }
        _ => return None,
    };
    Some(label.into())
}

const fn unit(length: LengthUnit) -> expression::LengthUnit {
    match length {
        LengthUnit::Millimeters => expression::LengthUnit::Millimeter,
        LengthUnit::Inches => expression::LengthUnit::Inch,
    }
}

/// The units lengths and angles of `data` read in.
fn units(data: &Drawing) -> Units {
    Units {
        length: unit(data.length()),
        ..Units::default()
    }
}

fn place(units: Units, [x, y]: [Finite; 2]) -> String {
    let x = number(units, Unit::Millimeter, x.get());
    format!("{x}, {}", with_unit(units, Unit::Millimeter, y.get()))
}

fn yes(yes: bool) -> String {
    let text = if yes {
        words::drawing_yes()
    } else {
        words::drawing_no()
    };
    text.into()
}

fn scale(scale: Scale) -> String {
    format!("{}:{}", scale.paper, scale.model)
}

fn tolerance(units: Units, on: Quantity, off: &Tolerance) -> String {
    let unit = match on {
        Quantity::Size | Quantity::Radius => Unit::Millimeter,
        Quantity::Angle => Unit::Degree,
    };
    let inches = unit == Unit::Millimeter && units.length == expression::LengthUnit::Inch;
    // As many decimals as a tolerance takes.
    let decimals = if inches { 6 } else { 4 };
    let limit = |limit: Finite| format_decimals(limit.get() / units.factor(unit), decimals);
    let signed = |of: Finite| {
        let sign = if of.get() > 0.0 { "+" } else { "" };
        format!("{sign}{}", limit(of))
    };
    let suffix = units.suffix(unit);
    match off {
        Tolerance::Symmetric(off) => format!("±{} {suffix}", limit(*off)),
        Tolerance::Limits { upper, lower } => {
            format!("{} / {} {suffix}", signed(*upper), signed(*lower))
        }
        Tolerance::Fit(code) => code.clone(),
    }
}

fn measures(measures: &Measures) -> &'static str {
    match measures {
        Measures::Distance { along, .. } => match along {
            Along::Aligned => words::drawing_aligned(),
            Along::Horizontal => words::drawing_horizontal(),
            Along::Vertical => words::drawing_vertical(),
        },
        Measures::Radius(_) => words::drawing_radius(),
        Measures::Diameter(_) => words::drawing_diameter(),
        Measures::Angle { .. } => words::drawing_angle(),
    }
}

fn of_sheet(change: &SheetChange) -> String {
    match change {
        SheetChange::Rename(name) => name.clone(),
        SheetChange::SetPaper(paper) => paper.name().map_or_else(
            || {
                let [width, height] = paper.size().map(format_value);
                words::drawing_paper_size(width, height)
            },
            Into::into,
        ),
        SheetChange::SetLandscape(true) => words::drawing_landscape().into(),
        SheetChange::SetLandscape(false) => words::drawing_portrait().into(),
        SheetChange::SetScale(new) => scale(*new),
        SheetChange::SetTitle { text, .. } if text.is_empty() => words::drawing_empty().into(),
        SheetChange::SetTitle { text, .. } => text.clone(),
    }
}

/// `None` for what only the project can name, and for a line.
fn of_view(data: &Drawing, id: Uuid, change: &ViewChange) -> Option<String> {
    Some(match change {
        ViewChange::SetSource(_)
        | ViewChange::SetExplosion(Some(_))
        | ViewChange::SetCutLine(_) => {
            return None;
        }
        ViewChange::SetExplosion(None) => words::drawing_assembled().into(),
        ViewChange::SetDirection(direction) => direction.name().into(),
        ViewChange::SetPlace(at) => place(units(data), *at),
        ViewChange::SetSide(side) => side.name().into(),
        ViewChange::SetGap(gap) => with_unit(units(data), Unit::Millimeter, gap.get()),
        ViewChange::SetScale(Some(new)) => scale(*new),
        ViewChange::SetScale(None) => {
            let belongs = data.view(id)?.1.parent().is_some();
            let same = if belongs {
                words::drawing_scale_of_view()
            } else {
                words::drawing_scale_of_sheet()
            };
            same.into()
        }
        ViewChange::SetHidden(on)
        | ViewChange::SetSmooth(on)
        | ViewChange::SetCenters(on)
        | ViewChange::SetAxes(on)
        | ViewChange::SetFlipped(on)
        | ViewChange::SetPartShown { shown: on, .. }
        | ViewChange::SetPartWhole { whole: on, .. } => yes(*on),
    })
}

fn of_dimension(units: Units, change: &DimensionChange) -> String {
    match change {
        DimensionChange::SetMeasures(new) => measures(new).into(),
        DimensionChange::SetPlace(at) => place(units, *at),
        DimensionChange::SetDecimals(None) => words::drawing_automatic().into(),
        DimensionChange::SetDecimals(Some(decimals)) => decimals.to_string(),
        DimensionChange::SetTolerance(None) => words::drawing_tolerance_none().into(),
        DimensionChange::SetTolerance(Some(given)) => tolerance(units, given.on, &given.off),
        DimensionChange::SetText(None) => words::drawing_number_measured().into(),
        DimensionChange::SetText(Some(DimensionText::Instead(text))) => text.clone(),
        DimensionChange::SetText(Some(DimensionText::Around { before, after })) => {
            // The dots stand for the measured number.
            let around = [before.as_str(), "…", after.as_str()];
            let around = around.map(str::trim).into_iter();
            let written: Vec<&str> = around.filter(|text| !text.is_empty()).collect();
            written.join(" ")
        }
    }
}

/// `value`, a change of a field, as the field shows it.
pub fn value_text(data: &Drawing, value: &Value) -> Option<String> {
    /// The letters of a note in one input of a review.
    const LETTERS: usize = 80;
    let units = units(data);
    Some(match read(value)? {
        DrawingTransaction::SetAngle(ProjectionAngle::First) => words::drawing_first_angle().into(),
        DrawingTransaction::SetAngle(ProjectionAngle::Third) => words::drawing_third_angle().into(),
        DrawingTransaction::SetLength(length) => unit(length).name().into(),
        DrawingTransaction::EditSheet { change, .. } => of_sheet(&change),
        DrawingTransaction::EditView { id, change } => return of_view(data, id, &change),
        DrawingTransaction::EditDimension { change, .. } => of_dimension(units, &change),
        DrawingTransaction::EditNote { change, .. } => match change {
            NoteChange::SetText(text) => shortened(&text, LETTERS),
            NoteChange::SetPlace(at) => place(units, at),
        },
        DrawingTransaction::EditPartsTable { change, .. } => match change {
            PartsTableChange::SetPlace(Some(at))
            | PartsTableChange::PlaceBalloon { at: Some(at), .. } => place(units, at),
            PartsTableChange::SetPlace(None) => words::drawing_above_title_block().into(),
            PartsTableChange::PlaceBalloon { at: None, .. } => words::drawing_automatic().into(),
            PartsTableChange::SetBalloons(on) => yes(on),
            PartsTableChange::GiveNumbers(_) => return None,
        },
        _ => return None,
    })
}
