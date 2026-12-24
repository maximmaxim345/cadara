//! What a part edited in place says about its placements in the assembly around it.
//!
//! The notes under each Parameters row and under a step dialog's number field name the value a
//! parameter or a field takes at each placement where its overrides change it.

use crate::documents::and_list;
use modeling_module::expression::{self, Expression, Parameter, ParameterOverrides, Units};
use modeling_module::number::Unit;
use modeling_module::parameters::Parameters;
use modeling_module::persistent_data::ParameterReads;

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

/// How the placement setting parameter `own` of the part to `set` reads, `reads` being the part there.
fn uses(set: &Parameter, reads: &ParameterReads, units: Units) -> Reading {
    let value = value_text(
        &reads.with_unit(set).expression,
        reads.scope(),
        reads.unit(set),
        units,
    )
    .unwrap_or_default();
    Reading::Uses(if expression::is_literal(&set.expression.text) {
        value
    } else {
        format!("{} = {value}", expression::spaced_units(&reads.text(set)))
    })
}

/// The parameters `text` reads that `placement` overrides.
fn read_overridden(text: &str, table: &Parameters, placement: &Placement) -> Vec<String> {
    read_names(text, table)
        .into_iter()
        .filter(|name| {
            table
                .iter()
                .any(|p| p.name == *name && placement.overrides.contains_key(&p.id))
        })
        .collect()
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
/// in the order of `placements`. Empty without placements. `source` is how the part reads its
/// parameters, and each placement comes with how the part reads them with its overrides.
#[must_use]
pub fn row_notes(
    parameter: &Parameter,
    table: &Parameters,
    source: &ParameterReads,
    placements: &[(Placement, ParameterReads)],
    units: Units,
) -> Vec<String> {
    let value = |parameter: &Parameter, reads: &ParameterReads| {
        value_text(
            &reads.with_unit(parameter).expression,
            reads.scope(),
            reads.unit(parameter),
            units,
        )
        .unwrap_or_default()
    };
    let size = |reads: &ParameterReads| {
        let unit = reads.unit(parameter);
        let with_unit = reads.with_unit(parameter).expression;
        let value = with_unit.evaluate(unit.unwrap_or(Unit::Count), reads.scope());
        (value.ok(), unit)
    };
    let source_size = size(source);
    let readings: Vec<Reading> = placements
        .iter()
        .map(|(placement, reads)| {
            let set = placement.overrides.get(&parameter.id);
            if let Some(expression) = set.cloned() {
                let set = Parameter {
                    expression,
                    ..parameter.clone()
                };
                return uses(&set, reads, units);
            }
            if size(reads) == source_size {
                return Reading::Source;
            }
            Reading::From(
                value(parameter, reads),
                read_overridden(&parameter.expression.text, table, placement),
            )
        })
        .collect();
    let mut own: Vec<&Placement> = placements
        .iter()
        .zip(&readings)
        .filter(|(_, reading)| **reading == Reading::Source)
        .map(|((placement, _), _)| placement)
        .collect();
    // The edited placement leads its group, the others keep their order.
    own.sort_by_key(|placement| !placement.edited);
    let source_value = value(parameter, source);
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
    for ((placement, _), reading) in placements.iter().zip(&readings) {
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

/// The note under a step dialog's number field reading `expression` in `unit`, while the part is edited in place.
///
/// It is the value at the placement `edited` in the words of [`row_notes`], `None` when it is
/// the part's own. `reads` tells how the part reads its parameters with the overrides there.
#[must_use]
pub fn field_note(
    expression: &Expression,
    unit: Unit,
    table: &Parameters,
    outer: &[Parameter],
    edited: &Placement,
    reads: impl FnOnce() -> ParameterReads,
    units: Units,
) -> Option<String> {
    let own = table.iter().find(|p| p.name == expression.text.trim());
    if let Some((own, set)) = own.and_then(|p| Some((p, edited.overrides.get(&p.id)?))) {
        let set = Parameter {
            expression: set.clone(),
            ..own.clone()
        };
        return differing(&edited.label(), &uses(&set, &reads(), units));
    }
    let mut overridden = table.clone();
    overridden.apply_overrides(&edited.overrides);
    let scope = overridden.scoped(outer);
    if expression.evaluate(unit, &scope).ok()
        == expression.evaluate(unit, &table.scoped(outer)).ok()
    {
        return None;
    }
    let shown_in = (unit != Unit::Count).then_some(unit);
    let value = value_text(expression, &scope, shown_in, units).unwrap_or_default();
    let names = read_overridden(&expression.text, table, edited);
    differing(&edited.label(), &Reading::From(value, names))
}
