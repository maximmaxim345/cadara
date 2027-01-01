//! Number expressions with units and document parameters.
//!
//! ```
//! use modeling_module::expression::{Expression, Parameter, Units};
//! use modeling_module::number::Unit;
//!
//! let parameters = [Parameter::new("width", "40 mm")];
//! let depth = Expression::new("width / 2 + 1 cm", Units::default());
//! assert_eq!(depth.evaluate(Unit::Millimeter, &parameters), Ok(30.0));
//! ```

mod values;

pub use values::Values;

use crate::number::words;
use crate::number::Unit;
use project::MAX_TEXT;
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;
use uuid::Uuid;

/// How many parentheses may lie inside each other, as reading them takes the call stack.
pub const MAX_NESTING: usize = 256;

/// The most bytes the expressions of a document may grow to together when a parameter is renamed
/// or replaced by its value.
pub const MAX_REPLACED_TEXT: usize = 4 << 20;

/// The most bytes the name of a parameter, or the value put where a deleted one was used, takes
/// in a change of another peer, since every use of it grows by as much.
pub const MAX_NAME: usize = 1 << 10;

/// The bytes past [`MAX_NAME`] a peer still takes, for the number [`next_name`] puts behind a
/// name that is taken.
const COUNTED: usize = 32;
mod taken;
mod trouble;

pub(crate) use taken::{add_places, add_taken, with_suffix, Places, Taken};
pub use trouble::Trouble;

/// The length unit a document shows and reads plain numbers in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LengthUnit {
    #[default]
    Millimeter,
    Centimeter,
    Meter,
    Inch,
}

/// The angle unit a document shows and reads plain numbers in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AngleUnit {
    #[default]
    Degree,
    Radian,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Units {
    pub length: LengthUnit,
    pub angle: AngleUnit,
}

impl LengthUnit {
    pub const ALL: [Self; 4] = [Self::Millimeter, Self::Centimeter, Self::Meter, Self::Inch];

    #[must_use]
    pub const fn millimeters(self) -> f64 {
        match self {
            Self::Millimeter => 1.0,
            Self::Centimeter => 10.0,
            Self::Meter => 1000.0,
            Self::Inch => 25.4,
        }
    }

    #[must_use]
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Millimeter => "mm",
            Self::Centimeter => "cm",
            Self::Meter => "m",
            Self::Inch => "in",
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Millimeter => words::fields_millimeters(),
            Self::Centimeter => words::fields_centimeters(),
            Self::Meter => words::fields_meters(),
            Self::Inch => words::fields_inches(),
        }
    }
}

impl AngleUnit {
    pub const ALL: [Self; 2] = [Self::Degree, Self::Radian];

    /// Degrees in one of this unit.
    #[must_use]
    pub const fn degrees(self) -> f64 {
        match self {
            Self::Degree => 1.0,
            Self::Radian => 180.0 / std::f64::consts::PI,
        }
    }

    #[must_use]
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Degree => "\u{b0}",
            Self::Radian => "rad",
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Degree => words::fields_degrees(),
            Self::Radian => words::fields_radians(),
        }
    }
}

impl Units {
    /// The suffix a field of `unit` shows.
    #[must_use]
    pub fn suffix(self, unit: Unit) -> &'static str {
        match (unit, self.angle) {
            (Unit::Millimeter, _) => self.length.suffix(),
            (Unit::Degree, AngleUnit::Degree) => "deg",
            (Unit::Degree, AngleUnit::Radian) => "rad",
            (Unit::Count, _) => words::fields_suffix_total(),
            (Unit::Turns, _) => words::fields_suffix_turns(),
            (Unit::Percent, _) => "%",
            (Unit::Factor, _) => "x",
        }
    }

    /// Whether lengths or angles in these units show `suffix`.
    pub(crate) fn has_suffix(self, suffix: &str) -> bool {
        suffix == self.suffix(Unit::Millimeter) || suffix == self.suffix(Unit::Degree)
    }

    /// How many of the stored unit (mm or degrees) one shown unit is.
    #[must_use]
    pub const fn factor(self, unit: Unit) -> f64 {
        match unit {
            Unit::Millimeter => self.length.millimeters(),
            Unit::Degree => self.angle.degrees(),
            Unit::Count | Unit::Percent | Unit::Turns | Unit::Factor => 1.0,
        }
    }
}

/// Typed text of a number, read with the units of the document when it was typed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Expression {
    pub text: String,
    /// Units plain numbers are read in, so changing the document units keeps the value.
    pub units: Units,
}

/// A named value of a document that number fields can use.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "StoredParameter", into = "StoredParameter")]
pub struct Parameter {
    /// Kept by renames and value changes, so other documents can refer to the parameter.
    pub id: Uuid,
    pub name: String,
    pub expression: Expression,
}

/// A parameter as saved: one saved without an id takes the id its name derives.
#[derive(Serialize, Deserialize)]
struct StoredParameter {
    #[serde(default, skip_serializing_if = "Uuid::is_nil")]
    id: Uuid,
    name: String,
    expression: Expression,
}

impl From<StoredParameter> for Parameter {
    fn from(stored: StoredParameter) -> Self {
        let id = if stored.id.is_nil() {
            name_id(&stored.name)
        } else {
            stored.id
        };
        Self {
            id,
            name: stored.name,
            expression: stored.expression,
        }
    }
}

impl From<Parameter> for StoredParameter {
    fn from(parameter: Parameter) -> Self {
        let id = if parameter.id == name_id(&parameter.name) {
            Uuid::nil()
        } else {
            parameter.id
        };
        Self {
            id,
            name: parameter.name,
            expression: parameter.expression,
        }
    }
}

fn name_id(name: &str) -> Uuid {
    hashed_id(&[b"cadara parameter id ", name.as_bytes()])
}

/// The id a parameter takes when `id` is already taken in its table.
pub(crate) fn next_id(id: Uuid) -> Uuid {
    hashed_id(&[b"cadara parameter id after ", id.as_bytes()])
}

fn hashed_id(parts: &[&[u8]]) -> Uuid {
    let mut hasher = blake3::Hasher::new();
    for part in parts {
        hasher.update(part);
    }
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hasher.finalize().as_bytes()[..16]);
    Uuid::from_bytes(bytes)
}

impl Parameter {
    /// A new parameter typed in the default units, millimeters and degrees.
    #[must_use]
    pub fn new(name: impl Into<String>, expression: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            expression: Expression::new(expression, Units::default()),
        }
    }
}

/// Expressions taking the place of parameters' own, by parameter id.
pub type ParameterOverrides = std::collections::BTreeMap<Uuid, Expression>;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, thiserror::Error)]
pub enum ExpressionError {
    #[error("{}", words::fields_invalid())]
    Invalid,
    #[error("{}", words::fields_unknown_name(.0))]
    UnknownName(String),
    #[error("{}", words::fields_parameter_gone(.0))]
    Gone(String),
    #[error("{}", words::fields_cycle(.0))]
    Cycle(String),
    /// The kind the field takes, by a name that is the same in every language.
    #[error("{}", not_of_kind(.0))]
    WrongKind(#[serde(deserialize_with = "crate::transfer::label")] crate::transfer::Label),
    #[error("{}", words::fields_divides_by_zero())]
    DivisionByZero,
    #[error("{}", words::fields_unit_in_divisor())]
    UnitInDivisor,
    #[error("{}", words::fields_too_nested(MAX_NESTING))]
    TooNested,
}

// Kinds of values by names that cross from a worker as they are, `not_of_kind` has the words for them.
const LENGTH: &str = "a length";
const ANGLE: &str = texts::untranslated("an angle");
const COUNT: &str = "a count";
const SHARE: &str = "a share";
const TURNS: &str = texts::untranslated("a number of turns");
const FACTOR: &str = "a factor";
const SAME_KIND: &str = texts::untranslated("the same kind of value");

fn not_of_kind(kind: &str) -> &'static str {
    match kind {
        LENGTH => words::fields_not_a_length(),
        ANGLE => words::fields_not_an_angle(),
        COUNT => words::fields_not_a_count(),
        SHARE => words::fields_not_a_share(),
        FACTOR => words::fields_not_a_factor(),
        TURNS => words::fields_not_turns(),
        _ => words::fields_not_the_same_kind(),
    }
}

/// A value with the powers of length and angle it carries, in mm and degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quantity {
    pub value: f64,
    length: i8,
    angle: i8,
}

impl Quantity {
    const fn plain(value: f64) -> Self {
        Self {
            value,
            length: 0,
            angle: 0,
        }
    }

    const fn is_plain(self) -> bool {
        self.length == 0 && self.angle == 0
    }

    /// What kind of value this is, `None` for a plain number, which fits any field.
    pub(crate) const fn kind(self) -> Option<&'static str> {
        match (self.length, self.angle) {
            (0, 0) => None,
            (1, 0) => Some(LENGTH),
            (0, 1) => Some(ANGLE),
            _ => Some(SAME_KIND),
        }
    }

    /// The value in `units` with its suffix, like `12.5 mm`, `format`ting the number shown in a `Unit`.
    #[must_use]
    pub fn display(self, units: Units, format: impl Fn(f64, Unit) -> String) -> String {
        match (self.length, self.angle) {
            (1, 0) => format!(
                "{} {}",
                format(self.value / units.length.millimeters(), Unit::Millimeter),
                units.length.suffix()
            ),
            (0, 1) => format!(
                "{}{}{}",
                format(self.value / units.angle.degrees(), Unit::Degree),
                if units.angle == AngleUnit::Degree {
                    ""
                } else {
                    " "
                },
                units.angle.suffix()
            ),
            _ => format(self.value, Unit::Count),
        }
    }

    /// The value a part made in an assembly reads for a parameter of it, `None` for one like an
    /// area, whose formula it reads. Saved parts build with exactly this value.
    fn read_inside(self) -> Option<String> {
        // Drops float noise, like 0.30000000000000004 from 0.1 + 0.2.
        let value = (self.value * 1e9).round() / 1e9;
        match (self.length, self.angle) {
            (0, 0) => Some(format!("({value})")),
            (1, 0) => Some(format!("({value} {})", LengthUnit::Millimeter.suffix())),
            (0, 1) => Some(format!("({value} {})", "deg")),
            _ => None,
        }
    }

    /// Text reading back as this quantity whatever the document units, for inlining it.
    fn literal(self) -> String {
        // Drops float noise, like 0.30000000000000004 from 0.1 + 0.2, but no digit of 1/3.
        let rounded = (self.value * 1e9).round() / 1e9;
        let noise = (rounded - self.value).abs() <= self.value.abs() * 4.0 * f64::EPSILON;
        let value = if noise { rounded } else { self.value };
        let (length, angle) = (LengthUnit::Millimeter.suffix(), "deg");
        match (self.length, self.angle) {
            (0, 0) => format!("({value})"),
            (1, 0) => format!("({value} {length})"),
            (0, 1) => format!("({value} {angle})"),
            // An area is written as (50 * 1 mm * 1 mm).
            powers => {
                let factor = |power: i8, unit: &str| {
                    let one = if power < 0 {
                        format!(" / (1 {unit})")
                    } else {
                        format!(" * 1 {unit}")
                    };
                    one.repeat(power.unsigned_abs().into())
                };
                let (lengths, angles) = (factor(powers.0, length), factor(powers.1, angle));
                format!("({value}{lengths}{angles})")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Name(String),
    /// The name of a parameter that is gone, written `w?`, which means no other one.
    Gone(String),
    Symbol(char),
}

/// The tokens of `text` with the byte range each covers.
fn tokens(text: &str) -> Result<Vec<(Token, Range<usize>)>, ExpressionError> {
    tokens_or_place(text).map_err(|_| ExpressionError::Invalid)
}

/// The tokens of `text`, or the bytes of its first part that is no token.
fn tokens_or_place(text: &str) -> Result<Vec<(Token, Range<usize>)>, Range<usize>> {
    let bytes = text.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while let Some(c) = text[i..].chars().next() {
        let start = i;
        if c.is_whitespace() {
            i += c.len_utf8();
        } else if c.is_ascii_digit() || c == '.' {
            while bytes
                .get(i)
                .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
            {
                i += 1;
            }
            if matches!(bytes.get(i), Some(b'e' | b'E')) {
                let digits = i + 1 + usize::from(matches!(bytes.get(i + 1), Some(b'+' | b'-')));
                if bytes.get(digits).is_some_and(u8::is_ascii_digit) {
                    i = digits;
                    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                        i += 1;
                    }
                }
            }
            let number = text[start..i].parse().map_err(|_| start..i)?;
            out.push((Token::Number(number), start..i));
        } else if c.is_alphabetic() || c == '_' {
            i += text[i..]
                .find(|d: char| !(d.is_alphanumeric() || d == '_'))
                .unwrap_or(text.len() - i);
            let name = text[start..i].to_string();
            if text[i..].starts_with('?') && unit_quantity(&name).is_none() {
                i += 1;
                out.push((Token::Gone(name), start..i));
            } else {
                out.push((Token::Name(name), start..i));
            }
        } else if matches!(c, '"' | '\u{201d}' | '\u{2033}') {
            i += c.len_utf8();
            out.push((Token::Symbol('"'), start..i));
        } else if "+-*/()\u{b0}".contains(c) {
            i += c.len_utf8();
            out.push((Token::Symbol(c), start..i));
        } else {
            return Err(start..start + c.len_utf8());
        }
    }
    Ok(out)
}

/// A unit name and the quantity of one of it.
fn unit_quantity(name: &str) -> Option<Quantity> {
    let (value, length, angle) = match name {
        "mm" => (1.0, 1, 0),
        "cm" => (10.0, 1, 0),
        "m" => (1000.0, 1, 0),
        "in" | "\"" => (25.4, 1, 0),
        "deg" | "\u{b0}" => (1.0, 0, 1),
        "rad" => (180.0 / std::f64::consts::PI, 0, 1),
        _ => return None,
    };
    Some(Quantity {
        value,
        length,
        angle,
    })
}

/// The suffix [`Units::suffix`] writes for the unit `token` names, `None` when it names none.
fn unit_suffix(token: &Token) -> Option<&'static str> {
    match token {
        Token::Symbol('\u{b0}') => Some("deg"),
        Token::Symbol('"') => Some("in"),
        Token::Name(name) => ["mm", "cm", "m", "in", "deg", "rad"]
            .into_iter()
            .find(|suffix| suffix == name),
        _ => None,
    }
}

/// The kind of value the unit with `suffix` measures.
pub(crate) fn unit_of(suffix: &str) -> Unit {
    if matches!(suffix, "deg" | "rad") {
        Unit::Degree
    } else {
        Unit::Millimeter
    }
}

/// How many mm or degrees one of the unit with `suffix` is.
pub(crate) fn unit_factor(suffix: &str) -> f64 {
    unit_quantity(suffix).map_or(1.0, |one| one.value)
}

#[must_use]
pub fn is_unit(name: &str) -> bool {
    unit_quantity(name).is_some()
}

/// Whether `name` can name a parameter: a word that is not a unit.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
        && unit_quantity(name).is_none()
}

/// The next name to try for a parameter whose name `name` is taken: `width_2` after `width`,
/// `width_3` after `width_2`. It never is a unit, none of which has a `_`.
#[must_use]
pub fn next_name(name: &str) -> String {
    let counted = name.rsplit_once('_').and_then(|(stem, number)| {
        let next = number.parse::<u64>().ok()?.checked_add(1)?;
        // A number written another way, like `007`, is part of the name.
        (number == (next - 1).to_string()).then(|| format!("{stem}_{next}"))
    });
    counted.unwrap_or_else(|| format!("{name}_2"))
}

/// Whether `text` is one number with or without a sign and a unit, like `10` or `-2.5 in`.
#[must_use]
pub fn is_literal(text: &str) -> bool {
    let tokens: Vec<Token> = tokens(text)
        .unwrap_or_default()
        .into_iter()
        .map(|(token, _)| token)
        .collect();
    let unsigned = match tokens.as_slice() {
        [Token::Symbol('-'), unsigned @ ..] | unsigned => unsigned,
    };
    match unsigned {
        [Token::Number(_)] => true,
        [Token::Number(_), unit] => unit_suffix(unit).is_some(),
        _ => false,
    }
}

/// Whether `text` names a unit itself, like `80 mm`, `2 * 3 in` or `1/2"`.
#[must_use]
pub fn names_unit(text: &str) -> bool {
    tokens(text)
        .unwrap_or_default()
        .iter()
        .any(|(token, _)| unit_suffix(token).is_some())
}

/// `text` with a space between each number and the unit written right after it, like `18 mm`.
#[must_use]
pub fn spaced_units(text: &str) -> String {
    let Ok(tokens) = tokens(text) else {
        return text.to_string();
    };
    let mut out = String::new();
    let mut at = 0;
    for pair in tokens.windows(2) {
        let [(Token::Number(_), number), (Token::Name(unit), name)] = pair else {
            continue;
        };
        if number.end == name.start && unit_quantity(unit).is_some() {
            out.push_str(&text[at..name.start]);
            out.push(' ');
            at = name.start;
        }
    }
    out.push_str(&text[at..]);
    out
}

/// The parameter names `text` uses, in order of appearance.
#[must_use]
pub fn names(text: &str) -> Vec<String> {
    let tokens = tokens(text).unwrap_or_default();
    names_in(&tokens).map(str::to_string).collect()
}

/// The parameter names among `tokens`, each once, in order of appearance.
fn names_in(tokens: &[(Token, Range<usize>)]) -> impl Iterator<Item = &str> {
    let mut seen = HashSet::new();
    tokens.iter().filter_map(move |(token, _)| match token {
        Token::Name(name) if unit_quantity(name).is_none() && seen.insert(name.as_str()) => {
            Some(name.as_str())
        }
        _ => None,
    })
}

/// `text` with every use of parameter `from` replaced by `to`.
#[must_use]
pub fn replace_name(text: &str, from: &str, to: &str) -> String {
    replace_names(text, |name| (name == from).then_some(Cow::Borrowed(to)))
}

/// `text` with every name `now` gives something for replaced by it, all at once.
#[must_use]
pub fn replace_names<'a>(text: &str, now: impl Fn(&str) -> Option<Cow<'a, str>>) -> String {
    let Ok(tokens) = tokens(text) else {
        return text.to_string();
    };
    let mut out = String::new();
    let mut at = 0;
    for (token, range) in tokens {
        let Token::Name(name) = &token else {
            continue;
        };
        if let Some(now) = now(name) {
            out.push_str(&text[at..range.start]);
            out.push_str(&now);
            at = range.end;
        }
    }
    out.push_str(&text[at..]);
    out
}

/// Refuses `text`, which stands wherever a parameter is used, past [`MAX_NAME`] and the number a
/// merge may add.
///
/// # Errors
/// Returns why it is refused.
pub const fn check_name(text: &str) -> Result<(), module::CheckError> {
    if text.len() > MAX_NAME + COUNTED {
        return Err(module::CheckError(texts::untranslated(
            "The name or value of a parameter is too long.",
        )));
    }
    Ok(())
}

/// Whether `texts` keep within [`MAX_REPLACED_TEXT`] together and [`MAX_TEXT`] each with `to` in
/// place of parameter `from`, or at least don't grow.
#[must_use]
pub fn may_replace<'a>(texts: impl IntoIterator<Item = &'a str>, from: &str, to: &str) -> bool {
    let (mut before, mut after) = (0_usize, 0_usize);
    for text in texts {
        let uses = tokens(text)
            .unwrap_or_default()
            .iter()
            .filter(|(token, _)| matches!(token, Token::Name(name) if name == from))
            .count();
        let replaced =
            (text.len() - uses * from.len()).saturating_add(uses.saturating_mul(to.len()));
        if replaced > MAX_TEXT.max(text.len()) {
            return false;
        }
        before = before.saturating_add(text.len());
        after = after.saturating_add(replaced);
    }
    after <= MAX_REPLACED_TEXT.max(before)
}

struct Parser<'v, 'p> {
    tokens: Vec<(Token, Range<usize>)>,
    at: usize,
    /// Open parentheses around `at`.
    depth: usize,
    units: Units,
    values: &'v Values<'p>,
    /// The first value of the product being read, where `1/2 in` is half an inch.
    lead: usize,
    /// Token ranges of plain values read in `units`, with the unit they took.
    adopted: Vec<(Range<usize>, Unit)>,
    /// Token ranges of plain values a unit is written after, with its suffix.
    written: Vec<(Range<usize>, &'static str)>,
    products: Vec<taken::Product>,
    /// Where reading stopped, when that is not `at`.
    stop: Option<trouble::Stop>,
}

impl<'v, 'p> Parser<'v, 'p> {
    const fn new(tokens: Vec<(Token, Range<usize>)>, units: Units, values: &'v Values<'p>) -> Self {
        Self {
            tokens,
            at: 0,
            depth: 0,
            units,
            values,
            lead: 0,
            adopted: vec![],
            written: vec![],
            products: vec![],
            stop: None,
        }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at).map(|(token, _)| token)
    }

    fn peek_back(&self) -> Option<&Token> {
        self.tokens.get(self.at.checked_sub(1)?).map(|(t, _)| t)
    }

    fn eat(&mut self, symbol: char) -> bool {
        if self.peek() == Some(&Token::Symbol(symbol)) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    /// A plain value next to a length or angle takes the default unit of that quantity.
    fn promote(
        &mut self,
        (a, a_span): (Quantity, Range<usize>),
        (b, b_span): (Quantity, Range<usize>),
    ) -> Result<(Quantity, Quantity), ExpressionError> {
        let units = self.units;
        let second = b_span.start;
        let mut adopt = |plain: Quantity, span: Range<usize>, other: Quantity| {
            let (factor, unit) = match (other.length, other.angle) {
                (1, 0) => (units.length.millimeters(), Unit::Millimeter),
                (0, 1) => (units.angle.degrees(), Unit::Degree),
                _ => return Err(ExpressionError::Invalid),
            };
            self.adopted.push((span, unit));
            Ok(Quantity {
                value: plain.value * factor,
                ..other
            })
        };
        let both = if a.length == b.length && a.angle == b.angle {
            Ok((a, b))
        } else if a.is_plain() {
            adopt(a, a_span, b).map(|a| (a, b))
        } else if b.is_plain() {
            adopt(b, b_span, a).map(|b| (a, b))
        } else {
            Err(ExpressionError::Invalid)
        };
        if both.is_err() {
            self.stop = Some(trouble::Stop::Mixed(second));
        }
        both
    }

    fn sum(&mut self) -> Result<Quantity, ExpressionError> {
        let start = self.at;
        let mut total = self.product()?;
        loop {
            let sign: f64 = if self.eat('+') {
                1.0
            } else if self.eat('-') {
                -1.0
            } else {
                return Ok(total);
            };
            let left = start..self.at - 1;
            let next_start = self.at;
            let next = self.product()?;
            let (a, b) = self.promote((total, left), (next, next_start..self.at))?;
            total = Quantity {
                value: math::mul_add(sign, b.value, a.value),
                ..a
            };
        }
    }

    fn product(&mut self) -> Result<Quantity, ExpressionError> {
        let start = self.at;
        let signs = self.tokens[self.at..]
            .iter()
            .take_while(|(t, _)| matches!(t, Token::Symbol('+' | '-')))
            .count();
        self.lead = self.at + signs;
        let fraction = self.is_unit_fraction(self.lead);
        let mut total = self.unary()?;
        let mut factors = vec![(start..self.at, false)];
        loop {
            let divide = if self.eat('*') {
                false
            } else if self.eat('/') {
                true
            } else {
                if factors.len() > 1 {
                    self.products.push(taken::Product {
                        value: total,
                        factors,
                    });
                }
                return Ok(total);
            };
            let start = self.at;
            // `1/2 in / 3/4 in` would divide by 3 and then by 4 in.
            if fraction && self.is_unit_fraction(self.at) {
                return Err(ExpressionError::UnitInDivisor);
            }
            let next = self.unary()?;
            factors.push((start..self.at, divide));
            if divide && next.value == 0.0 {
                return Err(ExpressionError::DivisionByZero);
            }
            let unit_written = unit_suffix(&self.tokens[self.at - 1].0).is_some();
            // A unit binds to the number before it, so `10 / 2 mm` divides by a length.
            if divide && total.is_plain() && unit_written {
                return Err(ExpressionError::UnitInDivisor);
            }
            let power = |a: i8, b: i8| {
                if divide {
                    a.checked_sub(b)
                } else {
                    a.checked_add(b)
                }
                .ok_or(ExpressionError::Invalid)
            };
            total = Quantity {
                value: if divide {
                    total.value / next.value
                } else {
                    total.value * next.value
                },
                length: power(total.length, next.length)?,
                angle: power(total.angle, next.angle)?,
            };
        }
    }

    fn unary(&mut self) -> Result<Quantity, ExpressionError> {
        let mut negative = false;
        loop {
            if self.eat('-') {
                negative = !negative;
            } else if !self.eat('+') {
                break;
            }
        }
        let start = self.at;
        let value = self.primary()?;
        let span = start..self.at;
        let value = self.with_unit(value)?;
        if self.at > span.end {
            if let Some(suffix) = self.peek_back().and_then(unit_suffix) {
                self.written.push((span, suffix));
            }
        }
        Ok(Quantity {
            value: if negative { -value.value } else { value.value },
            ..value
        })
    }

    /// Applies a unit written right after a value, like `5 mm` or `(a + 2) in`.
    fn with_unit(&mut self, value: Quantity) -> Result<Quantity, ExpressionError> {
        let Some(unit) = self.peek().and_then(unit_suffix).and_then(unit_quantity) else {
            return Ok(value);
        };
        if !value.is_plain() {
            return Err(ExpressionError::Invalid);
        }
        self.at += 1;
        Ok(Quantity {
            value: value.value * unit.value,
            ..unit
        })
    }

    /// Whether the tokens from `at` on are a fraction and its unit, like `1/2 in`.
    fn is_unit_fraction(&self, at: usize) -> bool {
        matches!(
            self.tokens.get(at..at + 4),
            Some([(Token::Number(_), _), (Token::Symbol('/'), _), (Token::Number(_), _), (unit, _)])
                if unit_suffix(unit).is_some()
        )
    }

    /// The number starting with `first`, just read: `1 1/2`, `1/2` before a unit, or `first` alone.
    fn number(&mut self, first: f64) -> Result<f64, ExpressionError> {
        let start = self.at - 1;
        let mixed = self.tokens.get(start..start + 4).is_some_and(one_number);
        let (whole, over) = if mixed {
            (first, self.at)
        } else if start == self.lead && self.is_unit_fraction(start) {
            (0.0, start)
        } else {
            return Ok(first);
        };
        let (Token::Number(top), Token::Number(bottom)) =
            (&self.tokens[over].0, &self.tokens[over + 2].0)
        else {
            return Err(ExpressionError::Invalid);
        };
        if *bottom == 0.0 {
            return Err(ExpressionError::DivisionByZero);
        }
        let value = whole + top / bottom;
        self.at = over + 3;
        Ok(value)
    }

    fn primary(&mut self) -> Result<Quantity, ExpressionError> {
        let token = self.peek().cloned().ok_or(ExpressionError::Invalid)?;
        self.at += 1;
        match token {
            Token::Number(n) => self.number(n).map(Quantity::plain),
            Token::Symbol('(') => {
                if self.depth == MAX_NESTING {
                    return Err(ExpressionError::TooNested);
                }
                self.depth += 1;
                let inner = self.sum()?;
                self.depth -= 1;
                if self.eat(')') {
                    Ok(inner)
                } else {
                    Err(ExpressionError::Invalid)
                }
            }
            Token::Name(name) if unit_quantity(&name).is_none() => self.values.known_value(&name),
            Token::Gone(name) => Err(ExpressionError::Gone(name)),
            Token::Name(_) | Token::Symbol(_) => {
                self.stop = Some(trouble::Stop::At(self.at - 1));
                Err(ExpressionError::Invalid)
            }
        }
    }
}

/// Evaluates all of `tokens` with the parser that read them, once `values` knows what they read.
fn parse<'v, 'p>(
    tokens: Vec<(Token, Range<usize>)>,
    units: Units,
    values: &'v Values<'p>,
) -> Result<(Quantity, Parser<'v, 'p>), ExpressionError> {
    let mut parser = Parser::new(tokens, units, values);
    let value = parser.sum()?;
    if parser.at != parser.tokens.len() || !value.value.is_finite() {
        return Err(ExpressionError::Invalid);
    }
    Ok((value, parser))
}

/// Evaluates `text` with what it reads.
fn parse_text<'v, 'p>(
    text: &str,
    units: Units,
    values: &'v Values<'p>,
) -> Result<(Quantity, Parser<'v, 'p>), ExpressionError> {
    let tokens = tokens(text)?;
    values.settle_reads(&tokens);
    parse(tokens, units, values)
}

/// Whether every parenthesis of `text` closes after it opens.
fn balanced(text: &str) -> bool {
    let mut depth = 0i32;
    text.chars().all(|c| {
        depth += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        depth >= 0
    }) && depth == 0
}

/// The value of parameter `name`, with the powers of length and angle it carries.
///
/// # Errors
///
/// When the parameter or one it uses is missing, depends on itself, or does not parse.
pub fn parameter_value(name: &str, parameters: &[Parameter]) -> Result<Quantity, ExpressionError> {
    Values::new(parameters).value(name)
}

/// Text standing for the current value of parameter `name`, to inline it where it is used.
#[must_use]
pub fn parameter_literal(name: &str, parameters: &[Parameter]) -> Option<String> {
    Some(parameter_value(name, parameters).ok()?.literal())
}

impl Expression {
    #[must_use]
    pub fn new(text: impl Into<String>, units: Units) -> Self {
        Self {
            text: text.into(),
            units,
        }
    }

    /// This expression with `to`, a name or the text of a value, in place of the parameter
    /// `name`. None when it does not read that one.
    #[must_use]
    pub fn replaced(&self, name: &str, to: &str) -> Option<Self> {
        let reads = names(&self.text).iter().any(|read| read == name);
        reads.then(|| Self {
            text: replace_name(&self.text, name, to),
            units: self.units,
        })
    }

    /// The value for a field of `unit`, in mm, degrees or a plain count.
    ///
    /// # Errors
    ///
    /// When the text does not parse, uses a missing or cyclic parameter, or is
    /// not the quantity the field takes.
    pub fn evaluate(&self, unit: Unit, parameters: &[Parameter]) -> Result<f64, ExpressionError> {
        self.evaluate_with(unit, &Values::new(parameters))
    }

    /// [`Self::evaluate`] for several expressions reading the same parameters.
    ///
    /// # Errors
    ///
    /// As [`Self::evaluate`].
    pub fn evaluate_with(&self, unit: Unit, values: &Values<'_>) -> Result<f64, ExpressionError> {
        let (value, _) = parse_text(&self.text, self.units, values)?;
        match (unit, value.length, value.angle) {
            (Unit::Millimeter, 1, 0)
            | (Unit::Degree, 0, 1)
            | (Unit::Count | Unit::Percent | Unit::Turns | Unit::Factor, 0, 0) => Ok(value.value),
            (Unit::Millimeter | Unit::Degree, 0, 0) => Ok(value.value * self.units.factor(unit)),
            (Unit::Millimeter, _, _) => Err(ExpressionError::WrongKind(LENGTH)),
            (Unit::Degree, _, _) => Err(ExpressionError::WrongKind(ANGLE)),
            (Unit::Count, _, _) => Err(ExpressionError::WrongKind(COUNT)),
            (Unit::Percent, _, _) => Err(ExpressionError::WrongKind(SHARE)),
            (Unit::Turns, _, _) => Err(ExpressionError::WrongKind(TURNS)),
            (Unit::Factor, _, _) => Err(ExpressionError::WrongKind(FACTOR)),
        }
    }

    /// Whether the text uses no parameters.
    #[must_use]
    pub fn is_plain(&self) -> bool {
        names(&self.text).is_empty()
    }

    /// The expression of the opposite value, unwrapping the one an earlier negation made.
    #[must_use]
    pub fn negated(&self) -> Self {
        let single = |text: &str| {
            !text.is_empty()
                && text
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
        };
        let text = self
            .text
            .strip_prefix('-')
            .filter(|inner| single(inner))
            .or_else(|| {
                self.text
                    .strip_prefix("-(")
                    .and_then(|inner| inner.strip_suffix(')'))
                    .filter(|inner| balanced(inner))
            })
            .map_or_else(
                || {
                    if single(&self.text) {
                        format!("-{}", self.text)
                    } else {
                        format!("-({})", self.text)
                    }
                },
                str::to_string,
            );
        Self::new(text, self.units)
    }

    /// The expression of half the value.
    #[must_use]
    pub fn halved(&self) -> Self {
        let single = !self.text.is_empty()
            && self
                .text
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '.');
        let text = if single {
            format!("{}/2", self.text)
        } else {
            format!("({})/2", self.text)
        };
        Self::new(text, self.units)
    }

    /// Whether this is one number with a unit other than those of `units`.
    #[must_use]
    pub fn is_foreign_in(&self, units: Units) -> bool {
        tokens(&self.text).is_ok_and(|tokens| {
            is_literal(&self.text)
                && tokens
                    .last()
                    .and_then(|(token, _)| unit_suffix(token))
                    .is_some_and(|suffix| !units.has_suffix(suffix))
        })
    }

    /// The text meaning the same in a document in `units`, for a field of `unit` or a parameter without one.
    ///
    /// Plain numbers read in another unit get it written out, a text that does not read stays.
    #[must_use]
    pub fn text_in(&self, units: Units, unit: Option<Unit>, parameters: &[Parameter]) -> String {
        if self.units == units {
            return self.text.clone();
        }
        self.written_out(Some(units), unit, parameters)
            .unwrap_or_else(|| self.text.clone())
    }

    /// The text with the unit its plain numbers stand for written after them, for a field of `unit`,
    /// so it means the same whatever the units of its document become.
    #[must_use]
    pub fn with_units(&self, unit: Unit, parameters: &[Parameter]) -> String {
        self.written_out(None, Some(unit), parameters)
            .unwrap_or_else(|| self.text.clone())
    }

    /// The text with each unit written out that plain numbers have here but not in `units`.
    fn written_out(
        &self,
        units: Option<Units>,
        unit: Option<Unit>,
        parameters: &[Parameter],
    ) -> Option<String> {
        let (value, tokens, mut adopted) =
            taken::read_anyway(self, parameters, |value, parser| {
                (value, parser.tokens.clone(), parser.adopted.clone())
            })?;
        if let Some(unit @ (Unit::Millimeter | Unit::Degree)) = unit.filter(|_| value.is_plain()) {
            adopted.push((0..tokens.len(), unit));
        }
        adopted.retain(|(_, unit)| {
            units.is_none_or(|units| self.units.suffix(*unit) != units.suffix(*unit))
        });
        let mut inserts = vec![];
        for (k, (span, unit)) in adopted.into_iter().enumerate() {
            let suffix = self.units.suffix(unit);
            let (start, end) = (tokens[span.start].1.start, tokens[span.end - 1].1.end);
            if one_primary(&tokens[span]) {
                inserts.push((end, 0, k, format!(" {suffix}")));
            } else {
                inserts.push((start, 1, usize::MAX - k, "(".to_string()));
                inserts.push((end, 0, k, format!(") {suffix}")));
            }
        }
        // Enclosing spans open before and close after the ones inside them.
        inserts.sort_by_key(|(at, class, order, _)| (*at, *class, *order));
        let mut out = String::new();
        let mut at = 0;
        for (position, _, _, text) in inserts {
            out.push_str(&self.text[at..position]);
            out.push_str(&text);
            at = position;
        }
        out.push_str(&self.text[at..]);
        Some(out)
    }
}

/// `text` without the unit of `suffix` written after its whole value, `None` when it ends otherwise.
#[must_use]
pub fn without_suffix(text: &str, suffix: &str) -> Option<String> {
    let tokens = tokens(text).ok()?;
    let ((last, at), rest) = tokens.split_last()?;
    if unit_suffix(last) != Some(suffix) || !one_primary(rest) {
        return None;
    }
    let rest = text[..at.start].trim();
    let inner = rest.strip_prefix('(').and_then(|r| r.strip_suffix(')'));
    Some(inner.unwrap_or(rest).to_string())
}

/// Whether `tokens` are one number: `2`, a fraction `1/2` or a whole number and a fraction below 1, `1 1/2`.
fn one_number(tokens: &[(Token, Range<usize>)]) -> bool {
    match tokens {
        [(Token::Number(_), _)]
        | [(Token::Number(_), _), (Token::Symbol('/'), _), (Token::Number(_), _)] => true,
        [(Token::Number(whole), _), (Token::Number(top), _), (Token::Symbol('/'), _), (Token::Number(bottom), _)] => {
            [whole, top, bottom].iter().all(|n| n.fract() == 0.0) && top < bottom
        }
        _ => false,
    }
}

/// Whether `tokens` are one number, name or parenthesized group, which a unit can follow.
fn one_primary(tokens: &[(Token, Range<usize>)]) -> bool {
    if tokens.len() == 1 || one_number(tokens) {
        return true;
    }
    if tokens.first().map(|(t, _)| t) != Some(&Token::Symbol('(')) {
        return false;
    }
    let mut depth = 0;
    for (i, (token, _)) in tokens.iter().enumerate() {
        match token {
            Token::Symbol('(') => depth += 1,
            Token::Symbol(')') => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return i == tokens.len() - 1;
        }
    }
    false
}
