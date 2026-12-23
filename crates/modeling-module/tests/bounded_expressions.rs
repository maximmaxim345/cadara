//! Parameters and expressions stay quick and within the call stack however the entries of a
//! project read each other (`docs/specs/saved-format.md` section 11).

use modeling_module::expression::{
    may_replace, parameter_value, Expression, ExpressionError, Parameter, Units, Values,
    MAX_NESTING, MAX_REPLACED_TEXT,
};
use modeling_module::number::Unit;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use module::DataSection;
use project::MAX_TEXT;

fn count(text: String) -> Result<f64, ExpressionError> {
    Expression::new(text, Units::default()).evaluate(Unit::Count, &[])
}

/// `count` parameters `a0`, `a1` and so on, each reading the next one as `text` writes it.
fn chain(count: usize, text: impl Fn(&str) -> String, last: &str) -> Vec<Parameter> {
    (1..count)
        .map(|i| Parameter::new(format!("a{}", i - 1), text(&format!("a{i}"))))
        .chain([Parameter::new(format!("a{}", count - 1), last)])
        .collect()
}

fn with(parameters: Vec<Parameter>) -> PersistentData {
    let mut data = PersistentData::default();
    for parameter in parameters {
        data.apply(ModelingTransaction::SetParameter(parameter));
    }
    data
}

fn text_of(data: &PersistentData) -> usize {
    data.parameters()
        .iter()
        .map(|p| p.expression.text.len())
        .sum()
}

#[test]
fn parameters_reading_the_next_one_twice_are_each_worked_out_once() {
    let parameters = chain(60, |next| format!("{next} + {next}"), "1");
    let value = parameter_value("a0", &parameters).map(|q| q.value);
    assert_eq!(value, Ok(2.0_f64.powi(59)));
}

#[test]
fn a_long_chain_of_parameters_has_its_value_and_a_long_circle_its_error() {
    let parameters = chain(50_000, str::to_string, "7");
    assert_eq!(parameter_value("a0", &parameters).map(|q| q.value), Ok(7.0));

    let circle = chain(50_000, str::to_string, "a0");
    let values = Values::new(&circle);
    for name in ["a0", "a25000", "a49999"] {
        let error = Err(ExpressionError::Cycle(name.into()));
        assert_eq!(values.value(name), error);
    }
}

#[test]
fn a_parameter_that_leads_into_a_circle_names_where_it_enters() {
    let parameters = [
        Parameter::new("into", "b"),
        Parameter::new("a", "b"),
        Parameter::new("b", "a"),
        Parameter::new("own_error", "1 / 0 + own_error"),
        Parameter::new("reads_it", "own_error"),
    ];
    for order in [
        ["into", "a", "b", "own_error", "reads_it"],
        ["reads_it", "b", "a", "into", "own_error"],
    ] {
        let values = Values::new(&parameters);
        for name in order {
            let expected = match name {
                "into" => ExpressionError::Cycle("b".into()),
                "a" | "b" => ExpressionError::Cycle(name.into()),
                _ => ExpressionError::DivisionByZero,
            };
            assert_eq!(values.value(name), Err(expected), "{name}");
        }
    }
}

#[test]
fn a_table_gives_the_same_values_and_errors_in_every_order() {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut roll = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state >> 33).expect("31 bits fit") % below
    };
    let operators = [" + ", " - ", " * ", " / ", " "];
    let (mut circles, mut values_found) = (0, 0);
    for case in 0..3_000 {
        let names = 2 + roll(7);
        let parameters: Vec<Parameter> = (0..names)
            .map(|i| {
                let mut text = String::new();
                for part in 0..=roll(3) {
                    if part > 0 {
                        let side_by_side = usize::from(roll(8) == 0);
                        text += operators[roll(4 + side_by_side)];
                    }
                    let unknown = usize::from(roll(6) == 0);
                    text += &match roll(8) {
                        0 => "0".to_string(),
                        1 => "2 mm".to_string(),
                        2 => "(3 + 1)".to_string(),
                        _ => format!("p{}", roll(names + unknown)),
                    };
                }
                Parameter::new(format!("p{i}"), text)
            })
            .collect();
        let shared = Values::new(&parameters);
        let first = roll(names);
        for i in 0..names {
            let name = format!("p{}", (first + i) % names);
            let alone = parameter_value(&name, &parameters);
            assert_eq!(
                shared.value(&name),
                alone,
                "case {case}: {name} in {parameters:?}"
            );
            circles += usize::from(matches!(alone, Err(ExpressionError::Cycle(_))));
            values_found += usize::from(alone.is_ok());
        }
    }
    assert!(circles > 1_000 && values_found > 1_000);
}

#[test]
fn parentheses_nest_up_to_a_limit_and_signs_have_none() {
    let nested = |depth: usize| count(format!("{}5{}", "(".repeat(depth), ")".repeat(depth)));
    assert_eq!(nested(MAX_NESTING), Ok(5.0));
    assert_eq!(nested(MAX_NESTING + 1), Err(ExpressionError::TooNested));
    assert_eq!(nested(100_000), Err(ExpressionError::TooNested));
    assert_eq!(count(format!("{}5", "-".repeat(100_001))), Ok(-5.0));
    assert_eq!(count(format!("{}5", "+-".repeat(50_000))), Ok(5.0));
}

#[test]
fn a_rename_or_delete_that_makes_the_text_too_long_leaves_the_part_as_it_was() {
    let (readers, uses) = (1_000, 50_000);
    let text = vec!["a"; uses / readers].join("+");
    let mut parameters = vec![Parameter::new("a", "1")];
    parameters.extend((0..readers).map(|i| Parameter::new(format!("b{i}"), text.clone())));
    let before = with(parameters);
    let long = "x".repeat(MAX_REPLACED_TEXT / uses);
    assert!(!before.may_replace_parameter("a", &long));
    let changes = [
        ModelingTransaction::RenameParameter {
            from: "a".into(),
            to: long.clone(),
        },
        ModelingTransaction::DeleteParameter {
            name: "a".into(),
            value: Some(long.clone()),
            settled: None,
        },
    ];
    for change in changes {
        let mut data = before.clone();
        data.apply(change);
        assert_eq!(data, before);
    }

    let fits = &long[..long.len() - 2];
    assert!(before.may_replace_parameter("a", fits));
    let mut data = before.clone();
    data.apply(ModelingTransaction::RenameParameter {
        from: "a".into(),
        to: fits.into(),
    });
    assert!(data.parameters().iter().any(|p| p.name == fits));
    assert!(text_of(&data) > MAX_REPLACED_TEXT / 2 && text_of(&data) <= MAX_REPLACED_TEXT);
}

#[test]
fn a_rename_that_makes_one_text_too_long_leaves_the_part_as_it_was() {
    let before = with(vec![
        Parameter::new("a", "1"),
        Parameter::new("b", vec!["a"; 1_000].join("+")),
    ]);
    // 999 signs between the uses.
    let fits = "x".repeat((MAX_TEXT - 999) / 1_000);
    for (name, renamed) in [(fits.clone() + "x", false), (fits, true)] {
        assert_eq!(before.may_replace_parameter("a", &name), renamed);
        let mut data = before.clone();
        data.apply(ModelingTransaction::RenameParameter {
            from: "a".into(),
            to: name,
        });
        assert_eq!(data != before, renamed);
    }
}

#[test]
fn a_document_already_past_the_text_limit_takes_a_rename_that_adds_nothing() {
    let long = "long_name + ".repeat(MAX_REPLACED_TEXT / 10) + "1";
    assert!(long.len() > MAX_REPLACED_TEXT);
    assert!(may_replace([long.as_str()], "long_name", "short"));
    assert!(may_replace([long.as_str()], "other", "anything"));
    assert!(!may_replace([long.as_str()], "long_name", "longer_name"));
}
