use super::{PersistentData, Step};
use crate::expression::{
    self, add_places, parameter_value, with_suffix, Expression, Parameter, Places, Taken, Units,
};
use crate::number::Unit;
use crate::parameters::Parameters;
use std::collections::BTreeSet;

/// What the formulas of a document take its parameters without a unit as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterReads {
    units: Units,
    scope: Vec<Parameter>,
    places: Places,
}

/// The expression to store for one typed into a Parameters row.
#[derive(Debug, Clone, PartialEq)]
pub struct Fitted {
    pub expression: Expression,
    /// What is done with the text, where that is not what the document's units say.
    pub note: Option<TypedNote>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TypedNote {
    /// The readers take a size, so the number got the unit with the suffix `unit`.
    Stored {
        text: String,
        unit: &'static str,
        /// The text giving what the number alone would, where it may be a count.
        count: Option<String>,
    },
    /// Every reader writes the unit with the suffix `unit` itself, so the number is converted to it.
    Converted { text: String, unit: &'static str },
    /// Readers typed in other units take the number `value` in the units with these suffixes.
    ReadAs {
        value: f64,
        units: Vec<&'static str>,
        /// No reader says for sure that it takes a size and not a count.
        perhaps: bool,
        /// The text every reader takes as the number in the document's unit.
        instead: Option<String>,
    },
    /// Readers can't take the unit typed, `value` without one is the same size in theirs.
    Size { value: f64, unit: &'static str },
    /// Readers can't take a unit at all.
    PlainOnly,
}

/// What a step input or a parameter gives.
#[derive(Debug, Clone, Copy)]
enum Built {
    Fails,
    /// A parameter without a unit, which its own readers judge.
    Plain,
    Size(f64, Option<&'static str>),
}

impl Built {
    const fn fails(self) -> bool {
        matches!(self, Self::Fails)
    }

    fn same(self, other: Self) -> bool {
        match (self, other) {
            (Self::Fails, other) | (other, Self::Fails) => other.fails(),
            (Self::Size(a, kind), Self::Size(b, other)) => {
                kind == other && (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
            }
            _ => true,
        }
    }
}

/// The suffix of the unit all of `places` read in.
fn single(places: &BTreeSet<Taken>) -> Option<&'static str> {
    let mut suffixes = places.iter().map(|taken| taken.suffix());
    let first = suffixes.next()??;
    suffixes.all(|s| s == Some(first)).then_some(first)
}

impl ParameterReads {
    /// The suffix of the unit a plain value of `parameter` is in.
    ///
    /// There is none where readers disagree or may take a count, and where nothing reads it since the units changed.
    fn suffix(&self, parameter: &Parameter) -> Option<&'static str> {
        parameter
            .expression
            .evaluate(Unit::Count, &self.scope)
            .ok()?;
        let Some(places) = self.places.get(&parameter.name) else {
            let typed_in = parameter.expression.units.length;
            return (typed_in == self.units.length).then(|| typed_in.suffix());
        };
        let sizes = places.iter().all(|taken| taken.is_size());
        single(places).filter(|_| sizes)
    }

    /// The suffix of the unit in which the plain value of `parameter` divides a size, where that is not the document's.
    #[must_use]
    pub fn read_as(&self, parameter: &Parameter) -> Option<&'static str> {
        let expression = &parameter.expression;
        let places = self.places.get(&parameter.name)?;
        let divides = places.iter().any(|t| matches!(t, Taken::Divides(_)));
        let plain = divides && expression.evaluate(Unit::Count, &self.scope).is_ok();
        single(places).filter(|suffix| plain && !self.units.has_suffix(suffix))
    }

    /// The parameters read, with those of the assembly around the part.
    #[must_use]
    pub fn scope(&self) -> &[Parameter] {
        &self.scope
    }

    /// The unit `parameter` shows in, `None` for a plain value that may be a count.
    #[must_use]
    pub fn unit(&self, parameter: &Parameter) -> Option<Unit> {
        if let Some(suffix) = self.suffix(parameter) {
            return Some(expression::unit_of(suffix));
        }
        let evaluates = |unit: &Unit| parameter.expression.evaluate(*unit, &self.scope).is_ok();
        if evaluates(&Unit::Count) {
            return None;
        }
        [Unit::Millimeter, Unit::Degree].into_iter().find(evaluates)
    }

    /// `parameter` with the unit its plain value is in written after it.
    #[must_use]
    pub fn with_unit(&self, parameter: &Parameter) -> Parameter {
        let mut with_unit = parameter.clone();
        if let Some(suffix) = self.suffix(parameter) {
            with_unit.expression.text = with_suffix(&parameter.expression.text, suffix);
        }
        with_unit
    }

    /// The text of `parameter` that means the same typed into its row now.
    #[must_use]
    pub fn text(&self, parameter: &Parameter) -> String {
        let text = parameter.expression.text_in(self.units, None, &self.scope);
        match self.suffix(parameter) {
            Some(suffix) if !self.units.has_suffix(suffix) => with_suffix(&text, suffix),
            _ => text,
        }
    }
}

impl PersistentData {
    /// The units and expressions of the step inputs, with `draft` in place of its step.
    pub fn inputs<'a>(
        &'a self,
        draft: Option<&'a Step>,
    ) -> impl Iterator<Item = (Unit, &'a Expression)> {
        let new_draft = draft.filter(|d| self.steps.iter().all(|s| s.id != d.id));
        self.steps
            .iter()
            .map(move |s| draft.filter(|d| d.id == s.id).unwrap_or(s))
            .chain(new_draft)
            .flat_map(|step| {
                step.live_expressions()
                    .map(|(input, expression)| (input.unit(&step.operation), expression))
            })
    }

    /// What the formulas take each parameter as, read beside `outer` and with `draft` in place of its step.
    #[must_use]
    pub fn parameter_reads(&self, outer: &[Parameter], draft: Option<&Step>) -> ParameterReads {
        self.reads_in(&self.parameters, outer, draft)
    }

    fn reads_in(
        &self,
        table: &Parameters,
        outer: &[Parameter],
        draft: Option<&Step>,
    ) -> ParameterReads {
        let scope = table.scoped(outer).into_owned();
        let mut places = Places::new();
        for (unit, expression) in self.inputs(draft) {
            add_places(
                expression,
                Some(whole(unit, expression)),
                &scope,
                &mut places,
            );
        }
        for parameter in table.iter() {
            add_places(&parameter.expression, None, &scope, &mut places);
        }
        ParameterReads {
            units: self.units,
            scope,
            places,
        }
    }

    /// The expression to store for `parameter` typed now, with a note where that is not the text in the document's unit.
    ///
    /// Either every reader builds what a number means in the document's unit, or the note says how it is read.
    #[must_use]
    pub fn fitting(
        &self,
        parameter: &Parameter,
        outer: &[Parameter],
        draft: Option<&Step>,
    ) -> Fitted {
        let typing = Typing {
            data: self,
            parameter,
            outer,
            draft,
        };
        let scope = typing.table(&parameter.expression.text);
        let scope = scope.scoped(outer).into_owned();
        match parameter_value(&parameter.name, &scope) {
            Ok(value) if value.kind().is_some() => typing.with_a_unit(),
            Ok(value) => typing.plain(value.value),
            Err(_) => typing.kept(None),
        }
    }

    /// The step inputs with their units, then the parameters of `table` beside `name`, which have none.
    fn readers<'a>(
        &'a self,
        table: &'a Parameters,
        draft: Option<&'a Step>,
        name: &'a str,
    ) -> Vec<(Option<Unit>, &'a Expression)> {
        let inputs = self.inputs(draft).map(|(unit, e)| (Some(unit), e));
        let others = table.iter().filter(|p| p.name != name);
        inputs
            .chain(others.map(|p| (None, &p.expression)))
            .collect()
    }

    /// What each of the [`readers`](Self::readers) gives with the parameters `table`.
    fn built(
        &self,
        table: &Parameters,
        outer: &[Parameter],
        draft: Option<&Step>,
        name: &str,
    ) -> Vec<Built> {
        let scope = table.scoped(outer);
        let inputs = self.inputs(draft).map(|(unit, expression)| {
            let value = expression.evaluate(unit, &scope);
            value.map_or(Built::Fails, |value| Built::Size(value, None))
        });
        let others = table.iter().filter(|p| p.name != name).map(|p| {
            parameter_value(&p.name, &scope).map_or(Built::Fails, |value| match value.kind() {
                None => Built::Plain,
                kind => Built::Size(value.value, kind),
            })
        });
        inputs.chain(others).collect()
    }
}

/// A parameter typed now, with all it is read beside.
struct Typing<'a> {
    data: &'a PersistentData,
    parameter: &'a Parameter,
    outer: &'a [Parameter],
    draft: Option<&'a Step>,
}

impl Typing<'_> {
    /// A plain number to see what the readers take one as.
    const PLAIN: &'static str = "1.37";

    fn fitted(&self, text: &str, note: Option<TypedNote>) -> Fitted {
        Fitted {
            expression: Expression::new(text, self.parameter.expression.units),
            note,
        }
    }

    fn kept(&self, note: Option<TypedNote>) -> Fitted {
        self.fitted(&self.parameter.expression.text, note)
    }

    /// The parameters with `text` typed.
    fn table(&self, text: &str) -> Parameters {
        let mut table = self.data.parameters.clone();
        table.set(Parameter {
            expression: Expression::new(text, self.parameter.expression.units),
            ..self.parameter.clone()
        });
        table
    }

    fn built(&self, text: &str) -> Vec<Built> {
        let name = &self.parameter.name;
        self.data
            .built(&self.table(text), self.outer, self.draft, name)
    }

    /// What the readers take a plain number as, and what they read beside it.
    fn places(&self) -> (BTreeSet<Taken>, Vec<Parameter>) {
        let table = self.table(Self::PLAIN);
        let reads = self.data.reads_in(&table, self.outer, self.draft);
        let places = reads.places.get(&self.parameter.name).cloned();
        (places.unwrap_or_default(), reads.scope)
    }

    /// The text to store for one with a unit, which older formulas may not take.
    fn with_a_unit(&self) -> Fitted {
        let typed = &self.parameter.expression;
        let (as_typed, plain) = (self.built(&typed.text), self.built(Self::PLAIN));
        let breaks = |built: &[Built]| {
            let mut both = built.iter().zip(&plain);
            both.any(|(a, b)| a.fails() && !b.fails())
        };
        if !breaks(&as_typed) {
            return self.kept(None);
        }
        // A plain number must not change what already builds with the unit.
        let fits = |text: &str| {
            let built = self.built(text);
            let mut both = built.iter().zip(&as_typed);
            !breaks(&built) && both.all(|(a, b)| b.fails() || a.same(*b))
        };
        let (places, _) = self.places();
        let sizes = places.iter().all(|taken| taken.is_size());
        if let Some(unit) = single(&places) {
            let size = typed.evaluate(expression::unit_of(unit), &[]).ok();
            let value = size.map(|size| rounded(size / expression::unit_factor(unit)));
            if let Some(value) = value.filter(|v| fits(&v.to_string())) {
                return if sizes {
                    self.fitted(&value.to_string(), None)
                } else {
                    self.kept(Some(TypedNote::Size { value, unit }))
                };
            }
            let stripped = expression::without_suffix(&typed.text, unit);
            if let Some(text) = stripped.filter(|text| sizes && fits(text)) {
                return self.fitted(&text, None);
            }
        }
        self.kept(Some(TypedNote::PlainOnly))
    }

    /// The text to store for one without a unit, of which `value` is the number.
    fn plain(&self, value: f64) -> Fitted {
        let typed = &self.parameter.expression;
        let (places, scope) = self.places();
        let sizes = places.iter().all(|taken| taken.is_size());
        let units: BTreeSet<&'static str> = places.iter().filter_map(|t| t.suffix()).collect();
        let foreign = |unit: &&'static str| !typed.units.has_suffix(unit);
        let foreign: Vec<&'static str> = units.iter().copied().filter(foreign).collect();
        let kind = foreign.first().or_else(|| units.first());
        let kind = kind.map_or(Unit::Millimeter, |unit| expression::unit_of(unit));
        let own = typed.units.suffix(kind);
        let with_unit = with_suffix(&typed.text, own);
        let number = if let [unit] = foreign[..] {
            let factor = expression::unit_factor(own) / expression::unit_factor(unit);
            Some(rounded(value * factor).to_string())
        } else {
            None
        };
        let as_typed = self.built(&typed.text);
        let as_size = self.built(&with_unit);
        let as_number = number.as_deref().map(|text| self.built(text));

        let meant = self.meant(&scope, &as_typed, &as_size, as_number.as_deref());
        let right = |built: &[Built]| {
            let mut both = built.iter().zip(&meant);
            both.all(|(built, meant)| meant.is_some_and(|meant| built.same(meant)))
        };
        // A formula that fails for another reason, like a zero elsewhere, still takes its unit.
        let unknown = !foreign.is_empty() && as_typed.iter().any(|built| built.fails());
        if right(&as_typed) && !unknown {
            return self.kept(None);
        }

        let mut both = as_typed.iter().zip(&as_size);
        let breaks = both.any(|(a, b)| a.fails() && !b.fails());
        let size_fits = typed.is_plain() && right(&as_size);
        let number = number.filter(|_| typed.is_plain() && as_number.is_some_and(|b| right(&b)));
        if size_fits && (sizes || breaks) {
            let scaled = places.iter().any(|t| matches!(t, Taken::Scaled(_)));
            let count = match foreign[..] {
                [unit] if scaled => Some(with_suffix(&typed.text, unit)),
                _ => None,
            };
            let count = count.filter(|text| {
                let mut both = self.built(text).into_iter().zip(&as_typed);
                both.all(|(a, b)| a.same(*b))
            });
            let note = TypedNote::Stored {
                text: with_unit.clone(),
                unit: own,
                count,
            };
            return self.fitted(&with_unit, Some(note));
        }
        if let ([unit], Some(text), true) = (&foreign[..], &number, sizes) {
            let note = TypedNote::Converted {
                text: text.clone(),
                unit,
            };
            return self.fitted(text, Some(note));
        }
        let certain = |taken: &Taken| {
            taken.is_size() && taken.suffix().is_some_and(|unit| foreign.contains(&unit))
        };
        self.kept(Some(TypedNote::ReadAs {
            value,
            perhaps: !places.iter().any(certain),
            instead: size_fits.then_some(with_unit).or(number),
            units: if foreign.is_empty() {
                self.typed_in(kind)
            } else {
                foreign
            },
        }))
    }

    /// What each reader gives where the number is a size in the document's unit, or the count it only takes.
    fn meant(
        &self,
        scope: &[Parameter],
        as_typed: &[Built],
        as_size: &[Built],
        as_number: Option<&[Built]>,
    ) -> Vec<Option<Built>> {
        let name = &self.parameter.name;
        let readers = self.data.readers(&self.data.parameters, self.draft, name);
        let meant = |(i, (unit, expression)): (usize, (Option<Unit>, &Expression))| {
            if !as_size[i].fails() {
                Some(as_size[i])
            } else if counts_in(expression, unit, name, scope) {
                Some(as_typed[i])
            } else {
                as_number.map(|built| built[i])
            }
        };
        readers.into_iter().enumerate().map(meant).collect()
    }

    /// The suffixes of the units for `kind` the readers were typed in beside the document's, or else its own.
    fn typed_in(&self, kind: Unit) -> Vec<&'static str> {
        let own = self.parameter.expression.units.suffix(kind);
        let name = &self.parameter.name;
        let readers = self.data.readers(&self.data.parameters, self.draft, name);
        let units = readers.iter().map(|(_, e)| e.units.suffix(kind));
        let units: BTreeSet<&'static str> = units.filter(|unit| *unit != own).collect();
        if units.is_empty() {
            vec![own]
        } else {
            units.into_iter().collect()
        }
    }
}

/// Whether `expression`, of an input of `unit`, reads parameter `name` nowhere but as a count.
fn counts_in(expression: &Expression, unit: Option<Unit>, name: &str, scope: &[Parameter]) -> bool {
    let mut places = Places::new();
    add_places(
        expression,
        unit.map(|u| whole(u, expression)),
        scope,
        &mut places,
    );
    let mut read = expression::names(&expression.text);
    let mut next = 0;
    while let Some(through) = read.get(next).cloned() {
        next += 1;
        if let Some(parameter) = scope.iter().find(|p| p.name == through && p.name != name) {
            add_places(&parameter.expression, None, scope, &mut places);
            let more = expression::names(&parameter.expression.text);
            for name in more {
                if !read.contains(&name) {
                    read.push(name);
                }
            }
        }
    }
    let places = places.get(name);
    !read.iter().any(|n| n == name)
        || places.is_some_and(|p| p.iter().all(|taken| *taken == Taken::Count))
}

/// What an input of `unit` takes the plain value of `expression` as.
const fn whole(unit: Unit, expression: &Expression) -> Taken {
    match unit {
        Unit::Millimeter | Unit::Degree => Taken::In(expression.units.suffix(unit)),
        Unit::Count | Unit::Percent | Unit::Turns | Unit::Factor => Taken::Count,
    }
}

/// `value` without float noise, like 17.779999999999998 for 0.7 in.
fn rounded(value: f64) -> f64 {
    (value * 1e12).round() / 1e12
}
