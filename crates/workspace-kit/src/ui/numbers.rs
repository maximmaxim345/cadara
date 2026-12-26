//! How numbers read in fields and labels, in the units of the data they belong to.

use modeling_module::expression::{AngleUnit, LengthUnit, Units};
use modeling_module::number::Unit;

/// A value with 2 decimals, trailing zeros trimmed.
#[must_use]
pub fn format_value(value: f64) -> String {
    format_decimals(value, 2)
}

/// A value with up to `decimals` decimals, trailing zeros trimmed.
#[must_use]
pub fn format_decimals(value: f64, decimals: u8) -> String {
    let scale = 10f64.powi(i32::from(decimals));
    let rounded = (value * scale).round() / scale;
    let text = format!("{rounded:.*}", usize::from(decimals));
    let text = if decimals == 0 {
        &text
    } else {
        text.trim_end_matches('0').trim_end_matches('.')
    };
    if text == "-0" { "0" } else { text }.to_string()
}

/// A value rounded to `digits` significant digits, trailing zeros trimmed, never in exponent notation.
#[must_use]
pub fn format_significant(value: f64, digits: u8) -> String {
    let mut decimals = digits.saturating_sub(1);
    let mut magnitude = value.abs();
    if magnitude.is_finite() && magnitude > 0.0 {
        while magnitude >= 10.0 && decimals > 0 {
            magnitude /= 10.0;
            decimals -= 1;
        }
        while magnitude < 1.0 && decimals < MAX_DECIMALS {
            magnitude *= 10.0;
            decimals += 1;
        }
    }
    format_decimals(value, decimals)
}

/// Decimals [`format_significant`] shows at most, below which a value reads 0.
const MAX_DECIMALS: u8 = 15;

/// Decimals a value in `units` shows, at least a hundredth of a millimeter or degree.
#[must_use]
pub const fn decimals(units: Units, unit: Unit) -> u8 {
    match (unit, units.length, units.angle) {
        (Unit::Millimeter, LengthUnit::Millimeter, _)
        | (Unit::Degree, _, AngleUnit::Degree)
        | (Unit::Turns | Unit::Percent, ..) => 2,
        (Unit::Millimeter, LengthUnit::Centimeter, _) => 3,
        (Unit::Millimeter, LengthUnit::Inch, _)
        | (Unit::Degree, _, AngleUnit::Radian)
        | (Unit::Factor, ..) => 4,
        (Unit::Millimeter, LengthUnit::Meter, _) => 5,
        (Unit::Count, ..) => 0,
    }
}

/// A value already in `units` as a field shows it.
#[must_use]
pub fn shown_text(units: Units, unit: Unit, shown: f64) -> String {
    format_decimals(shown, decimals(units, unit))
}

/// A stored value in mm or degrees as a field shows it in `units`.
#[must_use]
pub fn value_text(units: Units, unit: Unit, value: f64) -> String {
    shown_text(units, unit, value / units.factor(unit))
}

/// A size of `value` mm in `unit`: with 2 decimals in millimeters, else to 5 digits.
#[must_use]
pub fn size_text(unit: LengthUnit, value: f64) -> String {
    match unit {
        LengthUnit::Millimeter => format_value(value),
        unit => format_significant(value / unit.millimeters(), 5),
    }
}

/// Whether a key typing `text` starts typing a number: a digit, `.` or `-`.
#[must_use]
pub fn starts_number(text: &str) -> bool {
    let mut chars = text.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if c.is_ascii_digit() || c == '.' || c == '-')
}

/// The character a key press types into a formula, `None` for a named key or one held with more
/// than Shift.
#[must_use]
pub fn typed_character(
    key: &iced::keyboard::Key,
    modifiers: iced::keyboard::Modifiers,
) -> Option<String> {
    let iced::keyboard::Key::Character(text) = key else {
        return None;
    };
    let mut chars = text.chars();
    let one = matches!((chars.next(), chars.next()), (Some(c), None) if !c.is_control());
    if !one || crate::modifiers::primary_held(modifiers) || modifiers.alt() {
        None
    } else if modifiers.shift() {
        Some(text.to_uppercase())
    } else {
        Some(text.to_string())
    }
}

/// The formula in the `text` of a number field, without the `=` some start one with.
#[must_use]
pub fn formula_text(text: String) -> String {
    let formula = text.trim_start().strip_prefix('=').map(str::trim_start);
    formula.map(ToString::to_string).unwrap_or(text)
}

/// Whether Tab leaves a number, the one with the ring or the one typing goes to without a ring.
///
/// With the ring on another control digits already go to the next number.
#[must_use]
pub fn tab_leaves_number() -> bool {
    icara::focus::shown().is_none_or(|ring| ring.role == icara::focus::Role::Number)
}
