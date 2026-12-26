//! Fractions in typed numbers (`docs/specs/sketch.md` section 6).

use modeling_module::expression::{
    is_literal, spaced_units, AngleUnit, Expression, ExpressionError, LengthUnit, Parameter, Units,
};
use modeling_module::number::Unit;

const INCH: Units = Units {
    length: LengthUnit::Inch,
    angle: AngleUnit::Degree,
};

fn value(text: &str, units: Units) -> Result<f64, ExpressionError> {
    let parameters = [Parameter::new("w", "50.8 mm"), Parameter::new("n", "4")];
    Expression::new(text, units).evaluate(Unit::Millimeter, &parameters)
}

#[track_caller]
fn assert_mm(text: &str, mm: f64) {
    for units in [Units::default(), INCH] {
        let value = value(text, units).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert!((value - mm).abs() < 1e-9, "{text}: {value} instead of {mm}");
    }
}

#[test]
fn a_fraction_before_a_unit_is_that_part_of_the_unit() {
    assert_mm("1/2 in", 12.7);
    assert_mm("1/2in", 12.7);
    assert_mm("3/8 in", 9.525);
    assert_mm("1/2\"", 12.7);
    assert_mm("2\"", 50.8);
    assert_mm("1/2\u{201d}", 12.7);
    assert_mm("1/2\u{2033}", 12.7);
    assert_mm("10/2 mm", 5.0);
    assert_mm("1 / 2 cm", 5.0);
    assert_mm("-1/2 in", -12.7);
    assert_mm("(1/2) in", 12.7);
    assert_mm("(1/2 in)", 12.7);
}

#[test]
fn a_whole_number_and_a_fraction_are_one_number() {
    assert_mm("1 1/2 in", 38.1);
    assert_mm("1 1/2\"", 38.1);
    assert_mm("-1 1/2 in", -38.1);
    assert_mm("2 * 1 1/2 in", 76.2);
    assert_mm("w / 1 1/2", 50.8 / 1.5);
    assert_eq!(value("1 1/2", INCH), value("1.5", INCH));
    assert_eq!(value("1 1/2", Units::default()), Ok(1.5));
}

#[test]
fn fractions_calculate_with_other_values() {
    assert_mm("w + 1/2 in", 63.5);
    assert_mm("1/2 in + 1/4 in", 19.05);
    assert_mm("w - 1 1/4\"", 19.05);
    assert_mm("1/2 in * n", 50.8);
    assert_mm("1/2 in / 2", 6.35);
    assert_mm("(w + 1/2 in) / 2", 31.75);
}

#[test]
fn a_formula_that_worked_before_keeps_its_value() {
    // The unit binds to the last number wherever a length is divided.
    assert_mm("w * 1/2", 25.4);
    assert_mm("n * 10 mm / 2", 20.0);
    let count = |text: &str| {
        let parameters = [Parameter::new("w", "50.8 mm")];
        Expression::new(text, INCH).evaluate(Unit::Count, &parameters)
    };
    assert_eq!(count("w / 2 in"), Ok(1.0));
    assert_eq!(count("w / 1/2 in"), Ok(1.0));
    assert_eq!(count("w * 1/2 in"), Ok(1.0));
    assert_eq!(count("10 in / 5 in"), Ok(2.0));
    assert_eq!(count("1/2"), Ok(0.5));
}

#[test]
fn a_text_with_two_readings_is_refused() {
    for text in ["n / 2 in", "2 * 1/2 in", "3/4/2 in", "1/2 in / 3/4 in"] {
        assert_eq!(
            value(text, INCH),
            Err(ExpressionError::UnitInDivisor),
            "{text}"
        );
    }
    for text in [
        "1 3/2 in",
        "1.5 1/2 in",
        "1 1/2.5 in",
        "1 2",
        "w 1/2 in",
        "1/2 in mm",
        "\"",
        "1 1/0",
    ] {
        assert_eq!(value(text, INCH), Err(ExpressionError::Invalid), "{text}");
    }
    assert_eq!(value("1/0 in", INCH), Err(ExpressionError::DivisionByZero));
}

#[test]
fn a_fraction_typed_in_another_unit_is_written_with_its_own() {
    let parameters = [Parameter::new("w", "50.8 mm")];
    for (text, shown) in [
        ("1/2", "1/2 in"),
        ("1 1/2", "1 1/2 in"),
        ("w + 1/2", "w + 1/2 in"),
        ("w + 1/2 in", "w + 1/2 in"),
        ("-1/2", "(-1/2) in"),
    ] {
        let typed = Expression::new(text, INCH);
        let written = typed.text_in(Units::default(), Some(Unit::Millimeter), &parameters);
        assert_eq!(written, shown);
        assert_eq!(
            value(&written, Units::default()),
            value(text, INCH),
            "{text}"
        );
    }
}

#[test]
fn a_number_is_told_from_a_fraction_and_a_formula() {
    for text in ["2", "2\"", "-2 in"] {
        assert!(is_literal(text), "{text}");
    }
    for text in ["1/2", "1/2 in", "1 1/2\"", "w/2", "in"] {
        assert!(!is_literal(text), "{text}");
    }
    assert_eq!(spaced_units("1/2in"), "1/2 in");
}
