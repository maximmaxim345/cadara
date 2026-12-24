//! What a part edited in place says about its placements in the assembly around it.
//!
//! The notes under each Parameters row and under a step dialog's number field name the value a
//! parameter or a field takes at each placement where its overrides change it.

use crate::documents::and_list;
use modeling_module::expression::{self, Expression, Parameter, ParameterOverrides, Units};
use modeling_module::number::Unit;
use modeling_module::parameters::Parameters;

/// One placement of the part edited in place, in the order of the assembly's Parts panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub name: String,
    /// The placement being edited, which its notes mark "(this one)".
    pub edited: bool,
    /// The overrides of the placement that change the part.
    pub overrides: ParameterOverrides,
}

impl Placement {
    /// The name as notes write it, "(this one)" after the edited placement's.
    fn label(&self) -> String {
        if self.edited {
            format!("{} (this one)", self.name)
        } else {
            self.name.clone()
        }
    }
}

/// How a value reads at one placement.
#[derive(Debug, Clone, PartialEq)]
enum Reading {
    /// As in the part itself.
    Source,
    /// The placement overrides the parameter with this text.
    Uses(String),
    /// The value differs, through the overridden parameters it reads.
    From(String, Vec<String>),
}

/// The text of `expression` read in `unit` within `scope`: its value with the unit's suffix, a
/// plain number without one.
fn value_text(
    expression: &Expression,
    scope: &[Parameter],
    unit: Option<Unit>,
    units: Units,
) -> Option<String> {
    let value = expression
        .evaluate(unit.unwrap_or(Unit::Count), scope)
        .ok()?;
    Some(unit.map_or_else(
        || crate::ui::numbers::format_value(value),
        |unit| {
            format!(
                "{} {}",
                crate::ui::numbers::value_text(units, unit, value),
                units.suffix(unit)
            )
        },
    ))
}

/// The parameters of `table` that `text` reads, directly or through others, in order.
fn read_names(text: &str, table: &Parameters) -> Vec<String> {
    let mut read: Vec<String> = Vec::new();
    let mut next = expression::names(text);
    while let Some(name) = next.pop() {
        if read.contains(&name) {
            continue;
        }
        if let Some(parameter) = table.iter().find(|p| p.name == name) {
            next.extend(expression::names(&parameter.expression.text));
            read.push(name);
        }
    }
    read
}

/// How `expression`, the one of parameter `own` when it is a row's, reads at `placement`.
fn reading(
    expression: &Expression,
    own: Option<&Parameter>,
    table: &Parameters,
    outer: &[Parameter],
    placement: &Placement,
    unit: Option<Unit>,
    units: Units,
) -> Reading {
    let mut overridden = table.clone();
    overridden.apply_overrides(&placement.overrides);
    let scope = overridden.scoped(outer);
    if let Some(parameter) = own {
        if let Some(set) = placement.overrides.get(&parameter.id) {
            let value = value_text(set, &scope, unit, units).unwrap_or_default();
            return Reading::Uses(if expression::is_literal(&set.text) {
                value
            } else {
                format!("{} = {value}", expression::spaced_units(&set.text))
            });
        }
    }
    let at = expression
        .evaluate(unit.unwrap_or(Unit::Count), &scope)
        .ok();
    let source = expression
        .evaluate(unit.unwrap_or(Unit::Count), &table.scoped(outer))
        .ok();
    if at == source {
        return Reading::Source;
    }
    let names = read_names(&expression.text, table)
        .into_iter()
        .filter(|name| {
            table
                .iter()
                .any(|p| p.name == *name && placement.overrides.contains_key(&p.id))
        })
        .collect();
    let value = value_text(expression, &scope, unit, units).unwrap_or_default();
    Reading::From(value, names)
}

/// The note of one placement whose value differs from the part's own.
fn differing(label: &str, reading: &Reading) -> Option<String> {
    match reading {
        Reading::Source => None,
        Reading::Uses(text) => Some(format!("{label} uses {text}")),
        Reading::From(value, names) if names.is_empty() => Some(format!("{label}: {value}")),
        Reading::From(value, names) => {
            Some(format!("{label}: {value}, from its {}", and_list(names)))
        }
    }
}

/// The notes under the Parameters row of `parameter` of `table` while edited in place.
///
/// They group `placements` by the value the parameter takes there, the edited one's first, then
/// in the order of `placements`. Empty without placements.
#[must_use]
pub fn row_notes(
    parameter: &Parameter,
    table: &Parameters,
    outer: &[Parameter],
    placements: &[Placement],
    unit: Option<Unit>,
    units: Units,
) -> Vec<String> {
    let readings: Vec<Reading> = placements
        .iter()
        .map(|placement| {
            reading(
                &parameter.expression,
                Some(parameter),
                table,
                outer,
                placement,
                unit,
                units,
            )
        })
        .collect();
    let mut own: Vec<&Placement> = placements
        .iter()
        .zip(&readings)
        .filter(|(_, reading)| **reading == Reading::Source)
        .map(|(placement, _)| placement)
        .collect();
    // The edited placement leads its group, the others keep their order.
    own.sort_by_key(|placement| !placement.edited);
    let source_value =
        value_text(&parameter.expression, &table.scoped(outer), unit, units).unwrap_or_default();
    let own_note = (!own.is_empty()).then(|| {
        if own.len() == placements.len() && own.len() > 1 {
            format!("All {} placements: {source_value}", own.len())
        } else {
            let names: Vec<String> = own.iter().map(|p| p.label()).collect();
            format!("{}: {source_value}", and_list(&names))
        }
    });
    let mut notes: Vec<(bool, String)> = Vec::new();
    let mut own_note = own_note.map(|note| (own.iter().any(|p| p.edited), note));
    for (placement, reading) in placements.iter().zip(&readings) {
        if *reading == Reading::Source {
            if let Some(note) = own_note.take() {
                notes.push(note);
            }
        } else if let Some(note) = differing(&placement.label(), reading) {
            notes.push((placement.edited, note));
        }
    }
    // The edited placement's line goes first, the others keep their order.
    notes.sort_by_key(|(edited, _)| !edited);
    notes.into_iter().map(|(_, note)| note).collect()
}

/// The note under a step dialog's number field reading `expression` in `unit`, while the part is
/// edited in place at `edited`: the value there in the words of [`row_notes`], `None` when it is
/// the part's own.
#[must_use]
pub fn field_note(
    expression: &Expression,
    unit: Unit,
    table: &Parameters,
    outer: &[Parameter],
    edited: &Placement,
    units: Units,
) -> Option<String> {
    let own = table.iter().find(|p| p.name == expression.text.trim());
    let unit = (unit != Unit::Count).then_some(unit);
    let reading = reading(expression, own, table, outer, edited, unit, units);
    differing(&edited.label(), &reading)
}
