//! What is wrong with an expression a command gave, said for a caller that sees no field: which
//! name or sign, where it stands and what an expression takes.

use design_commands::quoted;
use modeling_module::expression::{Expression, ExpressionError, Parameter, Trouble, Values};
use modeling_module::number::Unit;
use texts::untranslated;

/// How many parameters a refusal names.
const NAMED: usize = 12;

/// Why `expression` has no value for a field of `unit`, `None` for a parameter, which takes any.
///
/// `parameters` are the ones the expression reads, `offered` those of them it may name.
pub fn refusal(
    expression: &Expression,
    unit: Option<Unit>,
    parameters: &[Parameter],
    offered: &[Parameter],
    error: &ExpressionError,
) -> String {
    let trouble = expression.trouble(error, &Values::new(parameters));
    let at = |at: usize| format!("{} {at}", untranslated("at character"));
    let says = match &trouble {
        Trouble::EndsEarly => untranslated(
            "The expression ends too early. A value or a closing parenthesis is missing.",
        )
        .to_owned(),
        Trouble::Unexpected { text, at: i } => format!(
            "{} {} {}",
            quoted(text),
            at(*i),
            untranslated("cannot be read there."),
        ),
        Trouble::Mixed { at: i } => format!(
            "{} {} {}",
            untranslated("The value"),
            at(*i),
            untranslated("is not of the same kind as the one before it. Only lengths add to lengths and angles to angles."),
        ),
        Trouble::Unknown { name, at: i, called } => format!(
            "{} {} {}",
            quoted(name),
            at(*i),
            if *called {
                untranslated("is no function, expressions have none. Work the value out and give the number.")
            } else {
                untranslated("is no parameter and no unit.")
            },
        ),
        Trouble::Parameter { name, at: i, error } => format!(
            "{} {} {}",
            quoted(name),
            at(*i),
            if matches!(error, ExpressionError::Cycle(_)) {
                untranslated("depends on itself. A parameter cannot use its own value, also not through others.")
            } else {
                untranslated("has no value itself. Fix that parameter first.")
            },
        ),
        Trouble::Value(error) => whole(unit, error).to_owned(),
    };
    if matches!(
        trouble,
        Trouble::Parameter { .. } | Trouble::Value(_) | Trouble::Mixed { .. }
    ) {
        return says;
    }
    format!("{says} {}{}", untranslated("An expression takes numbers, fractions, parentheses, + - * /, the units mm, cm, m, in, deg and rad, and names of parameters."), names(offered))
}

/// What is wrong with an expression that reads as a whole.
const fn whole(unit: Option<Unit>, error: &ExpressionError) -> &'static str {
    match error {
        ExpressionError::DivisionByZero => untranslated("The expression divides by zero."),
        ExpressionError::UnitInDivisor => untranslated(
            "A unit belongs to the number right before it, so this divides by a length or an angle. Put the division in parentheses and the unit after it, like (10 / 2) mm.",
        ),
        ExpressionError::TooNested => {
            untranslated("The expression has too many parentheses inside each other.")
        }
        ExpressionError::Gone(_) => untranslated(
            "The expression uses a parameter that was removed, written with a question mark. Use another parameter or a number.",
        ),
        ExpressionError::Cycle(_) => untranslated(
            "The expression uses a parameter that depends on itself.",
        ),
        ExpressionError::WrongKind(_) => match unit {
            Some(Unit::Millimeter) => untranslated(
                "The result is not a length, which this field takes. Lengths multiply to areas and divide to plain numbers.",
            ),
            Some(Unit::Degree) => untranslated("The result is not an angle, which this field takes."),
            Some(Unit::Count | Unit::Percent | Unit::Turns | Unit::Factor) => untranslated(
                "The result has a unit, but this field takes a plain number. Divide by a value of the same unit to drop it.",
            ),
            None => untranslated(
                "The result is no length, angle or plain number. Lengths multiply to areas, which no field takes.",
            ),
        },
        ExpressionError::Invalid | ExpressionError::UnknownName(_) => {
            untranslated("The result is not a number this field can hold.")
        }
    }
}

fn names(parameters: &[Parameter]) -> String {
    if parameters.is_empty() {
        return format!(" {}", untranslated("There are no parameters yet."));
    }
    let named: Vec<String> = parameters
        .iter()
        .take(NAMED)
        .map(|p| quoted(&p.name))
        .collect();
    let more = parameters.len().saturating_sub(NAMED);
    let more = if more == 0 {
        String::new()
    } else {
        format!(" {} {more} {}", untranslated("and"), untranslated("more"))
    };
    format!(
        " {} {}{more}.",
        untranslated("The parameters are"),
        named.join(", ")
    )
}
