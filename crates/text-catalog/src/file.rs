//! One file, as the app uses the Fluent format.

use crate::{Flaw, What};
use fluent_syntax::ast::{Entry, Expression, InlineExpression, Message, Pattern, PatternElement};
use fluent_syntax::ast::{Variant, VariantKey};
use fluent_syntax::parser::parse;

/// A part of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Words(String),
    /// What stands in the gap of this name.
    Gap(String),
    /// The words of the text of this name, as `settings-close` or `settings-close.touch`.
    Named(String),
    /// One of several forms, the first that fits the number in `gap`, else `other`.
    Choice {
        gap: String,
        forms: Vec<(Form, Vec<Self>)>,
        other: Vec<Self>,
    },
}

/// When a form of a [`Piece::Choice`] fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Exactly(u64),
    /// The numbers the language says with this form.
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

/// A gap as the note of its text explains it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    pub name: String,
    /// Whether it holds a count, which may choose a form.
    pub number: bool,
    pub explained: String,
}

/// An entry of a file.
#[derive(Debug, Clone)]
pub struct Item {
    pub id: String,
    pub line: usize,
    /// The note without the lines of the gaps.
    pub note: String,
    pub gaps: Vec<Gap>,
    /// The entry as it stands in the file.
    pub source: String,
    /// The text itself, `None` for one that only has attributes.
    pub value: Option<Result<Vec<Piece>, What>>,
    pub attributes: Vec<(String, Result<Vec<Piece>, What>)>,
}

/// The entries of `source` and what no entry could be made of.
pub fn read(name: &str, source: &str) -> (Vec<Item>, Vec<Flaw>) {
    let (resource, errors) = match parse(source) {
        Ok(resource) => (resource, Vec::new()),
        Err(broken) => broken,
    };
    let flaw = |line, what| Flaw {
        file: name.to_owned(),
        line,
        what,
    };
    let mut flaws: Vec<Flaw> = errors
        .iter()
        .map(|error| {
            let line = line_at(source, error.pos.start);
            flaw(line, What::Syntax(error.kind.to_string()))
        })
        .collect();
    let mut messages = Vec::new();
    for entry in resource.body {
        match entry {
            Entry::Message(message) => messages.push(entry_of(source, &message)),
            Entry::Term(term) => flaws.push(flaw(
                line_of(source, term.id.name),
                What::Unsupported {
                    id: format!("-{}", term.id.name),
                    what: "a term",
                },
            )),
            _ => {}
        }
    }
    (messages, flaws)
}

fn line_at(source: &str, at: usize) -> usize {
    let before = source.get(..at).unwrap_or(source);
    1 + before.matches('\n').count()
}

/// The line of `part`, a slice of `source`.
fn line_of(source: &str, part: &str) -> usize {
    line_at(source, part.as_ptr().addr() - source.as_ptr().addr())
}

fn entry_of(source: &str, message: &Message<&str>) -> Item {
    let id = message.id.name;
    let line = line_of(source, id);
    let mut lines = source.lines().skip(line - 1);
    let mut own: Vec<&str> = lines.next().into_iter().collect();
    own.extend(lines.take_while(|line| line.is_empty() || line.starts_with([' ', '}'])));
    let comment = message.comment.as_ref();
    let (note, gaps) = note_of(comment.map_or(&[], |comment| &comment.content));
    let attributes = message.attributes.iter().map(|attribute| {
        let name = attribute.id.name;
        let pieces = pieces_of(&format!("{id}.{name}"), &attribute.value);
        (name.to_owned(), pieces)
    });
    Item {
        id: id.to_owned(),
        line,
        note,
        gaps,
        source: own.join("\n").trim_end().to_owned(),
        value: (message.value.as_ref()).map(|value| pieces_of(id, value)),
        attributes: attributes.collect(),
    }
}

/// The note and the gaps it explains, each from a line `$name:` or `$name (number):` on.
fn note_of(lines: &[&str]) -> (String, Vec<Gap>) {
    let mut note = Vec::new();
    let mut gaps: Vec<Gap> = Vec::new();
    for line in lines {
        let gap = line.strip_prefix('$').and_then(|line| line.split_once(':'));
        if let Some((name, explained)) = gap {
            let (name, number) =
                (name.strip_suffix(" (number)")).map_or((name, false), |n| (n, true));
            gaps.push(Gap {
                name: name.to_owned(),
                number,
                explained: explained.trim().to_owned(),
            });
        } else if let Some(gap) = gaps.last_mut() {
            gap.explained = format!("{} {}", gap.explained, line.trim());
        } else {
            note.push(line.trim());
        }
    }
    (note.join("\n"), gaps)
}

fn pieces_of(id: &str, pattern: &Pattern<&str>) -> Result<Vec<Piece>, What> {
    let mut pieces = Vec::new();
    for element in &pattern.elements {
        match element {
            PatternElement::TextElement { value } => add_words(&mut pieces, value),
            PatternElement::Placeable { expression } => add(id, &mut pieces, expression)?,
        }
    }
    Ok(pieces)
}

pub fn add_words(pieces: &mut Vec<Piece>, words: &str) {
    if let Some(Piece::Words(before)) = pieces.last_mut() {
        before.push_str(words);
    } else {
        pieces.push(Piece::Words(words.to_owned()));
    }
}

fn add(id: &str, pieces: &mut Vec<Piece>, expression: &Expression<&str>) -> Result<(), What> {
    let unsupported = |what| {
        Err(What::Unsupported {
            id: id.to_owned(),
            what,
        })
    };
    match expression {
        Expression::Select { selector, variants } => {
            let InlineExpression::VariableReference { id: gap } = selector else {
                return unsupported("a choice by something other than a gap");
            };
            pieces.push(choice(id, gap.name, variants)?);
        }
        Expression::Inline(inline) => match inline {
            InlineExpression::StringLiteral { value } => {
                add_words(
                    pieces,
                    &fluent_syntax::unicode::unescape_unicode_to_string(value),
                );
            }
            InlineExpression::NumberLiteral { value } => add_words(pieces, value),
            InlineExpression::VariableReference { id } => {
                pieces.push(Piece::Gap(id.name.to_owned()));
            }
            InlineExpression::MessageReference { id, attribute } => {
                pieces.push(Piece::Named(attribute.as_ref().map_or_else(
                    || id.name.to_owned(),
                    |attribute| format!("{}.{}", id.name, attribute.name),
                )));
            }
            InlineExpression::Placeable { expression } => add(id, pieces, expression)?,
            InlineExpression::FunctionReference { .. } => return unsupported("a function"),
            InlineExpression::TermReference { .. } => return unsupported("a term"),
        },
    }
    Ok(())
}

fn choice(id: &str, gap: &str, variants: &[Variant<&str>]) -> Result<Piece, What> {
    let mut forms = Vec::new();
    let mut other = Vec::new();
    for variant in variants {
        let words = pieces_of(id, &variant.value)?;
        let key = match &variant.key {
            VariantKey::Identifier { name } | VariantKey::NumberLiteral { value: name } => name,
        };
        let form = match *key {
            "zero" => Form::Zero,
            "one" => Form::One,
            "two" => Form::Two,
            "few" => Form::Few,
            "many" => Form::Many,
            "other" => Form::Other,
            number => Form::Exactly(number.parse().map_err(|_| What::Form {
                id: id.to_owned(),
                form: number.to_owned(),
            })?),
        };
        if variant.default {
            other = words;
        } else {
            forms.push((form, words));
        }
    }
    Ok(Piece::Choice {
        gap: gap.to_owned(),
        forms,
        other,
    })
}
