//! What a change set its numbers to, as its line in History reads them.

use crate::parameters::shown_unit;
use modeling_module::expression::{AngleUnit, Parameter, Units};
use modeling_module::number::Unit;
use workspace::NumbersSet;

/// Numbers a line names before it only counts the rest.
const NAMED: usize = 2;

/// `label` with the value it went to and the one it came `from`, like "Depth 8 to 12 mm", or
/// "Depth 8 mm" for a new number, `None` where it reads the same or a new one is 0.
#[must_use]
pub fn number_set(
    units: Units,
    unit: Unit,
    label: &str,
    from: Option<f64>,
    to: f64,
) -> Option<String> {
    let to = Shown::of(units, Some(unit), to);
    if from.is_none() && to.number == "0" {
        return None;
    }
    let values = to.reached(from.map(|from| Shown::of(units, Some(unit), from)))?;
    Some(format!("{label} {values}"))
}

/// A number as its field shows it, apart from its unit.
#[derive(PartialEq, Eq)]
struct Shown {
    number: String,
    unit: String,
}

impl Shown {
    /// `value`, stored in mm or degrees, in `unit`, a plain number while `None`.
    fn of(units: Units, unit: Option<Unit>, value: f64) -> Self {
        Self {
            number: unit.map_or_else(
                || crate::ui::numbers::format_value(value),
                |unit| crate::ui::numbers::value_text(units, unit, value),
            ),
            unit: match (unit, units.angle) {
                (None | Some(Unit::Count), _) => String::new(),
                (Some(Unit::Degree), AngleUnit::Degree) => AngleUnit::Degree.suffix().into(),
                (Some(unit), _) => format!(" {}", units.suffix(unit)),
            },
        }
    }

    /// This number with the one it came `from`, like "8 to 12 mm" or "0° to 24°", `None` where
    /// both read the same.
    fn reached(&self, from: Option<Self>) -> Option<String> {
        let to = format!("{}{}", self.number, self.unit);
        let Some(from) = from else {
            return Some(to);
        };
        // A degree sign belongs to its number, a unit in letters is said once.
        let said = from.unit == self.unit && from.unit.starts_with(' ');
        let unit = if said { "" } else { &from.unit };
        (from != *self).then(|| format!("{}{unit} to {to}", from.number))
    }
}

/// The first of `numbers` in one line with how many more there are, `None` for none.
#[must_use]
pub fn listed(numbers: &[String]) -> Option<String> {
    if numbers.is_empty() {
        return None;
    }
    let line = numbers[..numbers.len().min(NAMED)].join(", ");
    Some(match numbers.len().saturating_sub(NAMED) {
        0 => line,
        more => format!("{line} and {more} more"),
    })
}

/// The own parameters of a data and those it can read, at one point.
#[derive(Debug, Clone, Copy)]
pub struct Table<'a> {
    pub own: &'a [Parameter],
    pub scope: &'a [Parameter],
}

/// The one parameter whose expression differs `before` and `after` with its values, a new one with
/// its value alone. `uses` gives the units a parameter is read in.
#[must_use]
pub fn parameter_set(
    units: Units,
    before: Table<'_>,
    after: Table<'_>,
    uses: &dyn Fn(&str) -> Vec<Unit>,
) -> Option<NumbersSet> {
    let old = |parameter: &Parameter| before.own.iter().find(|p| p.id == parameter.id);
    let mut set = after
        .own
        .iter()
        .filter(|p| old(p).is_none_or(|old| old.expression != p.expression));
    let (Some(parameter), None) = (set.next(), set.next()) else {
        return None;
    };
    let uses = uses(&parameter.name);
    let value = |parameter: &Parameter, scope: &[Parameter]| {
        let unit = shown_unit(parameter, scope, &uses);
        let value = parameter
            .expression
            .evaluate(unit.unwrap_or(Unit::Count), scope)
            .ok()?;
        Some(Shown::of(units, unit, value))
    };
    let was = old(parameter);
    let from = was.and_then(|old| value(old, before.scope));
    Some(NumbersSet::Parameter {
        name: parameter.name.clone(),
        renamed: was.is_some_and(|old| old.name != parameter.name),
        values: value(parameter, after.scope)?.reached(from)?,
    })
}
