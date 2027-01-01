// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::expression::{
    self, AngleUnit, Expression, ExpressionError, LengthUnit, Parameter, Units,
};
use modeling_module::number::{Input, Number, Unit};
use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use module::DataSection;
use uuid::Uuid;

mod common;
use common::{add, cube};

const EXTRUDE: u128 = 2;

fn height(pd: &PersistentData) -> f64 {
    pd.shape()
        .mesh()
        .unwrap()
        .vertices()
        .iter()
        .map(occara::geom::Point::z)
        .fold(f64::NEG_INFINITY, f64::max)
}

fn with_depth(pd: &mut PersistentData, text: &str) {
    pd.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(EXTRUDE),
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    });
}

#[test]
fn negating_an_expression_twice_gives_back_its_text() {
    let parameters = [Parameter::new("depth", "5 mm")];
    for text in ["depth", "-depth", "-(depth) + (1)"] {
        let expression = Expression::new(text, Units::default());
        let negated = expression.negated();
        assert_eq!(
            negated.evaluate(Unit::Millimeter, &parameters),
            expression
                .evaluate(Unit::Millimeter, &parameters)
                .map(|v| -v)
        );
        assert_eq!(negated.negated(), expression);
    }
}

#[test]
fn a_value_of_the_wrong_kind_is_refused_in_the_words_of_its_field() {
    assert!(Number::Opacity.accepts(0.0));
    assert!(!Number::Share.accepts(0.0));
    for (text, unit, refusal) in [
        ("2 deg", Unit::Millimeter, "This is not a length."),
        ("2 mm", Unit::Degree, "This is not an angle."),
        ("2 mm", Unit::Count, "This is not a count."),
        (
            "2 mm",
            Unit::Percent,
            "Enter a percentage without units, like 50.",
        ),
        ("2 mm", Unit::Turns, "This is not a number of turns."),
        ("2 mm", Unit::Factor, "This is not a factor."),
    ] {
        let read = Expression::new(text, Units::default()).evaluate(unit, &[]);
        assert_eq!(read.unwrap_err().to_string(), refusal);
    }
}

#[test]
fn expressions_read_units_parameters_and_the_typed_default_unit() {
    let parameters = [Parameter::new("width", "40 mm"), Parameter::new("n", "4")];
    let eval = |text: &str, unit, units| Expression::new(text, units).evaluate(unit, &parameters);
    let mm = Units::default();
    let inch = Units {
        length: LengthUnit::Inch,
        angle: AngleUnit::Radian,
    };
    assert_eq!(eval("(width - 1 cm) / n", Unit::Millimeter, mm), Ok(7.5));
    assert_eq!(eval("2", Unit::Millimeter, inch), Ok(50.8));
    assert_eq!(eval("1 + 2 mm", Unit::Millimeter, inch), Ok(27.4));
    assert_eq!(eval("n * 2", Unit::Count, inch), Ok(8.0));
    assert_eq!(eval("90 deg / 2", Unit::Degree, inch), Ok(45.0));
    assert_eq!(eval("1e3 + 2.5E-1", Unit::Count, mm), Ok(1000.25));
    assert_eq!(
        eval("width * width", Unit::Millimeter, mm),
        Err(ExpressionError::WrongKind("a length"))
    );
    assert_eq!(
        eval("n / 2 mm", Unit::Millimeter, mm),
        Err(ExpressionError::UnitInDivisor)
    );
    assert_eq!(
        eval("depth", Unit::Millimeter, mm),
        Err(ExpressionError::UnknownName("depth".into()))
    );
}

#[test]
fn changing_a_parameter_rebuilds_the_extrude_using_it() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "depth", "3",
    )));
    with_depth(&mut pd, "depth * 2");
    assert!((height(&pd) - 6.0).abs() < 1e-6);

    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "depth", "4",
    )));
    assert!((height(&pd) - 8.0).abs() < 1e-6);
}

#[test]
fn parameter_uses_follow_parameters_and_skip_inputs_the_step_lost() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    pd.apply(ModelingTransaction::SetParameter(Parameter::new("a", "3")));
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "b", "a * 2",
    )));
    with_depth(&mut pd, "b");
    assert_eq!(pd.parameter_uses("a", None), vec![Uuid::from_u128(EXTRUDE)]);

    pd.apply(ModelingTransaction::DeleteParameter {
        name: "a".into(),
        value: None,
        settled: None,
    });
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(EXTRUDE),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::ThroughAll)),
    });
    assert!(pd.parameter_uses("b", None).is_empty());
    assert!(pd.resolve(&pd.steps()[1], &[]).is_ok());
}

#[test]
fn spacing_units_spaces_only_units_written_against_a_number() {
    assert_eq!(
        expression::spaced_units("18mm + 2*h_mm - 3 in"),
        "18 mm + 2*h_mm - 3 in"
    );
    assert_eq!(expression::spaced_units("2e3deg"), "2e3 deg");
}

#[test]
fn renaming_a_parameter_replaces_whole_names_only() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    for name in ["w", "ww", "w_2"] {
        pd.apply(ModelingTransaction::SetParameter(Parameter::new(name, "1")));
    }
    with_depth(&mut pd, "w + ww * w_2 + 2e1 - (w)");
    pd.apply(ModelingTransaction::RenameParameter {
        from: "w".into(),
        to: "width".into(),
    });
    let step = &pd.steps()[1];
    assert_eq!(
        step.expressions[0].1.text,
        "width + ww * w_2 + 2e1 - (width)"
    );
}

#[test]
fn a_name_that_is_gone_tells_so_and_stays_while_other_names_change() {
    let gone = |name: &str| Err(ExpressionError::Gone(name.into()));
    let parameters = [Parameter::new("w", "1"), Parameter::new("h", "2")];
    let eval = |text: &str| {
        Expression::new(text, Units::default()).evaluate(Unit::Millimeter, &parameters)
    };
    assert_eq!(eval("w?"), gone("w"));
    assert_eq!(eval("h + w? * 2"), gone("w"));
    assert_eq!(
        eval("w?").unwrap_err().to_string(),
        "The parameter w is gone. Type a value or another parameter."
    );
    for text in ["w ?", "?", "w??", "2?", "mm?"] {
        assert_eq!(eval(text), Err(ExpressionError::Invalid), "{text}");
    }
    assert_eq!(expression::names("h + w? * h"), ["h"]);

    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    for parameter in parameters {
        pd.apply(ModelingTransaction::SetParameter(parameter));
    }
    with_depth(&mut pd, "w? + w + h");
    for (from, to) in [("w", "width"), ("h", "height")] {
        pd.apply(ModelingTransaction::RenameParameter {
            from: from.into(),
            to: to.into(),
        });
    }
    let text = |pd: &PersistentData| pd.steps()[1].expressions[0].1.text.clone();
    assert_eq!(text(&pd), "w? + width + height");
    pd.apply(ModelingTransaction::DeleteParameter {
        name: "height".into(),
        value: Some("(2)".into()),
        settled: None,
    });
    assert_eq!(text(&pd), "w? + width + (2)");
}

#[test]
fn renaming_a_local_parameter_cannot_turn_its_new_value_into_a_cycle() {
    use modeling_module::tool::parameters::{value_refusal, TypedRow, ValueRefusal};

    let mut pd = PersistentData::default();
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "gap", "4 mm",
    )));
    let outer = [Parameter::new("gap", "10 mm")];
    let reads = pd.parameter_reads(&outer, None);
    let refusal = |expression| {
        let row = TypedRow {
            original: Some("gap"),
            name: "depth",
            expression,
            units: Units::default(),
        };
        value_refusal(pd.parameters(), &outer, row, &reads)
    };
    assert_eq!(
        refusal("gap * 2"),
        Some(ValueRefusal::Fails(ExpressionError::Cycle("depth".into())))
    );
    assert_eq!(refusal("8 mm"), None);
}

#[test]
fn a_parameter_cycle_fails_the_step_using_it() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    pd.apply(ModelingTransaction::SetParameter(Parameter::new("a", "b")));
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "b", "a + 1",
    )));
    with_depth(&mut pd, "a");
    let built = pd.build();
    assert_eq!(built.errors.len(), 1);
    assert_eq!(built.errors[0].step, Uuid::from_u128(EXTRUDE));
    assert!(built.errors[0]
        .error
        .to_string()
        .contains("depends on itself"));
}

#[test]
fn deleting_a_used_parameter_keeps_its_value_where_it_was_used() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "d",
        "0.1 mm + 0.2 mm",
    )));
    with_depth(&mut pd, "d + 1");
    let value = modeling_module::expression::parameter_literal("d", pd.parameters());
    assert_eq!(value.as_deref(), Some("(0.3 mm)"));
    pd.apply(ModelingTransaction::DeleteParameter {
        name: "d".into(),
        value,
        settled: None,
    });
    assert!(pd.steps().iter().all(|s| s.expressions.is_empty()));
    assert!(pd.build().errors.is_empty());
    assert!((height(&pd) - 1.3).abs() < 1e-6);
}

#[test]
fn deleting_an_area_keeps_the_length_reading_it() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "area",
        "10 mm * 5 mm",
    )));
    with_depth(&mut pd, "area / 5 mm");
    let tool = modeling_module::tool::parameters::ParameterTool::new(&pd, &[], None);
    for write in tool.delete("area").unwrap() {
        if let module::tool::Write::Persistent(change) = write {
            pd.apply(change);
        }
    }
    assert!(pd.parameters().is_empty());
    assert!(pd.build().errors.is_empty());
    assert!((height(&pd) - 10.0).abs() < 1e-6);
}

#[test]
fn a_replacement_keeps_negative_and_mixed_unit_powers() {
    for formula in ["1 / (2 mm)", "3 deg / 2 mm", "2 mm * 4 deg", "1 / (2 deg)"] {
        let table = [Parameter::new("q", formula)];
        let literal = expression::parameter_literal("q", &table).unwrap();
        let replacement = [Parameter::new("q", literal)];
        assert_eq!(
            expression::parameter_value("q", &replacement).unwrap(),
            expression::parameter_value("q", &table).unwrap()
        );
    }
}

#[test]
fn a_replacement_too_long_for_a_deletion_is_refused() {
    let mut pd = PersistentData::default();
    let formula = format!("1{}", " / (1 mm)".repeat(128));
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "q", formula,
    )));
    assert!(expression::parameter_value("q", pd.parameters()).is_ok());
    let tool = modeling_module::tool::parameters::ParameterTool::new(&pd, &[], None);
    assert!(tool.stand_in("q").is_err());
}

#[test]
fn writing_out_units_keeps_the_value_of_plain_numbers() {
    let parameters = [Parameter::new("w", "40 mm")];
    let inch = Units {
        length: LengthUnit::Inch,
        angle: AngleUnit::Radian,
    };
    for (text, unit, explicit) in [
        ("w / 2 + 1", Unit::Millimeter, "w / 2 + 1 in"),
        ("2 * 3 + w", Unit::Millimeter, "(2 * 3) in + w"),
        ("-1 + w", Unit::Millimeter, "(-1) in + w"),
        ("w / (1 + w)", Unit::Millimeter, "(w / (1 in + w)) in"),
        ("(1 + 2)", Unit::Degree, "(1 + 2) rad"),
        ("3", Unit::Count, "3"),
    ] {
        let typed = Expression::new(text, inch);
        let written = typed.text_in(Units::default(), Some(unit), &parameters);
        assert_eq!(written, explicit);
        assert_eq!(
            Expression::new(written, Units::default()).evaluate(unit, &parameters),
            typed.evaluate(unit, &parameters)
        );
    }
}

const SKETCH: u128 = 1;

fn point(n: u128, x: f64, y: f64, fixed: bool) -> (Uuid, SketchPoint) {
    (
        Uuid::from_u128(n),
        SketchPoint {
            pos: Point2D::new(x, y),
            fixed,
        },
    )
}

/// A document with one sketch whose dimension 100 is typed as `text`.
fn dimensioned(sketch: Sketch, text: &str, parameters: &[(&str, &str)]) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    for (name, value) in parameters {
        pd.apply(ModelingTransaction::SetParameter(Parameter::new(
            *name, *value,
        )));
    }
    pd.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(SKETCH),
        input: Input::Dimension(Uuid::from_u128(100)),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    });
    pd
}

fn walked(pd: &PersistentData) -> Sketch {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
        .sketches
        .into_iter()
        .find(|(id, _)| *id == Uuid::from_u128(SKETCH))
        .map(|(_, sketch)| sketch)
        .unwrap()
}

#[test]
fn a_diameter_expression_sizes_the_circle_on_every_parameter_change() {
    let sketch = Sketch {
        points: vec![point(1, 0.0, 0.0, true)],
        entities: vec![(
            Uuid::from_u128(10),
            SketchEntity::Circle {
                center: Uuid::from_u128(1),
                radius: 1.0,
            },
        )],
        constraints: vec![(
            Uuid::from_u128(100),
            SketchConstraint::Radius {
                entity: Uuid::from_u128(10),
                value: 1.0,
            },
        )],
        ..Sketch::default()
    };
    let radius = |sketch: &Sketch| match sketch.entities[0].1 {
        SketchEntity::Circle { radius, .. } => radius,
        _ => unreachable!("the sketch holds one circle"),
    };
    let mut pd = dimensioned(sketch.clone(), "d", &[("d", "10")]);
    assert!((radius(&walked(&pd)) - 5.0).abs() < 1e-6);

    pd.apply(ModelingTransaction::SetParameter(Parameter::new("d", "20")));
    assert!((radius(&walked(&pd)) - 10.0).abs() < 1e-6);
    assert_eq!(pd.steps()[0].operation, ModelingOperation::Sketch(sketch));
}

#[test]
fn a_parameter_cannot_give_a_tangent_circle_a_negative_radius() {
    use modeling_module::step_error::SketchError;

    let id = Uuid::from_u128;
    let circle = |center, radius| SketchEntity::Circle {
        center: id(center),
        radius,
    };
    let sketch = Sketch {
        points: vec![point(1, 0.0, 0.0, true), point(2, 7.0, 0.0, true)],
        entities: vec![(id(10), circle(1, 5.0)), (id(11), circle(2, 2.0))],
        constraints: vec![
            (
                id(100),
                SketchConstraint::Radius {
                    entity: id(10),
                    value: 5.0,
                },
            ),
            (
                id(101),
                SketchConstraint::Tangent {
                    a: id(10),
                    b: id(11),
                    internal: false,
                },
            ),
            (
                id(102),
                SketchConstraint::Radius {
                    entity: id(11),
                    value: 2.0,
                },
            ),
        ],
        driven: vec![id(102)],
        ..Sketch::default()
    };
    let mut pd = dimensioned(sketch.clone(), "d", &[("d", "10")]);
    assert_eq!(walked(&pd).entities, sketch.entities);

    pd.apply(ModelingTransaction::SetParameter(Parameter::new("d", "20")));
    let built = pd.build();
    assert_eq!(built.errors.len(), 1);
    assert_eq!(built.errors[0].step, id(SKETCH));
    assert_eq!(built.errors[0].error, SketchError::Unsolved.into());
    let failed = &built.sketches[0].1;
    assert_eq!(failed.entities, sketch.entities);
    assert_eq!(
        sketch.constraints[2].1.measured(failed),
        Some(sketch.constraints[2].1.clone())
    );

    // Deleting the parameter with its value keeps the error.
    let mut without = pd.clone();
    let delete = ModelingTransaction::DeleteParameter {
        name: "d".into(),
        value: Some("20".into()),
        settled: None,
    };
    for recorded in pd.settled(vec![delete]) {
        without.apply(recorded);
    }
    assert_eq!(without.build().errors, built.errors);

    // At 14 mm the second circle would shrink to a point.
    pd.apply(ModelingTransaction::SetParameter(Parameter::new("d", "14")));
    assert_eq!(pd.build().errors, built.errors);

    pd.apply(ModelingTransaction::SetParameter(Parameter::new("d", "10")));
    assert_eq!(walked(&pd).entities, sketch.entities);
}

#[test]
fn a_sketch_with_a_circle_lost_before_still_follows_its_parameters() {
    let id = Uuid::from_u128;
    let circle = |center, radius| SketchEntity::Circle {
        center: id(center),
        radius,
    };
    let sketch = Sketch {
        points: vec![point(1, 0.0, 0.0, true), point(2, 7.0, 0.0, true)],
        entities: vec![(id(10), circle(1, 10.0)), (id(11), circle(2, -3.0))],
        constraints: vec![
            (
                id(100),
                SketchConstraint::Radius {
                    entity: id(10),
                    value: 10.0,
                },
            ),
            (
                id(101),
                SketchConstraint::Tangent {
                    a: id(10),
                    b: id(11),
                    internal: false,
                },
            ),
        ],
        ..Sketch::default()
    };
    let pd = dimensioned(sketch, "d", &[("d", "24")]);
    let SketchEntity::Circle { radius, .. } = walked(&pd).entities[0].1 else {
        panic!("the first curve is a circle");
    };
    assert!((radius - 12.0).abs() < 1e-9, "{radius}");
}

#[test]
fn a_sketch_whose_expression_fails_is_still_walked_with_the_stored_value() {
    let sketch = Sketch {
        points: vec![point(1, 0.0, 0.0, true)],
        entities: vec![(
            Uuid::from_u128(10),
            SketchEntity::Circle {
                center: Uuid::from_u128(1),
                radius: 1.0,
            },
        )],
        constraints: vec![(
            Uuid::from_u128(100),
            SketchConstraint::Radius {
                entity: Uuid::from_u128(10),
                value: 1.0,
            },
        )],
        ..Sketch::default()
    };
    let pd = dimensioned(sketch.clone(), "missing", &[]);
    let built = pd.build();
    assert_eq!(built.errors.len(), 1);
    assert_eq!(built.errors[0].step, Uuid::from_u128(SKETCH));
    assert!(built.errors[0].error.to_string().contains("missing"));
    assert!(built.sketches.contains(&(Uuid::from_u128(SKETCH), sketch)));
}

#[test]
fn an_angle_expression_keeps_the_direction_of_the_angle() {
    let sketch = Sketch {
        points: vec![
            point(1, 0.0, 0.0, true),
            point(2, 1.0, 0.0, true),
            point(3, 1.0, -0.5, false),
        ],
        entities: vec![
            (
                Uuid::from_u128(10),
                SketchEntity::Line {
                    start: Uuid::from_u128(1),
                    end: Uuid::from_u128(2),
                },
            ),
            (
                Uuid::from_u128(11),
                SketchEntity::Line {
                    start: Uuid::from_u128(1),
                    end: Uuid::from_u128(3),
                },
            ),
        ],
        constraints: vec![(
            Uuid::from_u128(100),
            SketchConstraint::Angle {
                a: Uuid::from_u128(10),
                b: Uuid::from_u128(11),
                radians: -0.5,
                reversed: false,
            },
        )],
        ..Sketch::default()
    };
    let pd = dimensioned(sketch, "a", &[("a", "45 deg")]);
    let walked = walked(&pd);
    assert_eq!(
        walked.constraints[0].1,
        SketchConstraint::Angle {
            a: Uuid::from_u128(10),
            b: Uuid::from_u128(11),
            radians: -45f64.to_radians(),
            reversed: false,
        }
    );
}

#[test]
fn a_dimension_value_the_sketch_cannot_reach_fails_the_sketch() {
    let sketch = Sketch {
        points: vec![
            point(1, 0.0, 0.0, true),
            point(2, 1.0, 0.0, true),
            point(3, 1.0, 0.1, false),
        ],
        constraints: vec![
            (
                Uuid::from_u128(100),
                SketchConstraint::Distance {
                    a: Uuid::from_u128(1),
                    b: Uuid::from_u128(3),
                    value: 1.0,
                    axis: DistanceAxis::Aligned,
                },
            ),
            (
                Uuid::from_u128(101),
                SketchConstraint::Distance {
                    a: Uuid::from_u128(2),
                    b: Uuid::from_u128(3),
                    value: 0.1,
                    axis: DistanceAxis::Aligned,
                },
            ),
        ],
        ..Sketch::default()
    };
    let pd = dimensioned(sketch, "2 * l", &[("l", "3")]);
    let built = pd.build();
    assert_eq!(built.errors.len(), 1);
    assert_eq!(built.errors[0].step, Uuid::from_u128(SKETCH));
}

#[test]
fn a_parameter_resizes_a_tangent_chain_and_its_lines_follow() {
    let line = |id, start, end| {
        (
            Uuid::from_u128(id),
            SketchEntity::Line {
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            },
        )
    };
    let tangent = |a, b| SketchConstraint::Tangent {
        a: Uuid::from_u128(a),
        b: Uuid::from_u128(b),
        internal: false,
    };
    let (sin, cos) = 2.5_f64.sin_cos();
    let end = (7.0f64.mul_add(sin, 6.0), 7.0f64.mul_add(-cos, 7.0));
    let far = (3.0f64.mul_add(cos, end.0), 3.0f64.mul_add(sin, end.1));
    let sketch = Sketch {
        points: vec![
            point(1, 0.0, 0.0, true),
            point(2, 6.0, 0.0, false),
            point(3, 6.0, 7.0, false),
            point(4, end.0, end.1, false),
            point(5, far.0, far.1, false),
        ],
        entities: vec![
            line(11, 1, 2),
            (
                Uuid::from_u128(12),
                SketchEntity::Arc {
                    center: Uuid::from_u128(3),
                    start: Uuid::from_u128(2),
                    end: Uuid::from_u128(4),
                },
            ),
            line(13, 4, 5),
        ],
        constraints: vec![
            (
                Uuid::from_u128(21),
                SketchConstraint::Horizontal {
                    line: Uuid::from_u128(11),
                },
            ),
            (Uuid::from_u128(22), tangent(11, 12)),
            (Uuid::from_u128(23), tangent(13, 12)),
            (
                Uuid::from_u128(100),
                SketchConstraint::Radius {
                    entity: Uuid::from_u128(12),
                    value: 7.0,
                },
            ),
        ],
        ..Sketch::default()
    };
    let walked = walked(&dimensioned(sketch.clone(), "r", &[("r", "40")]));
    let offset = |sketch: &Sketch, a: u128, b: u128| {
        let at = |id| {
            let id = Uuid::from_u128(id);
            sketch.points.iter().find(|(i, _)| *i == id).unwrap().1.pos
        };
        (at(b).x - at(a).x, at(b).y - at(a).y)
    };
    for (a, b) in [(1, 2), (4, 5)] {
        let (before, after) = (offset(&sketch, a, b), offset(&walked, a, b));
        let turn = before
            .0
            .mul_add(after.1, -before.1 * after.0)
            .atan2(before.0.mul_add(after.0, before.1 * after.1));
        assert!(
            turn.abs() < std::f64::consts::FRAC_PI_4,
            "the line from {a} to {b} turned {turn}"
        );
    }
}

#[test]
fn a_parameter_keeps_its_id_through_new_values_and_renames() {
    let mut pd = PersistentData::default();
    let length = Parameter::new("length", "60 mm");
    pd.apply(ModelingTransaction::SetParameter(length.clone()));
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "length", "80 mm",
    )));
    pd.apply(ModelingTransaction::RenameParameter {
        from: "length".into(),
        to: "span".into(),
    });
    let parameter = &pd.parameters()[0];
    assert_eq!(
        (
            parameter.id,
            parameter.name.as_str(),
            parameter.expression.text.as_str()
        ),
        (length.id, "span", "80 mm")
    );
}

#[test]
fn a_parameter_saved_without_an_id_loads_with_the_same_id_and_saves_without_one() {
    let saved = r#"{"name":"length","expression":{"text":"60 mm","units":{"length":"Millimeter","angle":"Degree"}}}"#;
    let first: Parameter = serde_json::from_str(saved).expect("a 0.1 parameter loads");
    let second: Parameter = serde_json::from_str(saved).expect("a 0.1 parameter loads");
    assert_eq!(
        (
            first.id == second.id,
            serde_json::to_string(&first).expect("it saves")
        ),
        (true, saved.to_string())
    );
}

#[test]
fn a_new_parameter_under_a_renamed_ones_old_name_takes_another_id_on_every_replay() {
    let loaded = |name: &str| -> Parameter {
        serde_json::from_str(&format!(
            r#"{{"name":"{name}","expression":{{"text":"1 mm","units":{{"length":"Millimeter","angle":"Degree"}}}}}}"#
        ))
        .expect("a 0.1 parameter loads")
    };
    let replay = || {
        let mut pd = PersistentData::default();
        pd.apply(ModelingTransaction::SetParameter(loaded("a")));
        pd.apply(ModelingTransaction::RenameParameter {
            from: "a".into(),
            to: "b".into(),
        });
        pd.apply(ModelingTransaction::SetParameter(loaded("a")));
        pd.parameters().iter().map(|p| p.id).collect::<Vec<_>>()
    };
    let ids = replay();
    assert_eq!((ids.len(), ids[0] != ids[1], replay()), (2, true, ids));
}

#[test]
fn a_text_names_a_unit_only_with_one_in_it() {
    for text in ["80 mm", "80mm", "45\u{b0}", "2 * 3 in", "width + 1 cm"] {
        assert!(expression::names_unit(text), "{text}");
    }
    for text in ["80", "width * 2", "mm_wide", "80 +", ""] {
        assert!(!expression::names_unit(text), "{text}");
    }
}

#[test]
fn the_next_name_of_a_parameter_counts_on_and_is_a_name_an_expression_reads() {
    let cases = [
        ("width", "width_2"),
        ("width_2", "width_3"),
        ("width_9", "width_10"),
        ("plate_width", "plate_width_2"),
        // A digit without the `_` belongs to the word.
        ("d1", "d1_2"),
        ("d_007", "d_007_2"),
        ("_2", "_3"),
        ("_", "__2"),
        ("h\u{f6}he", "h\u{f6}he_2"),
        ("w_18446744073709551614", "w_18446744073709551615"),
        ("w_18446744073709551615", "w_18446744073709551615_2"),
    ];
    for (name, next) in cases {
        assert_eq!(expression::next_name(name), next);
    }
    // What a unit or a function of other CAD programs would become.
    let words = ["mm", "cm", "m", "in", "deg", "rad", "sqrt", "sin", "pi"];
    for name in cases.into_iter().map(|(name, _)| name).chain(words) {
        let next = expression::next_name(name);
        assert!(expression::valid_name(&next), "{next}");
        assert!(!expression::is_unit(&next), "{next}");
        let text = format!("{next}*2");
        assert_eq!(expression::names(&text), std::slice::from_ref(&next));
        let parameters = [Parameter::new(&next, "7 mm")];
        let twice =
            Expression::new(&text, Units::default()).evaluate(Unit::Millimeter, &parameters);
        assert_eq!(twice, Ok(14.0), "{next}");
    }
}
