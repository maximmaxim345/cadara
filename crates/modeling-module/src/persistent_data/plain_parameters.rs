use super::{PersistentData, Step};
use crate::expression::{
    self, add_places, add_taken, parameter_value, with_suffix, Expression, Parameter, Places,
    Taken, Units,
};
use crate::number::Unit;
use crate::parameters::Parameters;
use std::borrow::Cow;
use std::collections::BTreeSet;

/// A table of parameters with the formulas reading it.
#[derive(Debug, Clone)]
pub struct Formulas<'a> {
    pub table: &'a Parameters,
    /// The parameters the table is read beside.
    pub outer: &'a [Parameter],
    /// The inputs reading the table, with their units.
    pub inputs: Vec<(Unit, &'a Expression)>,
    /// The parts reading the table beside their own.
    pub parts: Vec<InnerFormulas<'a>>,
}

/// The parameters and inputs of a part that reads the table of the assembly around it.
#[derive(Debug, Clone)]
pub struct InnerFormulas<'a> {
    pub table: Cow<'a, Parameters>,
    pub inputs: Vec<(Unit, &'a Expression)>,
}

/// A formula that may read a parameter.
#[derive(Clone, Copy)]
struct Reader<'a> {
    /// The unit of the input it gives, `None` for a parameter.
    unit: Option<Unit>,
    expression: &'a Expression,
    /// The table of the part it is in.
    part: Option<&'a Parameters>,
}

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
    /// The reads as a document in `units` shows them, for a part following the units of the assembly around it.
    #[must_use]
    pub fn shown_in(self, units: Units) -> Self {
        Self { units, ..self }
    }

    #[must_use]
    pub const fn units(&self) -> Units {
        self.units
    }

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

    /// The unit the formulas would take `parameter` in beside the parameters `scope`, in place of
    /// the one called `name`. `None` for a plain value nothing reads or that may be a count.
    #[must_use]
    pub fn unit_in_place(
        &self,
        name: Option<&str>,
        parameter: &Parameter,
        scope: &[Parameter],
    ) -> Option<Unit> {
        let evaluates = |unit: &Unit| parameter.expression.evaluate(*unit, scope).is_ok();
        if evaluates(&Unit::Count) {
            let places = self.places.get(name?)?;
            let sizes = places.iter().all(|taken| taken.is_size());
            return single(places).filter(|_| sizes).map(expression::unit_of);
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

    /// The parameters with the formulas reading them, beside `outer` and with `draft` in place of its step.
    #[must_use]
    pub fn formulas<'a>(&'a self, outer: &'a [Parameter], draft: Option<&'a Step>) -> Formulas<'a> {
        Formulas {
            table: &self.parameters,
            outer,
            inputs: self.inputs(draft).collect(),
            parts: vec![],
        }
    }

    /// What the formulas take each parameter as, read beside `outer` and with `draft` in place of its step.
    #[must_use]
    pub fn parameter_reads(&self, outer: &[Parameter], draft: Option<&Step>) -> ParameterReads {
        self.formulas(outer, draft).reads(self.units)
    }

    /// [`Formulas::fitting`] of the document's own formulas.
    #[must_use]
    pub fn fitting(
        &self,
        parameter: &Parameter,
        outer: &[Parameter],
        draft: Option<&Step>,
    ) -> Fitted {
        self.formulas(outer, draft).fitting(parameter)
    }
}

impl Formulas<'_> {
    /// What the formulas take each parameter as, in a document in `units`.
    #[must_use]
    pub fn reads(&self, units: Units) -> ParameterReads {
        let (places, scope) = self.places(self.table);
        ParameterReads {
            units,
            scope,
            places,
        }
    }

    /// What the formulas take each parameter as with the parameters `table`, and what they read.
    fn places(&self, table: &Parameters) -> (Places, Vec<Parameter>) {
        let scope = table.scoped(self.outer).into_owned();
        let mut places = Places::new();
        add_all(&self.inputs, table, &scope, &mut places);
        if self.parts.is_empty() {
            return (places, scope);
        }
        let values = table.as_outer();
        for part in &self.parts {
            let mut read = Places::new();
            add_all(
                &part.inputs,
                &part.table,
                &part.table.scoped(&values),
                &mut read,
            );
            read.retain(|name, _| part.table.iter().all(|own| own.name != *name));
            for (name, all) in read {
                for taken in all {
                    add_taken(&name, taken, &scope, &mut places);
                }
            }
        }
        (places, scope)
    }

    /// The expression to store for `parameter` typed now, with a note where that is not the text in the document's unit.
    ///
    /// Either every reader builds what a number means in the document's unit, or the note says how it is read.
    #[must_use]
    pub fn fitting(mut self, parameter: &Parameter) -> Fitted {
        // A part with a parameter of that name reads its own.
        let hides = |part: &InnerFormulas<'_>| part.table.iter().any(|p| p.name == parameter.name);
        self.parts.retain(|part| !hides(part));
        let typing = Typing {
            formulas: &self,
            parameter,
        };
        let scope = typing.table(&parameter.expression.text);
        let scope = scope.scoped(self.outer).into_owned();
        match parameter_value(&parameter.name, &scope) {
            Ok(value) if value.kind().is_some() => typing.with_a_unit(),
            Ok(value) => typing.plain(value.value),
            Err(_) => typing.kept(None),
        }
    }

    /// The formulas beside parameter `name`: the inputs and the other parameters, then those of each part.
    fn readers(&self, name: &str) -> Vec<Reader<'_>> {
        let mut readers = Vec::new();
        add_readers(&self.inputs, self.table, None, name, &mut readers);
        for part in &self.parts {
            let table = &*part.table;
            add_readers(&part.inputs, table, Some(table), name, &mut readers);
        }
        readers
    }

    /// What each of the [`readers`](Self::readers) gives with the parameters `table`.
    fn built(&self, table: &Parameters, name: &str) -> Vec<Built> {
        let scope = table.scoped(self.outer);
        let mut built = Vec::new();
        add_built(&self.inputs, table, &scope, name, &mut built);
        if !self.parts.is_empty() {
            let values = table.as_outer();
            for part in &self.parts {
                let scope = part.table.scoped(&values);
                add_built(&part.inputs, &part.table, &scope, name, &mut built);
            }
        }
        built
    }

    /// Whether `reader` takes parameter `name`, with the parameters `scope`, as nothing but what `allowed` says.
    fn takes_only(
        &self,
        reader: Reader<'_>,
        name: &str,
        scope: &[Parameter],
        allowed: &impl Fn(&Taken) -> bool,
    ) -> bool {
        let Some(part) = reader.part else {
            let mut places = Places::new();
            let read = places_in(
                reader.expression,
                reader.unit,
                Some(name),
                scope,
                &mut places,
            );
            return !read.iter().any(|n| n == name) || taken_only(&places, name, allowed);
        };
        let values = self.table.as_outer();
        let mut places = Places::new();
        let read = places_in(
            reader.expression,
            reader.unit,
            None,
            &part.scoped(&values),
            &mut places,
        );
        let mut outer = read
            .iter()
            .filter(|read| part.iter().all(|own| own.name != **read));
        outer.all(|read| {
            if read == name {
                return taken_only(&places, name, allowed);
            }
            let Some(parameter) = scope.iter().find(|p| p.name == *read) else {
                return true;
            };
            let mut through = Places::new();
            for taken in places.get(read).into_iter().flatten() {
                add_taken(read, *taken, scope, &mut through);
            }
            let inner = places_in(&parameter.expression, None, Some(name), scope, &mut through);
            !inner.iter().any(|n| n == name) || taken_only(&through, name, allowed)
        })
    }
}

/// Adds what `inputs` and the parameters of `table` take each parameter of `scope` as.
fn add_all(
    inputs: &[(Unit, &Expression)],
    table: &Parameters,
    scope: &[Parameter],
    places: &mut Places,
) {
    for (unit, expression) in inputs {
        add_places(expression, Some(whole(*unit, expression)), scope, places);
    }
    for parameter in table.iter() {
        add_places(&parameter.expression, None, scope, places);
    }
}

/// Adds `inputs` and the parameters of `table` but `name`, all in the part with the table `part`.
fn add_readers<'a>(
    inputs: &[(Unit, &'a Expression)],
    table: &'a Parameters,
    part: Option<&'a Parameters>,
    name: &str,
    readers: &mut Vec<Reader<'a>>,
) {
    let reader = |unit, expression| Reader {
        unit,
        expression,
        part,
    };
    readers.extend(inputs.iter().map(|(unit, e)| reader(Some(*unit), e)));
    let others = table.iter().filter(|p| p.name != name);
    readers.extend(others.map(|p| reader(None, &p.expression)));
}

/// Adds what `inputs` and the parameters of `table` but `name` give in `scope`.
fn add_built(
    inputs: &[(Unit, &Expression)],
    table: &Parameters,
    scope: &[Parameter],
    name: &str,
    built: &mut Vec<Built>,
) {
    built.extend(inputs.iter().map(|(unit, expression)| {
        let value = expression.evaluate(*unit, scope);
        value.map_or(Built::Fails, |value| Built::Size(value, None))
    }));
    let others = table.iter().filter(|p| p.name != name);
    built.extend(others.map(|p| {
        parameter_value(&p.name, scope).map_or(Built::Fails, |value| match value.kind() {
            None => Built::Plain,
            kind => Built::Size(value.value, kind),
        })
    }));
}

/// A parameter typed now, with all it is read beside.
struct Typing<'a> {
    formulas: &'a Formulas<'a>,
    parameter: &'a Parameter,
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
        let mut table = self.formulas.table.clone();
        table.set(Parameter {
            expression: Expression::new(text, self.parameter.expression.units),
            ..self.parameter.clone()
        });
        table
    }

    fn built(&self, text: &str) -> Vec<Built> {
        self.formulas.built(&self.table(text), &self.parameter.name)
    }

    /// What the readers take a plain number as, and what they read beside it.
    fn places(&self) -> (BTreeSet<Taken>, Vec<Parameter>) {
        let (mut places, scope) = self.formulas.places(&self.table(Self::PLAIN));
        let own = places.remove(&self.parameter.name);
        (own.unwrap_or_default(), scope)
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

        let meant = self.meant(kind, &scope, &as_typed, &as_size, as_number.as_deref());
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

    /// What each reader gives where the number is a size in the document's unit for `kind`, or the count or the size of another kind it takes.
    fn meant(
        &self,
        kind: Unit,
        scope: &[Parameter],
        as_typed: &[Built],
        as_size: &[Built],
        as_number: Option<&[Built]>,
    ) -> Vec<Option<Built>> {
        let name = &self.parameter.name;
        let units = self.parameter.expression.units;
        let other_kind = |unit| units.has_suffix(unit) && expression::unit_of(unit) != kind;
        let as_it_is =
            |taken: &Taken| *taken == Taken::Count || taken.suffix().is_some_and(other_kind);
        let meant = |(i, reader): (usize, Reader<'_>)| {
            if !as_size[i].fails() {
                Some(as_size[i])
            } else if self.formulas.takes_only(reader, name, scope, &as_it_is) {
                Some(as_typed[i])
            } else {
                as_number.map(|built| built[i])
            }
        };
        let readers = self.formulas.readers(name);
        readers.into_iter().enumerate().map(meant).collect()
    }

    /// The suffixes of the units for `kind` the readers were typed in beside the document's, or else its own.
    fn typed_in(&self, kind: Unit) -> Vec<&'static str> {
        let own = self.parameter.expression.units.suffix(kind);
        let readers = self.formulas.readers(&self.parameter.name);
        let units = readers.iter().map(|r| r.expression.units.suffix(kind));
        let units: BTreeSet<&'static str> = units.filter(|unit| *unit != own).collect();
        if units.is_empty() {
            vec![own]
        } else {
            units.into_iter().collect()
        }
    }
}

fn taken_only(places: &Places, name: &str, allowed: &impl Fn(&Taken) -> bool) -> bool {
    places.get(name).is_some_and(|p| p.iter().all(allowed))
}

/// Adds what `expression`, of an input of `unit`, takes each parameter as, and gives the names it reads, directly and through others but `past`.
fn places_in(
    expression: &Expression,
    unit: Option<Unit>,
    past: Option<&str>,
    scope: &[Parameter],
    places: &mut Places,
) -> Vec<String> {
    add_places(
        expression,
        unit.map(|u| whole(u, expression)),
        scope,
        places,
    );
    let mut read = expression::names(&expression.text);
    let mut next = 0;
    while let Some(through) = read.get(next).cloned() {
        next += 1;
        let parameter = scope.iter().find(|p| p.name == through);
        if let Some(parameter) = parameter.filter(|_| Some(&*through) != past) {
            add_places(&parameter.expression, None, scope, places);
            for name in expression::names(&parameter.expression.text) {
                if !read.contains(&name) {
                    read.push(name);
                }
            }
        }
    }
    read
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
