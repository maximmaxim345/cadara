//! The units of a document in its title menu, its history and the debug driver.

use crate::parameters::ParamEdit;
use icara::menu_item;
use modeling_module::expression::{AngleUnit, Expression, LengthUnit, Parameter, Units};
use modeling_module::number::Unit;
use modeling_module::persistent_data::ParameterReads;
use uuid::Uuid;

/// The title menu's entries choosing the unit of lengths and of angles.
pub fn menu_items<M>(units: Units, set: impl Fn(Units) -> M) -> Vec<icara::MenuItem<M>> {
    let lengths = LengthUnit::ALL
        .into_iter()
        .map(|length| {
            menu_item(length.name(), Some(set(Units { length, ..units })))
                .checked(length == units.length)
        })
        .collect();
    let angles = AngleUnit::ALL
        .into_iter()
        .map(|angle| {
            menu_item(angle.name(), Some(set(Units { angle, ..units })))
                .checked(angle == units.angle)
        })
        .collect();
    vec![
        menu_item(format!("Length: {}", units.length.name()), None).submenu(lengths),
        menu_item(format!("Angle: {}", units.angle.name()), None).submenu(angles),
    ]
}

/// `units` with the one the debug driver calls `suffix`.
#[must_use]
pub fn named(units: Units, suffix: &str) -> Units {
    let length = LengthUnit::ALL.into_iter().find(|l| l.suffix() == suffix);
    let angle = match suffix {
        "deg" => Some(AngleUnit::Degree),
        "rad" => Some(AngleUnit::Radian),
        _ => None,
    };
    Units {
        length: length.unwrap_or(units.length),
        angle: angle.unwrap_or(units.angle),
    }
}

/// What setting `units` reads as in an Undo or Redo tip and in History.
#[must_use]
pub fn change_name(units: Units) -> String {
    let length = format!("length unit: {}", units.length.name());
    if units.angle == Units::default().angle {
        return length;
    }
    format!("{length}, angle unit: {}", units.angle.name())
}

/// A value in mm or degrees with its unit, as notes and labels read: "110\u{b0}", "5 mm".
#[must_use]
pub fn with_unit(units: Units, unit: Unit, value: f64) -> String {
    let text = crate::ui::numbers::value_text(units, unit, value);
    match (unit, units.angle) {
        (Unit::Degree, AngleUnit::Degree) => format!("{text}\u{b0}"),
        _ => format!("{text} {}", units.suffix(unit)),
    }
}

/// Keeps what the open parameter row `edit`, typed in the units `before`, means now that `reads` shows the document.
pub fn follow_edit(edit: &mut ParamEdit, before: Units, reads: &ParameterReads) {
    let untouched = edit.expression == edit.opened;
    let name = edit.original.as_ref();
    let stored = reads.scope().iter().find(|p| Some(&p.name) == name);
    if let Some(stored) = stored {
        edit.opened = reads.text(stored);
    }
    edit.expression = if untouched {
        edit.opened.clone()
    } else {
        reads.text(&Parameter {
            id: Uuid::nil(),
            name: name.unwrap_or(&edit.name).clone(),
            expression: Expression::new(edit.expression.trim(), before),
        })
    };
}
