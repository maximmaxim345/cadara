//! The sizes new steps start with are round in the unit of the document (`docs/specs/steps.md`, Start sizes).

use modeling_module::expression::{LengthUnit, Units};
use modeling_module::inputs::NoProject;
use modeling_module::operation::pattern::fitted_linear;
use modeling_module::operation::sketch::Sketch;
use modeling_module::tool::sizes::{default_depth, default_radius, within_room, Rounding};

const IN: f64 = 25.4;

#[track_caller]
fn assert_same(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} is not {b}");
}

#[test]
fn only_documents_in_inches_round_in_inches() {
    for length in LengthUnit::ALL {
        let units = Units {
            length,
            ..Units::default()
        };
        let inches = length == LengthUnit::Inch;
        assert_eq!(Rounding::of(units) == Rounding::Inches, inches);
    }
}

#[test]
fn sizes_round_down_to_1_2_or_5_of_the_unit() {
    for (value, millimeters, inches) in [
        (60.0, 50.0, 2.0),
        (25.4, 20.0, 1.0),
        (12.7, 10.0, 0.5),
        (3.0, 2.0, 0.1),
        (0.3, 0.2, 0.01),
    ] {
        assert_same(Rounding::Millimeters.nice(value), millimeters);
        assert_same(Rounding::Inches.nice(value), inches * IN);
    }
}

#[test]
fn sizes_nothing_gives_a_scale_for_are_round_too() {
    let sketch = Sketch::default();
    assert_same(
        default_depth(&sketch, &NoProject, Rounding::Millimeters),
        10.0,
    );
    assert_same(
        default_depth(&sketch, &NoProject, Rounding::Inches),
        0.5 * IN,
    );
    assert_same(default_radius(&[], Rounding::Millimeters), 1.0);
    assert_same(default_radius(&[], Rounding::Inches), 0.05 * IN);
}

#[test]
fn a_size_larger_than_the_room_beside_its_edges_gets_a_round_one_that_leaves_some() {
    let within = |size, room| within_room(size, room, Rounding::Millimeters);
    assert_same(within(5.0, Some(2.0)), 1.0);
    assert_same(within(2.0, Some(2.0)), 1.0);
    assert_same(within(3.0, Some(4.0)), 3.0);
    assert_same(within(5.0, None), 5.0);
    assert_same(
        within_room(0.2 * IN, Some(0.08 * IN), Rounding::Inches),
        0.05 * IN,
    );
}

#[test]
fn a_fitted_pattern_spaces_its_copies_in_twentieths_of_an_inch() {
    let body = ([0.0; 3], [4.0 * IN, IN, IN]);
    let hole = ([0.2 * IN; 3], [0.43 * IN; 3]);
    let (_, spacing) = fitted_linear(body, hole, Some([0.0, 0.0, 1.0]), 3, Rounding::Inches);
    assert_same(spacing, 1.65 * IN);
    let (_, spacing) = fitted_linear(body, hole, Some([0.0, 0.0, 1.0]), 3, Rounding::Millimeters);
    assert_same(spacing, 42.0);
}
