//! Where a text that has no value goes wrong, for a caller without a field to show it in.

use super::{tokens_or_place, unit_quantity, Expression, ExpressionError, Parser, Token, Values};

/// What keeps a text from having a value. Characters are counted from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// The text ends where a value or a closing parenthesis has to follow.
    EndsEarly,
    /// `text`, starting at character `at`, can't stand there.
    Unexpected { text: String, at: usize },
    /// The values up to character `at` measure different kinds of quantity, like a length and an
    /// angle.
    Mixed { at: usize },
    /// No parameter has the name written at character `at`. `called` when a parenthesis follows,
    /// as after the name of a function.
    Unknown {
        name: String,
        at: usize,
        called: bool,
    },
    /// The text reads, but the parameter it uses at character `at` has no value itself.
    Parameter {
        name: String,
        at: usize,
        error: ExpressionError,
    },
    /// The text reads and its parameters have values, but not one a field takes.
    Value(ExpressionError),
}

/// The token a [`Parser`] stopped at.
#[derive(Debug, Clone, Copy)]
pub(super) enum Stop {
    At(usize),
    /// Where the second of two values of different kinds begins.
    Mixed(usize),
}

impl Expression {
    /// Where the text goes wrong when evaluating it gave `error`.
    #[must_use]
    pub fn trouble(&self, error: &ExpressionError, values: &Values<'_>) -> Trouble {
        let text = &self.text;
        let place = |byte: usize| text[..byte].chars().count() + 1;
        let unexpected = |range: std::ops::Range<usize>| Trouble::Unexpected {
            at: place(range.start),
            text: text[range].to_string(),
        };
        let tokens = match tokens_or_place(text) {
            Ok(tokens) => tokens,
            Err(range) => return unexpected(range),
        };
        for (i, (token, range)) in tokens.iter().enumerate() {
            let Token::Name(name) = token else { continue };
            if unit_quantity(name).is_some() {
                continue;
            }
            let at = place(range.start);
            match values.value(name) {
                Ok(_) => {}
                Err(ExpressionError::UnknownName(missing)) if missing == *name => {
                    return Trouble::Unknown {
                        name: missing,
                        at,
                        called: matches!(tokens.get(i + 1), Some((Token::Symbol('('), _))),
                    };
                }
                Err(error) => {
                    let name = name.clone();
                    return Trouble::Parameter { name, at, error };
                }
            }
        }
        if *error != ExpressionError::Invalid {
            return Trouble::Value(error.clone());
        }
        let mut parser = Parser::new(tokens, self.units, values);
        let read = parser.sum();
        let start = |i: usize| parser.tokens.get(i).map(|(_, range)| range.clone());
        match parser.stop.unwrap_or(Stop::At(parser.at)) {
            Stop::Mixed(i) => Trouble::Mixed {
                at: place(start(i).map_or(text.len(), |range| range.start)),
            },
            Stop::At(i) => match start(i) {
                Some(range) => unexpected(range),
                // Read to its end, but the number is too large to be one.
                None if read.is_ok() => Trouble::Value(ExpressionError::Invalid),
                None => Trouble::EndsEarly,
            },
        }
    }
}
