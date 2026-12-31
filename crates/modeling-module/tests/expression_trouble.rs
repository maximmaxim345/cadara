//! Where a text without a value goes wrong.

use modeling_module::expression::{Expression, ExpressionError, Parameter, Trouble, Units, Values};
use modeling_module::number::Unit;

fn trouble(text: &str) -> Trouble {
    let parameters = [
        Parameter::new("width", "40 mm"),
        Parameter::new("tilt", "30 deg"),
        Parameter::new("round", "round + 1"),
        Parameter::new("broken", "missing * 2"),
    ];
    let expression = Expression::new(text, Units::default());
    let error = expression
        .evaluate(Unit::Millimeter, &parameters)
        .expect_err(text);
    expression.trouble(&error, &Values::new(&parameters))
}

fn unexpected(text: &str, at: usize) -> Trouble {
    let text = text.to_owned();
    Trouble::Unexpected { text, at }
}

#[test]
fn a_name_that_means_nothing_is_named_with_its_place() {
    let unknown = |name: &str, at, called| Trouble::Unknown {
        name: name.to_owned(),
        at,
        called,
    };
    assert_eq!(trouble("width * sin(tilt)"), unknown("sin", 9, true));
    assert_eq!(trouble("broad / 2"), unknown("broad", 1, false));
    // Characters are counted, not bytes.
    assert_eq!(trouble("(width) + länge"), unknown("länge", 11, false));
    assert_eq!(trouble("2 / 0 + x"), unknown("x", 9, false));
}

#[test]
fn a_sign_that_does_not_belong_is_named_with_its_place() {
    assert_eq!(trouble("width ^ 2"), unexpected("^", 7));
    assert_eq!(trouble("1.2.3 mm"), unexpected("1.2.3", 1));
    assert_eq!(trouble("2,5"), unexpected(",", 2));
    assert_eq!(trouble("2 * * 3"), unexpected("*", 5));
    assert_eq!(trouble("width 2"), unexpected("2", 7));
    assert_eq!(trouble("(width + 2"), Trouble::EndsEarly);
    assert_eq!(trouble("width +"), Trouble::EndsEarly);
    assert_eq!(trouble(""), Trouble::EndsEarly);
    assert_eq!(trouble("width + 1 mm mm"), unexpected("mm", 14));
}

#[test]
fn values_that_do_not_go_together_are_told_apart() {
    assert_eq!(trouble("width + tilt"), Trouble::Mixed { at: 9 });
    assert_eq!(
        trouble("2 * round"),
        Trouble::Parameter {
            name: "round".into(),
            at: 5,
            error: ExpressionError::Cycle("round".into()),
        }
    );
    assert_eq!(
        trouble("broken"),
        Trouble::Parameter {
            name: "broken".into(),
            at: 1,
            error: ExpressionError::UnknownName("missing".into()),
        }
    );
    assert_eq!(
        trouble("width / 0"),
        Trouble::Value(ExpressionError::DivisionByZero)
    );
    assert!(matches!(
        trouble("width * width"),
        Trouble::Value(ExpressionError::WrongKind(_))
    ));
}
