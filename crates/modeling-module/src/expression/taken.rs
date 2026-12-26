//! What the places reading a parameter take a plain value of it as.

use super::{
    is_literal, is_unit, one_primary, parse_text, Expression, Parameter, Parser, Quantity, Token,
    Values,
};
use crate::number::Unit;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// What one place reading a parameter takes a plain value of it as, the suffix naming the unit it is read in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Taken {
    /// A size.
    In(&'static str),
    /// A size a written number multiplies, like `n * 5`, which a count would be read like too.
    Scaled(&'static str),
    /// A size or a count: a factor among parameters, or a divisor of a value without a unit.
    Perhaps(&'static str),
    /// A size or a count dividing a value with a unit.
    Divides(&'static str),
    /// A count or a factor.
    Count,
}

impl Taken {
    /// The suffix of the unit the place reads in.
    pub const fn suffix(self) -> Option<&'static str> {
        match self {
            Self::In(suffix)
            | Self::Scaled(suffix)
            | Self::Perhaps(suffix)
            | Self::Divides(suffix) => Some(suffix),
            Self::Count => None,
        }
    }

    /// Whether the place takes nothing but a size.
    pub const fn is_size(self) -> bool {
        matches!(self, Self::In(_) | Self::Scaled(_))
    }
}

/// What the places reading each parameter take it as.
pub type Places = BTreeMap<String, BTreeSet<Taken>>;

/// A product or quotient as the parser read it.
pub(super) struct Product {
    pub(super) value: Quantity,
    /// The token range of each factor, and whether it divides.
    pub(super) factors: Vec<(Range<usize>, bool)>,
}

/// `text` with the unit of `suffix` written after its whole plain value.
pub fn with_suffix(text: &str, suffix: &str) -> String {
    let single = is_literal(text) || super::tokens(text).is_ok_and(|tokens| one_primary(&tokens));
    if single {
        format!("{text} {suffix}")
    } else {
        format!("({text}) {suffix}")
    }
}

/// `parameters` with a number in place of every plain value, so one of them being 0 divides nothing by zero.
fn stand_ins(parameters: &[Parameter]) -> Vec<Parameter> {
    let mut stand_ins = parameters.to_vec();
    let values = Values::new(parameters);
    for (i, stand_in) in stand_ins.iter_mut().enumerate() {
        if values
            .value(&stand_in.name)
            .is_ok_and(|v| v.kind().is_none())
        {
            stand_in.expression.text = format!("1.{}", 37 + i);
        }
    }
    stand_ins
}

/// Reads `expression` in `parameters`, or with other plain values when it divides by zero there.
pub(super) fn read_anyway<T>(
    expression: &Expression,
    parameters: &[Parameter],
    read: impl Fn(Quantity, &Parser<'_, '_>) -> T,
) -> Option<T> {
    let parse = |parameters: &[Parameter]| {
        let values = Values::new(parameters);
        let read = parse_text(&expression.text, expression.units, &values)
            .ok()
            .map(|(value, parser)| read(value, &parser));
        read
    };
    parse(parameters).or_else(|| parse(&stand_ins(parameters)))
}

/// Adds what `expression` takes each parameter as, directly and through others, where its own plain value is taken as `whole`.
pub fn add_places(
    expression: &Expression,
    whole: Option<Taken>,
    parameters: &[Parameter],
    places: &mut Places,
) {
    let read = read_anyway(expression, parameters, |value, parser| {
        let whole = whole.filter(|_| value.is_plain());
        let names = parser.tokens.iter().enumerate();
        names
            .filter_map(|(at, (token, _))| match token {
                Token::Name(name) if !is_unit(name) => {
                    Some((name.clone(), taken_at(at, parser, whole)?))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    for (name, taken) in read.unwrap_or_default() {
        add_taken(&name, taken, parameters, places);
    }
}

/// Adds that parameter `name` is taken as `taken`, and what its expression then takes others as.
pub fn add_taken(name: &str, taken: Taken, parameters: &[Parameter], places: &mut Places) {
    if places.entry(name.to_owned()).or_default().insert(taken) {
        if let Some(parameter) = parameters.iter().find(|p| p.name == name) {
            add_places(&parameter.expression, Some(taken), parameters, places);
        }
    }
}

/// What the name at token `at` is taken as where the whole text is taken as `whole`, `None` when nothing says.
fn taken_at(at: usize, parser: &Parser<'_, '_>, whole: Option<Taken>) -> Option<Taken> {
    let adopted = parser
        .adopted
        .iter()
        .map(|(span, unit)| (span, parser.units.suffix(*unit)));
    let written = parser.written.iter().map(|(span, suffix)| (span, *suffix));
    // The innermost value a unit is given to holds the products that matter.
    let unit = adopted
        .chain(written)
        .filter(|(span, _)| span.contains(&at))
        .min_by_key(|(span, _)| span.len());
    let within = unit.map_or(parser.tokens.len(), |(span, _)| span.len());
    let mut products: Vec<(usize, &Product)> = parser
        .products
        .iter()
        .filter_map(|product| {
            let (first, last) = (product.factors.first()?, product.factors.last()?);
            let span = first.0.start..last.0.end;
            (span.contains(&at) && span.len() <= within).then_some((span.len(), product))
        })
        .collect();
    products.sort_by_key(|(len, _)| *len);

    let reads = |span: &Range<usize>| {
        parser.tokens[span.clone()]
            .iter()
            .any(|(t, _)| matches!(t, Token::Name(name) if !is_unit(name)))
    };
    let (mut divides, mut unsure, mut scaled) = (false, false, false);
    let mut value = Quantity::plain(1.0);
    for (_, product) in products {
        value = product.value;
        let own = |(span, _): &&(Range<usize>, bool)| span.contains(&at);
        divides ^= product.factors.iter().find(own).is_some_and(|f| f.1);
        unsure |= product.factors.iter().filter(|(s, _)| reads(s)).count() > 1;
        scaled |= product.factors.iter().any(|f| !own(&f) && !f.1);
    }
    let (power, unit_beside) = match (value.length, value.angle) {
        (0, angle) => (angle, Unit::Degree),
        (length, _) => (length, Unit::Millimeter),
    };
    if power > 0 && !divides {
        // With a unit the product would be an area.
        return Some(Taken::Count);
    }
    if power != 0 {
        let suffix = parser.units.suffix(unit_beside);
        return Some(if divides {
            Taken::Divides(suffix)
        } else {
            Taken::In(suffix)
        });
    }
    match unit.map(|(_, suffix)| Taken::In(suffix)).or(whole)? {
        Taken::In(suffix) | Taken::Scaled(suffix) if unsure || divides => {
            Some(Taken::Perhaps(suffix))
        }
        Taken::In(suffix) if scaled => Some(Taken::Scaled(suffix)),
        taken => Some(taken),
    }
}
