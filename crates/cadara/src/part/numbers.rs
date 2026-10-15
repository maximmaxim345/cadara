//! Number fields: every numeric input of the app parses, shows and updates through here.

use crate::part::draft::DraftBatch;
use crate::{App, Message};
use modeling_module::expression::Parameter;
use modeling_module::expression::{
    self, AngleUnit, Expression, ExpressionError, LengthUnit, Units,
};
pub use modeling_module::number::{Input, Number, Unit};
use modeling_module::persistent_data::{ModelingTransaction, Step};
use modeling_module::session_data::SessionChange;
use modeling_workspace::viewport::ruler::Measure;
use std::borrow::Cow;

/// A value with 2 decimals, trailing zeros trimmed.
pub fn format_value(value: f64) -> String {
    format_decimals(value, 2)
}

/// A value with up to `decimals` decimals, trailing zeros trimmed.
fn format_decimals(value: f64, decimals: u8) -> String {
    let scale = 10f64.powi(i32::from(decimals));
    let rounded = (value * scale).round() / scale;
    let text = format!("{rounded:.*}", usize::from(decimals));
    let text = if decimals == 0 {
        &text
    } else {
        text.trim_end_matches('0').trim_end_matches('.')
    };
    if text == "-0" { "0" } else { text }.to_string()
}

/// A number input of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// A number of the drafted step's dialog.
    Step(Number),
    /// The value of the dimension being typed.
    Dimension,
    SketchOffset,
    SectionOffset,
    /// A value of the open sketch pattern dialog.
    SketchPattern(modeling_module::operation::sketch_pattern::PatternValue),
    /// The real distance between the calibration points of a reference image.
    Calibration,
}

/// A completion offered under a number field while a name is typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Suggestion {
    Use(String),
    Create(String),
}

/// The word being typed at the end of `text`, empty when it is not a name.
fn typed_name(text: &str) -> &str {
    let start = text
        .char_indices()
        .rev()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let word = &text[start..];
    if word.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        word
    } else {
        ""
    }
}

/// Number messages, see `App::update_numbers`.
#[derive(Debug, Clone)]
pub enum NumberMessage {
    NumberText(Field, String),
    NumberFocused(Field),
    /// Takes a completion offered under a number field.
    Suggest(Field, Suggestion),
    /// Tab outside widgets that take it.
    TabKey,
    SetUnits(Units),
}

impl App {
    pub(crate) fn units(&self) -> Units {
        self.persistent().units()
    }

    pub(crate) fn field_unit(&self, field: Field) -> Unit {
        match field {
            Field::Step(number) => number.unit(),
            Field::Dimension => match self
                .doc
                .part
                .dimension_edit
                .as_ref()
                .map(|e| e.ruler.measure)
            {
                Some(Measure::Angle) => Unit::Degree,
                _ => Unit::Millimeter,
            },
            Field::SketchOffset | Field::SectionOffset | Field::Calibration => Unit::Millimeter,
            Field::SketchPattern(value) => value.number().unit(),
        }
    }

    /// The value `text` stands for in `field`, in mm or degrees, or why the field does not take it.
    pub(crate) fn evaluate_field(&self, field: Field, text: &str) -> Result<f64, String> {
        let value = Expression::new(text, self.units())
            .evaluate(self.field_unit(field), self.persistent().parameters())
            .map_err(|e| match e {
                ExpressionError::Invalid => self.field_hint(field).to_string(),
                e => e.to_string(),
            })?;
        let accepted = match field {
            Field::Step(number) => number.accepts(value),
            Field::Dimension | Field::Calibration => value > 0.0,
            Field::SketchOffset | Field::SectionOffset => true,
            Field::SketchPattern(pattern) => {
                pattern.accepts(value) && self.pattern_fits(pattern, value)
            }
        };
        if accepted {
            Ok(value)
        } else {
            Err(self.field_hint(field).to_string())
        }
    }

    pub(crate) fn parse_field(&self, field: Field, text: &str) -> Option<f64> {
        self.evaluate_field(field, text).ok()
    }

    /// The line under a field whose text it does not accept.
    fn field_hint(&self, field: Field) -> &'static str {
        match field {
            Field::Step(number) => number.hint(),
            Field::SketchPattern(value) => value.hint(),
            _ if self.field_unit(field) == Unit::Degree => "Enter an angle above 0, like 30.",
            Field::Dimension | Field::Calibration => "Enter a length above 0, like 5 or 5 mm.",
            _ => "Enter a length, like 5 or 5 mm.",
        }
    }

    /// Decimals a value in the document units shows, about a hundredth of a millimeter or degree.
    fn decimals(&self, unit: Unit) -> u8 {
        let units = self.units();
        match (unit, units.length, units.angle) {
            (Unit::Millimeter, LengthUnit::Millimeter, _)
            | (Unit::Degree, _, AngleUnit::Degree) => 2,
            (Unit::Millimeter, LengthUnit::Centimeter | LengthUnit::Inch, _) => 3,
            (Unit::Degree, _, AngleUnit::Radian) => 4,
            (Unit::Millimeter, LengthUnit::Meter, _) => 5,
            (Unit::Count | Unit::Percent, ..) => 0,
        }
    }

    /// A value already in the document units as a field shows it.
    pub(crate) fn shown_text(&self, unit: Unit, shown: f64) -> String {
        format_decimals(shown, self.decimals(unit))
    }

    /// A stored value as a field shows it, in the document units.
    pub(crate) fn value_text(&self, unit: Unit, value: f64) -> String {
        self.shown_text(unit, value / self.units().factor(unit))
    }

    /// The expression to store for typed text, `None` for a plain number.
    pub(crate) fn typed_expression(&self, text: &str) -> Option<Expression> {
        let expression = Expression::new(text.trim(), self.units());
        (!expression.is_plain()).then_some(expression)
    }

    fn step_expression(&self, step_id: uuid::Uuid, input: Input) -> Option<Expression> {
        self.step(step_id).and_then(|step| {
            step.expressions
                .into_iter()
                .find(|(i, _)| *i == input)
                .map(|(_, e)| e)
        })
    }

    /// Types `expression` into the draft as its own undo step, or as part of `batch` while it runs.
    pub(crate) fn type_draft_expression(
        &mut self,
        batch: Option<DraftBatch>,
        step_id: uuid::Uuid,
        input: Input,
        expression: Option<Expression>,
    ) {
        if !self.drafting(step_id) || self.step_expression(step_id, input) == expression {
            return;
        }
        if batch.is_none() || batch != self.doc.part.draft_batch {
            self.commit_session(SessionChange::CheckpointDraft);
        }
        self.doc.part.draft_batch = batch;
        self.set_step_expression(step_id, input, expression);
    }

    /// Types an input of a step as `expression`, or as a plain value, unless it already is.
    pub(crate) fn set_step_expression(
        &mut self,
        step_id: uuid::Uuid,
        input: Input,
        expression: Option<Expression>,
    ) {
        if self.step_expression(step_id, input) == expression {
            return;
        }
        let to_draft = self.drafting(step_id);
        self.commit(|data, cb| {
            crate::part::draft::record_edit(
                data,
                cb,
                to_draft,
                ModelingTransaction::SetExpression {
                    step_id,
                    input,
                    expression,
                },
            );
        });
    }

    /// Switches the document units, keeping every value.
    pub(crate) fn set_units(&mut self, units: Units) {
        let data = self.persistent();
        let parameters = data.parameters();
        let explicit = |expression: &Expression, unit: Option<Unit>| {
            (expression.units != units)
                .then(|| expression.explicit(unit, parameters))
                .flatten()
                .map(|text| Expression::new(text, units))
        };
        let mut persistent: Vec<ModelingTransaction> = parameters
            .iter()
            .filter_map(|p| {
                Some(ModelingTransaction::SetParameter(Parameter {
                    name: p.name.clone(),
                    expression: explicit(&p.expression, None)?,
                }))
            })
            .collect();
        let step_expressions = |step: &Step| -> Vec<ModelingTransaction> {
            step.expressions
                .iter()
                .filter_map(|(input, expression)| {
                    Some(ModelingTransaction::SetExpression {
                        step_id: step.id,
                        input: *input,
                        expression: Some(explicit(expression, Some(input.unit(&step.operation)))?),
                    })
                })
                .collect()
        };
        persistent.extend(data.steps().iter().flat_map(step_expressions));
        persistent.push(ModelingTransaction::SetUnits(units));
        let draft = self
            .draft()
            .map(|d| step_expressions(&d.step))
            .unwrap_or_default();
        let typed: Vec<(Number, String)> = self
            .doc
            .part
            .numbers
            .iter()
            .map(|(number, text)| {
                let typed = Expression::new(text.trim(), self.units());
                let text =
                    explicit(&typed, Some(number.unit())).map_or_else(|| text.clone(), |e| e.text);
                (*number, text)
            })
            .collect();
        self.commit(|data, cb| {
            for tx in persistent {
                data.apply_persistent(tx, cb);
            }
            for tx in draft {
                data.apply_session(SessionChange::EditDraft(tx), cb);
            }
        });
        self.doc.part.numbers.extend(typed);
        self.sync_offset_input();
        self.sync_section_offset();
        let plain = self
            .doc
            .part
            .dimension_edit
            .as_ref()
            .filter(|e| self.typed_expression(&e.input).is_none())
            .map(|e| self.dimension_text(&e.ruler, e.existing));
        if let (Some(edit), Some(text)) = (&mut self.doc.part.dimension_edit, plain) {
            edit.input = text;
        }
    }

    /// Completions for the name typed at the end of `text`.
    pub(crate) fn suggestions(&self, field: Field, text: &str) -> Vec<Suggestion> {
        let word = typed_name(text);
        if word.is_empty() {
            return vec![];
        }
        let parameters = self.persistent().parameters();
        let lower = word.to_lowercase();
        let mut out: Vec<Suggestion> = parameters
            .iter()
            .filter(|p| p.name != word && p.name.to_lowercase().starts_with(&lower))
            .map(|p| Suggestion::Use(p.name.clone()))
            .collect();
        if !matches!(field, Field::SectionOffset | Field::Calibration)
            && expression::valid_name(word)
            && !parameters.iter().any(|p| p.name == word)
        {
            out.push(Suggestion::Create(word.to_string()));
        }
        out
    }

    /// The labelled input of `field` showing `text`, with completions while a name is typed.
    pub(crate) fn number_field<'a>(
        &'a self,
        field: Field,
        label: &'a str,
        text: impl Into<Cow<'a, str>>,
        on_submit: Option<Message>,
        id: Option<iced::widget::Id>,
    ) -> iced::Element<'a, Message> {
        let text = text.into();
        let unit = self.field_unit(field);
        let evaluated = self.evaluate_field(field, &text);
        let is_expression = self.typed_expression(&text).is_some();
        let note = match &evaluated {
            Ok(value) if is_expression => Some(format!(
                "= {} {}",
                self.value_text(unit, *value),
                self.units().suffix(unit)
            )),
            _ => None,
        };
        // A stored value shows rounded, so only typed text and expressions can be wrong.
        let checked = is_expression
            || match field {
                Field::Step(number) => self.doc.part.numbers.contains_key(&number),
                _ => true,
            };
        let suggestions = if self.doc.part.params.typing == Some(field) {
            self.suggestions(field, &text)
        } else {
            vec![]
        };
        let mut input = icara::value_field(label, text, self.units().suffix(unit))
            .on_input(move |text| Message::Number(NumberMessage::NumberText(field, text)))
            .on_focus(Message::Number(NumberMessage::NumberFocused(field)))
            .error(evaluated.err().filter(|_| checked))
            .note(note);
        if let Some(message) = on_submit {
            input = input.on_submit(message);
        }
        if let Some(id) = id {
            input = input.id(id);
        }
        let mut column = iced::widget::column![input].spacing(2);
        if !suggestions.is_empty() {
            let mut list = iced::widget::column![];
            for (i, suggestion) in suggestions.into_iter().enumerate() {
                let label = match &suggestion {
                    Suggestion::Use(name) if i == 0 => format!("{name}   Tab"),
                    Suggestion::Use(name) => name.clone(),
                    Suggestion::Create(name) => format!("Create parameter \u{201c}{name}\u{201d}"),
                };
                list = list.push(
                    icara::link_button(
                        label,
                        Some(Message::Number(NumberMessage::Suggest(field, suggestion))),
                    )
                    .width(iced::Length::Fill),
                );
            }
            column = column.push(
                iced::widget::container(list)
                    .style(icara::theme::panel_style)
                    .padding(2),
            );
        }
        column.into()
    }

    pub(crate) fn update_number_text(&mut self, field: Field, text: String) {
        self.doc.part.params.typing = Some(field);
        match field {
            Field::Step(number) => self.step_number_input(number, text),
            Field::Dimension => {
                if let Some(edit) = &mut self.doc.part.dimension_edit {
                    edit.input = text;
                }
            }
            Field::SketchOffset => self.doc.part.offset_input = text,
            Field::SectionOffset => self.set_section_offset(text),
            Field::SketchPattern(value) => self.pattern_number_input(value, text),
            Field::Calibration => {
                if let Some(calibration) = &mut self.doc.part.calibration {
                    calibration.distance = Some(text);
                }
            }
        }
    }

    fn field_text(&self, field: Field) -> Option<String> {
        match field {
            Field::Step(number) => {
                let draft = self.draft()?;
                Some(
                    self.doc
                        .part
                        .numbers
                        .get(&number)
                        .cloned()
                        .unwrap_or_else(|| self.step_field_text(&draft.step, number)),
                )
            }
            Field::Dimension => self
                .doc
                .part
                .dimension_edit
                .as_ref()
                .map(|e| e.input.clone()),
            Field::SketchOffset => Some(self.doc.part.offset_input.clone()),
            Field::SectionOffset => self
                .doc
                .part
                .section
                .as_ref()
                .map(|p| p.offset_input.clone()),
            Field::SketchPattern(value) => self.pattern_field_text(value),
            Field::Calibration => self.doc.part.calibration.as_ref()?.distance.clone(),
        }
    }

    /// The text a step number shows before it is typed into: its expression, else its value.
    pub(crate) fn step_field_text(
        &self,
        step: &modeling_module::persistent_data::Step,
        number: Number,
    ) -> String {
        step.expressions
            .iter()
            .find(|(input, _)| *input == Input::Number(number))
            .map_or_else(
                || {
                    number
                        .get(&step.operation)
                        .map(|value| self.value_text(number.unit(), value))
                        .unwrap_or_default()
                },
                |(_, expression)| expression.text.clone(),
            )
    }

    /// Completes the typed name, creating the parameter first when asked.
    pub(crate) fn accept_suggestion(&mut self, field: Field, suggestion: Suggestion) {
        let Some(text) = self.field_text(field) else {
            return;
        };
        let stem = &text[..text.len() - typed_name(&text).len()];
        let name = match suggestion {
            Suggestion::Use(name) => name,
            Suggestion::Create(name) => {
                self.create_parameter_for(field, &name);
                name
            }
        };
        let completed = format!("{stem}{name}");
        self.update_number_text(field, completed);
        self.doc.part.params.typing = None;
    }

    /// Tab in a number field takes its first completion.
    pub(crate) fn complete_typing(&mut self) -> bool {
        let Some(field) = self.doc.part.params.typing else {
            return false;
        };
        let Some(first) = self
            .field_text(field)
            .and_then(|text| self.suggestions(field, &text).into_iter().next())
        else {
            return false;
        };
        self.accept_suggestion(field, first);
        true
    }

    /// Number field messages: typing, completions and the document units.
    pub(crate) fn update_numbers(&mut self, message: NumberMessage) -> iced::Task<Message> {
        match message {
            NumberMessage::Suggest(field, suggestion) => self.accept_suggestion(field, suggestion),
            NumberMessage::TabKey => {
                if let Some(task) = self.tab_in_parameter() {
                    return task;
                }
                self.complete_typing();
            }
            NumberMessage::SetUnits(units) => {
                self.doc.menu = None;
                if units != self.units() {
                    self.set_units(units);
                }
            }
            NumberMessage::NumberText(field, text) => self.update_number_text(field, text),
            NumberMessage::NumberFocused(field) if self.doc.part.params.typing != Some(field) => {
                self.doc.part.params.typing = None;
            }
            NumberMessage::NumberFocused(_) => {}
        }
        iced::Task::none()
    }
}
