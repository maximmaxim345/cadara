//! What a value typed into a Parameters row after a switch of units is stored and shown as
//! (`docs/specs/design-panel.md` section 9).

use modeling_module::expression::{
    parameter_value, AngleUnit, Expression, LengthUnit, Parameter, Units,
};
use modeling_module::number::{Input, Number, Unit};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    Fitted, Formulas, InnerFormulas, ModelingTransaction, PersistentData, TypedNote,
};
use module::DataSection;
use std::borrow::Cow;
use uuid::Uuid;

mod common;
use common::{add, cube};

const EXTRUDE: u128 = 2;
const SECOND_EXTRUDE: u128 = 4;
const PATTERN: u128 = 5;

const METRIC: Units = Units {
    length: LengthUnit::Millimeter,
    angle: AngleUnit::Degree,
};
const INCHES: Units = Units {
    length: LengthUnit::Inch,
    angle: AngleUnit::Radian,
};

/// What the formulas of a shape take its parameter `w` as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taken {
    Size,
    /// A size or a count, the formula does not say which.
    Either,
    Count,
}

/// A way to read the parameter `w`.
struct Shape {
    /// What `w` holds before the switch.
    start: &'static str,
    parameters: &'static [(&'static str, &'static str)],
    /// The formulas typed before the switch.
    before: &'static [(Unit, &'static str)],
    /// One typed after it.
    after: Option<&'static str>,
    /// Its value carries a unit without one after `w`. An older switch wrote no unit into such a
    /// formula, so its plain numbers count in the new unit since.
    carries_unit: bool,
    taken: Taken,
    /// The values the formulas give where those typed before the switch take `w` as `x` and the
    /// ones after it as `y`, in millimeters or degrees, a plain number being `unit` before the switch.
    values: fn(x: f64, y: f64, unit: f64) -> Vec<f64>,
}

const SHAPE: Shape = Shape {
    start: "3",
    carries_unit: false,
    parameters: &[],
    before: &[],
    after: None,
    taken: Taken::Size,
    values: |x, _, _| vec![x],
};

const SHAPES: &[Shape] = &[
    Shape {
        before: &[(Unit::Millimeter, "w")],
        ..SHAPE
    },
    Shape {
        before: &[(Unit::Millimeter, "w / 2")],
        values: |x, _, _| vec![x / 2.0],
        ..SHAPE
    },
    Shape {
        before: &[(Unit::Millimeter, "2 * w")],
        values: |x, _, _| vec![2.0 * x],
        ..SHAPE
    },
    Shape {
        parameters: &[("k", "4")],
        before: &[(Unit::Millimeter, "w * k")],
        taken: Taken::Either,
        values: |x, _, _| vec![x * 4.0],
        ..SHAPE
    },
    Shape {
        parameters: &[("k", "4")],
        before: &[(Unit::Millimeter, "w / k")],
        taken: Taken::Either,
        values: |x, _, _| vec![x / 4.0],
        ..SHAPE
    },
    Shape {
        parameters: &[("k", "4")],
        before: &[(Unit::Millimeter, "w / k * 10")],
        taken: Taken::Either,
        values: |x, _, _| vec![x / 4.0 * 10.0],
        ..SHAPE
    },
    Shape {
        before: &[(Unit::Millimeter, "w + 5")],
        values: |x, _, unit| vec![x + 5.0 * unit],
        ..SHAPE
    },
    Shape {
        before: &[(Unit::Millimeter, "w + 5 mm")],
        values: |x, _, _| vec![x + 5.0],
        ..SHAPE
    },
    Shape {
        before: &[(Unit::Millimeter, "w * 5")],
        values: |x, _, _| vec![x * 5.0],
        ..SHAPE
    },
    Shape {
        before: &[(Unit::Millimeter, "(w - 1) * 12")],
        values: |x, _, unit| vec![(x - unit) * 12.0],
        ..SHAPE
    },
    Shape {
        before: &[(Unit::Millimeter, "600 / w")],
        taken: Taken::Either,
        values: |x, _, unit| vec![600.0 / (x / unit) * unit],
        ..SHAPE
    },
    // Beside a value with a unit.
    Shape {
        start: "3 mm",
        parameters: &[("k", "4 mm")],
        before: &[(Unit::Millimeter, "w / k * 10")],
        values: |x, _, unit| vec![x / 4.0 * 10.0 * unit],
        ..SHAPE
    },
    Shape {
        parameters: &[("k", "4 mm")],
        before: &[(Unit::Millimeter, "k / w * 10")],
        carries_unit: true,
        taken: Taken::Either,
        values: |x, _, unit| vec![4.0 / x * 10.0 * unit],
        ..SHAPE
    },
    Shape {
        start: "3 mm",
        parameters: &[("k", "4 mm")],
        before: &[(Unit::Millimeter, "k / w * 10")],
        taken: Taken::Either,
        values: |x, _, unit| vec![4.0 / x * 10.0 * unit],
        ..SHAPE
    },
    Shape {
        before: &[(Unit::Millimeter, "30 mm / w")],
        carries_unit: true,
        taken: Taken::Either,
        values: |x, _, unit| vec![30.0 / (x / unit)],
        ..SHAPE
    },
    Shape {
        before: &[(Unit::Millimeter, "w * 5 mm")],
        taken: Taken::Count,
        values: |x, _, unit| vec![x / unit * 5.0],
        ..SHAPE
    },
    // Read through another parameter, by a step and by none.
    Shape {
        parameters: &[("half", "w / 2 + 1")],
        before: &[(Unit::Millimeter, "half")],
        values: |x, _, unit| vec![x / 2.0 + unit],
        ..SHAPE
    },
    Shape {
        parameters: &[("total", "w + 3 mm")],
        before: &[(Unit::Millimeter, "total")],
        values: |x, _, _| vec![x + 3.0],
        ..SHAPE
    },
    Shape {
        parameters: &[("half", "w / 2"), ("total", "half + 3 mm")],
        values: |x, _, _| vec![x / 2.0 + 3.0],
        ..SHAPE
    },
    Shape {
        before: &[(Unit::Count, "w")],
        taken: Taken::Count,
        ..SHAPE
    },
    Shape {
        before: &[(Unit::Degree, "w")],
        ..SHAPE
    },
    // Two formulas, one from each side of the switch.
    Shape {
        before: &[(Unit::Millimeter, "w")],
        after: Some("w / 2"),
        values: |x, y, _| vec![x, y / 2.0],
        ..SHAPE
    },
    Shape {
        start: "3",
        carries_unit: false,
        parameters: &[("k", "4")],
        before: &[(Unit::Millimeter, "w * k")],
        after: Some("w"),
        taken: Taken::Either,
        values: |x, y, _| vec![x * 4.0, y],
    },
];

/// The values typed into the row of `w`, with their number and the millimeters of their unit.
const TYPED: [(&str, f64, Option<f64>); 9] = [
    ("2", 2.0, None),
    ("-2", -2.0, None),
    ("1/2", 0.5, None),
    ("-1 1/2", -1.5, None),
    ("1 + 1", 2.0, None),
    ("2 in", 2.0, Some(25.4)),
    ("2 mm", 2.0, Some(1.0)),
    ("3/8 in", 0.375, Some(25.4)),
    ("1 1/2\"", 1.5, Some(25.4)),
];

impl Shape {
    const fn unit(&self) -> Unit {
        match self.before {
            [(unit, _), ..] => *unit,
            [] => Unit::Millimeter,
        }
    }

    /// A part with these formulas, typed in `old` units and switched to `new`.
    ///
    /// `rewritten` switches as the app did before it kept formulas: with the old units written
    /// into every text, which then counts as typed in the new ones.
    fn part(&self, old: Units, new: Units, rewritten: bool) -> PersistentData {
        let parameters: Vec<(&str, &str)> = std::iter::once(("w", self.start))
            .chain(self.parameters.iter().copied())
            .collect();
        part_with(&parameters, self.before, self.after, old, new, rewritten)
    }
}

/// A part whose `parameters` are read by formulas typed `before` a switch of units and one typed `after` it.
fn part_with(
    parameters: &[(&str, &str)],
    before: &[(Unit, &str)],
    after: Option<&str>,
    old: Units,
    new: Units,
    rewritten: bool,
) -> PersistentData {
    {
        let typed: Vec<Parameter> = parameters
            .iter()
            .map(|(name, text)| Parameter {
                expression: Expression::new(*text, old),
                ..Parameter::new(*name, *text)
            })
            .collect();
        let switched = |expression: &Expression, unit: Option<Unit>| {
            if rewritten {
                Expression::new(expression.text_in(new, unit, &typed), new)
            } else {
                expression.clone()
            }
        };
        let mut part = PersistentData::default();
        cube(&mut part, 0.0, 1);
        cube(&mut part, 5.0, SECOND_EXTRUDE - 1);
        add(
            &mut part,
            PATTERN,
            ModelingOperation::Pattern(Pattern::Circular {
                source: PatternSource::default(),
                axis: Axis::world(WorldAxis::Z),
                count: 2,
                angle: 1.0,
            }),
        );
        for parameter in &typed {
            part.apply(ModelingTransaction::SetParameter(Parameter {
                expression: switched(&parameter.expression, None),
                ..parameter.clone()
            }));
        }
        let read = |part: &mut PersistentData, step, number, expression| {
            part.apply(ModelingTransaction::SetExpression {
                step_id: Uuid::from_u128(step),
                input: Input::Number(number),
                expression: Some(expression),
                settled: None,
            });
        };
        for (unit, text) in before {
            let (step, number) = match unit {
                Unit::Count => (PATTERN, Number::Count),
                Unit::Degree => (PATTERN, Number::Angle),
                _ => (EXTRUDE, Number::Depth),
            };
            let expression = switched(&Expression::new(*text, old), Some(*unit));
            read(&mut part, step, number, expression);
        }
        part.apply(ModelingTransaction::SetUnits(new));
        if let Some(text) = after {
            let expression = Expression::new(text, new);
            read(&mut part, SECOND_EXTRUDE, Number::Depth, expression);
        }
        part
    }
}

fn w(part: &PersistentData) -> &Parameter {
    part.parameters().iter().find(|p| p.name == "w").unwrap()
}

/// What the model gets from the formulas of `part`, or from its last parameter while no step
/// reads any. `None` when one fails.
fn model(part: &PersistentData) -> Option<Vec<f64>> {
    let scope = part.parameters();
    let values: Option<Vec<f64>> = part
        .inputs(None)
        .map(|(unit, expression)| expression.evaluate(unit, scope).ok())
        .collect();
    let values = values?;
    if values.is_empty() {
        let last = scope.iter().last()?;
        return Some(vec![last
            .expression
            .evaluate(Unit::Millimeter, scope)
            .ok()?]);
    }
    Some(values)
}

/// The size the row of `w` shows, `None` where it shows a plain number.
fn row(part: &PersistentData) -> Option<f64> {
    let reads = part.parameter_reads(&[], None);
    let unit = reads.unit(w(part))?;
    let shown = reads.with_unit(w(part)).expression;
    Some(shown.evaluate(unit, part.parameters()).unwrap())
}

/// Types `text` into the row of `w` of `part` and gives what the row stores and notes.
fn type_into(part: &mut PersistentData, text: &str) -> Fitted {
    let typed = Parameter {
        expression: Expression::new(text, part.units()),
        ..w(part).clone()
    };
    let fitted = part.fitting(&typed, &[], None);
    part.apply(ModelingTransaction::SetParameter(Parameter {
        expression: fitted.expression.clone(),
        ..typed
    }));
    fitted
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0)
}

fn close(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(*a, *b))
}

/// Every way to read a parameter builds the size that was typed, or a line says how it is read.
///
/// A number is a size in the document's units, and a count where a formula takes only that.
#[test]
fn the_model_gets_the_size_typed_or_a_line_says_how_it_is_read() {
    let mut wrong = vec![];
    for (old, new) in [(METRIC, INCHES), (INCHES, METRIC)] {
        for shape in SHAPES {
            for rewritten in [false, true] {
                let part = shape.part(old, new, rewritten);
                let unit = shape.unit();
                let to = new.factor(unit);
                let from = if rewritten && shape.carries_unit {
                    to
                } else {
                    old.factor(unit)
                };
                let start = 3.0 * if shape.start == "3" { from } else { 1.0 };
                let name = format!(
                    "{:?} {:?} {:?} to {:?}, rewritten {rewritten}",
                    shape.parameters, shape.before, old.length, new.length
                );
                let mut check = |case: &str, part: &PersistentData, before: f64, after: f64| {
                    let expected = (shape.values)(before, after, from);
                    let model = model(part);
                    // A row names a size only where every formula takes that one.
                    let row = row(part);
                    let row_fits = row.is_none_or(|row| close(&[row, row], &[before, after]));
                    if !row_fits || !model.as_ref().is_some_and(|m| close(m, &expected)) {
                        wrong.push(format!(
                            "{name}, {case}: model {model:?} not {expected:?}, row {row:?} for \
                             {before} and {after}"
                        ));
                    }
                    row
                };
                let plain = shape.start == "3";
                if shape.after.is_none() && !(rewritten && shape.carries_unit) {
                    let row = check("switched", &part, start, start);
                    let shows = !plain || shape.taken == Taken::Size;
                    assert_eq!(row.is_some(), shows, "{name}");
                }
                for (text, number, typed_unit) in TYPED {
                    let mut part = part.clone();
                    let Fitted { expression, note } = type_into(&mut part, text);
                    let case = format!("{text} stored {:?}, {note:?}", expression.text);
                    let size = number * typed_unit.unwrap_or(to);
                    let mut instead = None;
                    match &note {
                        None if typed_unit.is_none() && shape.taken == Taken::Count => {
                            check(&case, &part, number * from, number * from);
                        }
                        None | Some(TypedNote::Stored { .. } | TypedNote::Converted { .. }) => {
                            let row = check(&case, &part, size, size);
                            assert!(row.is_some() || from == to, "{name}, {case}");
                        }
                        Some(TypedNote::ReadAs {
                            units,
                            instead: text,
                            ..
                        }) => {
                            assert_eq!(units[..], [old.suffix(unit)], "{name}, {case}");
                            assert!(typed_unit.is_none(), "{name}, {case}");
                            check(&case, &part, number * from, number * to);
                            instead.clone_from(text);
                        }
                        Some(TypedNote::Size { value, .. }) => {
                            assert_eq!(model(&part), None, "{name}, {case}");
                            instead = Some(value.to_string());
                        }
                        Some(TypedNote::PlainOnly) => {
                            assert_eq!(model(&part), None, "{name}, {case}");
                        }
                    }
                    if let Some(TypedNote::Stored {
                        count: Some(count), ..
                    }) = &note
                    {
                        let mut part = part.clone();
                        type_into(&mut part, count);
                        check(
                            &format!("then {count}"),
                            &part,
                            number * from,
                            number * from,
                        );
                    }
                    // What a note says to type instead gives the size it was typed for.
                    if let Some(text) = instead {
                        type_into(&mut part, &text);
                        check(&format!("{case}, then {text}"), &part, size, size);
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Random numbers, the same on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 33).unwrap() % end
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

/// A formula as someone means it: every number is one in the unit the document had, `w` the parameter typed.
#[derive(Debug, Clone)]
enum Formula {
    Parameter(usize),
    /// A number with the millimeters of its unit.
    Number(f64, Option<(&'static str, f64)>),
    Two(char, Box<Self>, Box<Self>),
}

impl Formula {
    fn random(random: &mut Random, parameters: usize, depth: usize) -> Self {
        if depth == 0 || random.below(4) == 0 {
            return if random.below(5) < 3 {
                Self::Parameter(random.below(parameters))
            } else {
                let unit = random.pick(&[None, None, Some(("mm", 1.0)), Some(("in", 25.4))]);
                Self::Number(random.pick(&[1.0, 2.0, 5.0, 10.0]), unit)
            };
        }
        let operator = random.pick(&['+', '-', '*', '/', '*', '/']);
        let mut side = || Box::new(Self::random(random, parameters, depth - 1));
        Self::Two(operator, side(), side())
    }

    fn reads(&self, parameter: usize) -> bool {
        match self {
            Self::Parameter(i) => *i == parameter,
            Self::Number(..) => false,
            Self::Two(_, a, b) => a.reads(parameter) || b.reads(parameter),
        }
    }

    fn has_unit(&self) -> bool {
        match self {
            Self::Parameter(_) => false,
            Self::Number(_, unit) => unit.is_some(),
            Self::Two(_, a, b) => a.has_unit() || b.has_unit(),
        }
    }

    fn text(&self, names: &[&str]) -> String {
        match self {
            Self::Parameter(i) => names[*i].to_owned(),
            Self::Number(number, None) => number.to_string(),
            Self::Number(number, Some((unit, _))) => format!("{number} {unit}"),
            Self::Two(operator, a, b) => {
                let sum = |f: &Self| matches!(f, Self::Two('+' | '-', ..));
                let group = |f: &Self, group: bool| {
                    let text = f.text(names);
                    if group {
                        format!("({text})")
                    } else {
                        text
                    }
                };
                let product = matches!(operator, '*' | '/');
                let left = group(a, product && sum(a));
                let last = matches!(**b, Self::Two(..)) && *operator != '+' || product && sum(b);
                let unit = *operator == '/' && matches!(**b, Self::Number(_, Some(_)));
                format!("{left} {operator} {}", group(b, last || unit))
            }
        }
    }

    /// The value where every size is a number of the unit of `unit` millimeters.
    fn value(&self, parameters: &[f64], unit: f64) -> f64 {
        match self {
            Self::Parameter(i) => parameters[*i],
            Self::Number(number, size) => size.map_or(*number, |(_, mm)| number * mm / unit),
            Self::Two(operator, a, b) => {
                let (a, b) = (a.value(parameters, unit), b.value(parameters, unit));
                match operator {
                    '+' => a + b,
                    '-' => a - b,
                    '*' => a * b,
                    // No size, also where it is divided by again.
                    _ if b == 0.0 => f64::NAN,
                    _ => a / b,
                }
            }
        }
    }
}

/// The rule of the Parameters rows: the size that is built is the one the typed number means in the
/// document's unit, or a line under the field says how it is read.
///
/// The sizes are calculated here without the app's formulas, as plain numbers in the unit the
/// document had. Only where a size typed for `w` makes a formula with units fail is it a count,
/// which means the number alone.
#[test]
fn random_formulas_build_the_size_typed_or_a_line_says_how_it_is_read() {
    const NAMES: [&str; 4] = ["w", "k", "j", "h"];
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let (mut cases, mut noted, mut wrong) = (0, 0, vec![]);
    while cases < 6000 {
        let (old, new) = random.pick(&[(METRIC, INCHES), (INCHES, METRIC)]);
        let (from, to) = (old.length.millimeters(), new.length.millimeters());
        let mut texts: Vec<String> = vec![];
        let mut values = vec![];
        for number in [3.0, 4.0, 20.0] {
            let unit = random.pick(&[None, None, Some(("mm", 1.0)), Some(("in", 25.4))]);
            let formula = Formula::Number(number, unit);
            texts.push(formula.text(&NAMES));
            values.push(formula.value(&[], from));
        }
        let parameters = 2 + random.below(2);
        // Some formulas read `w` through another parameter.
        let through = (random.below(3) == 0).then(|| Formula::random(&mut random, parameters, 2));
        let through = through.filter(|f| f.reads(0) && parameters == 3);
        let formula = Formula::random(
            &mut random,
            if through.is_some() { 4 } else { parameters },
            3,
        );
        if !formula.reads(0) && !(formula.reads(3) && through.is_some()) {
            continue;
        }
        let depth = |w: f64| {
            let mut values = values.clone();
            values[0] = w;
            if let Some(through) = &through {
                values.push(through.value(&values, from));
            }
            formula.value(&values, from) * from
        };
        texts.truncate(3);
        if let Some(through) = &through {
            texts.push(through.text(&NAMES));
        }
        let named: Vec<(&str, &str)> = NAMES
            .into_iter()
            .zip(texts.iter().map(String::as_str))
            .collect();
        let text = formula.text(&NAMES);
        let before = [(Unit::Millimeter, text.as_str())];
        let part = part_with(&named, &before, None, old, new, false);
        let Some(built) = model(&part) else {
            continue;
        };
        let start = depth(values[0]);
        if !start.is_finite() || start.abs() > 1e6 {
            continue;
        }
        assert!(
            same(built[0], start),
            "{named:?} {text}: {built:?} not {start}"
        );

        let (typed, number, unit) = random.pick(&TYPED);
        let size = number * unit.unwrap_or(to) / from;
        let (meant, alone) = (depth(size), depth(number));
        let usable = |value: f64| value.is_finite() && value.abs() < 1e6;
        if !usable(meant) || !usable(alone) {
            continue;
        }
        cases += 1;
        let mut after = part.clone();
        let Fitted { expression, note } = type_into(&mut after, typed);
        noted += usize::from(note.is_some());
        let depth_built = |part: &PersistentData| model(part).map(|built| built[0]);
        let gives =
            |part: &PersistentData, size: f64| depth_built(part).is_some_and(|b| same(b, size));
        let instead = |text: &str| {
            let mut part = after.clone();
            type_into(&mut part, text);
            gives(&part, meant)
        };
        // A line is also right where nothing is built, or only the other parameter fails.
        let depth_fails = depth_built(&after).is_none();
        let fails = depth_fails || parameter_value("h", after.parameters()).is_err();
        let fits = match &note {
            None => {
                let mut with_unit = part.clone();
                with_unit.apply(ModelingTransaction::SetParameter(Parameter {
                    expression: Expression::new(format!("({typed}) {}", new.length.suffix()), new),
                    ..w(&part).clone()
                }));
                let units = formula.has_unit()
                    || through.as_ref().is_some_and(Formula::has_unit)
                    || texts[1..].iter().any(|text| text.contains(' '));
                let count = unit.is_none() && units && model(&with_unit).is_none();
                gives(&after, meant) || count && gives(&after, alone)
            }
            Some(TypedNote::Stored { .. } | TypedNote::Converted { .. }) => gives(&after, meant),
            Some(TypedNote::ReadAs {
                units,
                instead: text,
                ..
            }) => {
                units[..] == [old.length.suffix()]
                    && (depth_fails || gives(&after, alone))
                    && text.as_deref().is_none_or(instead)
            }
            Some(TypedNote::Size { value, .. }) => fails && instead(&value.to_string()),
            Some(TypedNote::PlainOnly) => fails,
        };
        // The row agrees where it names a size.
        let row_fits =
            depth_fails || row(&after).is_none_or(|row| gives(&after, depth(row / from)));
        if !fits || !row_fits {
            wrong.push(format!(
                "{named:?} depth {text}, {:?} to {:?}: {typed} stored {:?}, \
                 {note:?}, built {:?}, meant {meant}, alone {alone}, row {:?}",
                old.length,
                new.length,
                expression.text,
                depth_built(&after),
                row(&after)
            ));
        }
    }
    println!("{noted} of {cases} cases have a line");
    assert!(
        wrong.is_empty(),
        "{} of {cases} cases are wrong:\n{}",
        wrong.len(),
        wrong[..wrong.len().min(25)].join("\n")
    );
}

/// A cube in inches whose depth reads `depth`, typed in `typed_in`.
fn part(parameters: &[(&str, &str)], depth: &str, typed_in: Units) -> PersistentData {
    let mut part = PersistentData::default();
    cube(&mut part, 0.0, 1);
    for (name, text) in parameters {
        part.apply(ModelingTransaction::SetParameter(Parameter::new(
            *name, *text,
        )));
    }
    part.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(EXTRUDE),
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new(depth, typed_in)),
        settled: None,
    });
    part.apply(ModelingTransaction::SetUnits(INCHES));
    part
}

#[test]
fn a_number_shows_the_unit_its_readers_take() {
    let shown = |parameters: &[(&str, &str)], depth: &str| {
        let part = part(parameters, depth, METRIC);
        let reads = part.parameter_reads(&[], None);
        let parameter = part.parameters().iter().next().unwrap();
        let with_unit = reads.with_unit(parameter).expression.text;
        [with_unit, reads.text(parameter)]
    };
    assert_eq!(shown(&[("w", "30")], "w"), ["30 mm", "30 mm"]);
    assert_eq!(shown(&[("w", "-30")], "w"), ["-30 mm", "-30 mm"]);
    assert_eq!(shown(&[("w", "30")], "w * 5 mm"), ["30", "30"]);
    assert_eq!(shown(&[("w", "30"), ("n", "4")], "w * n"), ["30", "30"]);
    assert_eq!(shown(&[("w", "30"), ("n", "4")], "w / n"), ["30", "30"]);
    // Nothing reads it, so it has no unit since the document changed its own.
    assert_eq!(shown(&[("w", "30")], "7"), ["30", "30"]);
    assert_eq!(shown(&[("w", "30 mm")], "w"), ["30 mm", "30 mm"]);
    let half = [("half", "w / 2 + 1"), ("w", "30")];
    assert_eq!(shown(&half, "half"), ["(w / 2 + 1) mm", "(w / 2 + 1) mm"]);
    // The document's own unit shows, and is not typed again.
    assert_eq!(shown(&[("w", "30")], "w in"), ["30 in", "30"]);
}

#[test]
fn a_typed_value_is_stored_so_that_every_reader_takes_it_in_the_new_unit() {
    let stored = |typed: &str, depth: &str, typed_in: Units| {
        let mut part = part(&[("w", "30"), ("n", "4")], depth, typed_in);
        type_into(&mut part, typed).expression.text
    };
    assert_eq!(stored("2", "w", METRIC), "2 in");
    assert_eq!(stored("1/2", "w", METRIC), "1/2 in");
    assert_eq!(stored("1 1/2", "w", METRIC), "1 1/2 in");
    assert_eq!(stored("-1/2", "w", METRIC), "(-1/2) in");
    assert_eq!(stored("1/2\"", "w mm", METRIC), "12.7");
    assert_eq!(stored("2", "w", INCHES), "2");
    assert_eq!(stored("2 cm", "w", METRIC), "2 cm");
    assert_eq!(stored("2", "w * 5 mm", METRIC), "2");
    // The size may divide or be divided by a value with a unit.
    assert_eq!(stored("2", "60 mm / w", METRIC), "2");
    assert_eq!(stored("2", "w / 5 mm * n", METRIC), "2 in");
    // Either may be the count.
    assert_eq!(stored("5", "w * n", METRIC), "5");
    assert_eq!(stored("5", "n / w", METRIC), "5");
    // A formula writing a unit after the name takes a number alone.
    assert_eq!(stored("2", "w mm", INCHES), "50.8");
    assert_eq!(stored("0.7", "w mm", INCHES), "17.78");
    assert_eq!(stored("2 cm", "w mm", INCHES), "20");
    assert_eq!(stored("(n * 2) mm", "w mm", INCHES), "n * 2");
    assert_eq!(stored("2", "w in", INCHES), "2");
}

#[test]
fn a_new_parameter_hiding_an_outer_one_is_judged_itself() {
    let part = part(&[], "gap", METRIC);
    let outer = [Parameter::new("gap", "10 mm")];
    let typed = Parameter {
        expression: Expression::new("2", INCHES),
        ..Parameter::new("gap", "")
    };
    let fitted = part.fitting(&typed, &outer, None);
    assert_eq!(fitted.expression.text, "2 in");
}

#[test]
fn a_number_read_as_a_length_and_an_angle_is_kept_and_says_how_it_is_read() {
    let (length, angle) = (LengthUnit::Inch, AngleUnit::Radian);
    let mut table = PersistentData::default();
    table.apply(ModelingTransaction::SetParameter(Parameter::new("n", "30")));
    let both = Expression::new("n", METRIC);
    let angle_through = Expression::new("n * 2", METRIC);
    for (units, read_in) in [
        (Units { length, ..METRIC }, vec!["mm"]),
        (Units { angle, ..METRIC }, vec!["deg"]),
        (Units { length, angle }, vec!["deg", "mm"]),
    ] {
        for turn in [&both, &angle_through] {
            let formulas = Formulas {
                table: table.parameters(),
                outer: &[],
                inputs: vec![(Unit::Millimeter, &both), (Unit::Degree, turn)],
                parts: vec![],
            };
            let typed = Parameter {
                expression: Expression::new("1", units),
                ..Parameter::new("n", "")
            };
            let fitted = formulas.fitting(&typed);
            assert_eq!(fitted.expression.text, "1");
            let note = TypedNote::ReadAs {
                value: 1.0,
                units: read_in.clone(),
                perhaps: false,
                instead: None,
            };
            assert_eq!(fitted.note, Some(note));
        }
    }
}

/// What `w` typed as `typed` in inches is stored as where only the depth of a part around it reads it.
fn stored_for_a_part(own: &[(&str, &str)], depth: &str, typed: &str) -> [String; 2] {
    let part = part(own, depth, METRIC);
    let mut table = PersistentData::default();
    for (name, text) in [("w", "30"), ("twice", "w * 2")] {
        table.apply(ModelingTransaction::SetParameter(Parameter::new(
            name, text,
        )));
    }
    let formulas = || Formulas {
        table: table.parameters(),
        outer: &[],
        inputs: vec![],
        parts: vec![InnerFormulas {
            table: Cow::Borrowed(part.parameters()),
            inputs: part.inputs(None).collect(),
        }],
    };
    let w = &table.parameters()[0];
    let typed = Parameter {
        expression: Expression::new(typed, INCHES),
        ..w.clone()
    };
    let shown = formulas().reads(INCHES).text(w);
    [shown, formulas().fitting(&typed).expression.text]
}

#[test]
fn a_part_reading_the_parameters_around_it_says_what_they_are_taken_as() {
    assert_eq!(stored_for_a_part(&[], "w", "2"), ["30 mm", "2 in"]);
    assert_eq!(stored_for_a_part(&[], "twice", "2"), ["30 mm", "2 in"]);
    assert_eq!(stored_for_a_part(&[], "w mm", "2"), ["30 mm", "50.8"]);
    assert_eq!(
        stored_for_a_part(&[("d", "w")], "d", "2"),
        ["30 mm", "2 in"]
    );
    // Its own parameter hides the one around it, also from the others there.
    assert_eq!(stored_for_a_part(&[("w", "5")], "w", "2"), ["30", "2"]);
    assert_eq!(stored_for_a_part(&[("w", "5")], "twice", "2")[0], "30 mm");
}

#[test]
fn a_formula_dividing_by_zero_still_shows_its_unit() {
    let scope = [Parameter::new("w", "30 mm"), Parameter::new("n", "0")];
    let typed = Expression::new("w / n + 5", METRIC);
    assert_eq!(
        typed.text_in(INCHES, Some(Unit::Millimeter), &scope),
        "w / n + 5 mm"
    );
}

#[test]
fn parameters_reading_each_other_end() {
    let part = part(&[("w", "b"), ("b", "w")], "w", METRIC);
    let reads = part.parameter_reads(&[], None);
    assert_eq!(reads.text(w(&part)), "b");
}
