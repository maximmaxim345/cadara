//! Number fields: every numeric input of the app parses, shows and updates through here.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::draft::DraftBatch;

use modeling_module::expression::Parameter;
use modeling_module::expression::{Expression, ExpressionError, Units};
pub use modeling_module::number::{Input, Number, Unit};
use modeling_module::operation::sketch_transform::TransformValue;
use modeling_module::persistent_data::{ModelingTransaction, Step};
use modeling_module::session_data::SessionChange;
use modeling_workspace::viewport::ruler::Measure;
use std::borrow::Cow;

/// A number input of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// A number of the drafted step's dialog.
    Step(Number),
    /// The value of the dimension being typed.
    Dimension,
    /// A size of the shape being drawn.
    DrawSize,
    SketchOffset,
    SectionOffset,
    /// A value of the open sketch pattern dialog.
    SketchPattern(modeling_module::operation::sketch_pattern::PatternValue),
    /// A value of the open sketch fillet dialog.
    SketchFillet(modeling_module::operation::sketch_fillet::FilletValue),
    /// A value of the open sketch move dialog.
    SketchTransform(TransformValue),
    /// The real distance between the calibration points of a reference image.
    Calibration,
    /// The teeth of the other gear in the Gear dialog's calculator.
    PartnerTeeth,
    /// The side count of the open polygon dialog or of the polygon being drawn.
    PolygonSides,
    /// The height of the open text dialog.
    TextHeight,
}

use workspace_kit::parameters::typed_name;
pub use workspace_kit::parameters::Suggestion;

/// Number messages, see `PartWorkspace::update_numbers`.
#[derive(Debug, Clone)]
pub enum NumberMessage {
    NumberText(Field, String),
    NumberFocused(Field),
    /// Takes a completion offered under a number field.
    Suggest(Field, Suggestion),
    /// Tab outside widgets that take it, moving the ring that way.
    TabKey(icara::focus::Direction),
    /// Tab moved the ring to this number field, or to a control before it.
    RingAt(Option<iced::widget::Id>),
    /// A digit, `.` or `-` typed outside text fields.
    TypeKey(String),
    /// Enter in a step's number field.
    Submit,
    /// Esc while typing into a step's number, in its value box or dialog field.
    CancelTyping,
    /// A number field lost the focus.
    NumberBlurred(Field),
    SetUnits(Units),
}

impl PartWorkspace {
    pub(crate) fn units(cx: &ViewCx<'_>) -> Units {
        Self::persistent(cx).units()
    }

    pub(crate) fn field_unit(&self, field: Field) -> Unit {
        match field {
            Field::Step(number) => number.unit(),
            Field::Dimension => match self.dimension_edit.as_ref().map(|e| e.ruler.measure) {
                Some(Measure::Angle) => Unit::Degree,
                _ => Unit::Millimeter,
            },
            Field::SketchOffset
            | Field::SectionOffset
            | Field::Calibration
            | Field::DrawSize
            | Field::TextHeight => Unit::Millimeter,
            Field::SketchPattern(value) => value.number().unit(),
            Field::PolygonSides | Field::PartnerTeeth => Unit::Count,
            Field::SketchFillet(value) => crate::sketch_fillets::fillet_unit(value),
            Field::SketchTransform(value) => crate::sketch_transforms::transform_unit(value),
        }
    }

    /// The value `text` stands for in `field`, in mm or degrees, or why the field does not take it.
    pub(crate) fn evaluate_field(
        &self,
        cx: &ViewCx<'_>,
        field: Field,
        text: &str,
    ) -> Result<f64, String> {
        if let Field::Step(number) = field {
            return Self::tool(cx).evaluate(number, text, &Self::outer_parameters(cx));
        }
        let value = Expression::new(text, Self::units(cx))
            .evaluate(self.field_unit(field), &Self::scope_parameters(cx))
            .map_err(|e| match e {
                ExpressionError::Invalid => self.field_hint(field).to_string(),
                e => e.to_string(),
            })?;
        let accepted = match field {
            Field::Step(_) => unreachable!("step numbers returned above"),
            Field::Dimension
            | Field::Calibration
            | Field::DrawSize
            | Field::TextHeight
            | Field::SketchTransform(TransformValue::Scale) => value > 0.0,
            Field::SketchOffset | Field::SectionOffset | Field::SketchTransform(_) => true,
            Field::SketchPattern(pattern) => {
                pattern.accepts(value) && Self::pattern_fits(cx, pattern, value)
            }
            Field::PolygonSides => {
                modeling_module::operation::sketch_polygon::SketchPolygon::accepts_sides(value)
            }
            Field::PartnerTeeth => Number::Teeth.accepts(value),
            Field::SketchFillet(fillet) => {
                value > 0.0
                    && (fillet != modeling_module::operation::sketch_fillet::FilletValue::Angle
                        || value < 180.0)
            }
        };
        if accepted {
            Ok(value)
        } else {
            Err(self.field_hint(field).to_string())
        }
    }

    /// The drafted operation with the values its expressions have now.
    pub(crate) fn resolved_draft(
        cx: &ViewCx<'_>,
    ) -> Option<modeling_module::operation::ModelingOperation> {
        Self::tool(cx).resolved(&Self::outer_parameters(cx))
    }

    pub(crate) fn parse_field(&self, cx: &ViewCx<'_>, field: Field, text: &str) -> Option<f64> {
        self.evaluate_field(cx, field, text).ok()
    }

    /// The line under a field whose text it does not accept.
    fn field_hint(&self, field: Field) -> &'static str {
        match field {
            Field::Step(number) => number.hint(),
            Field::SketchPattern(value) => value.hint(),
            Field::PolygonSides => "Enter a whole number from 3 to 100.",
            Field::PartnerTeeth => Number::Teeth.hint(),
            Field::SketchTransform(TransformValue::Angle) => "Enter an angle, like 30.",
            Field::SketchTransform(TransformValue::Scale) => {
                "Enter a factor above 0, like 2 or 0.5."
            }
            Field::TextHeight => modeling_module::operation::sketch_text::TEXT_HEIGHT_HINT,
            _ if self.field_unit(field) == Unit::Degree => "Enter an angle above 0, like 30.",
            Field::Dimension | Field::Calibration | Field::DrawSize | Field::SketchFillet(_) => {
                "Enter a length above 0, like 5 or 5 mm."
            }
            _ => "Enter a length, like 5 or 5 mm.",
        }
    }

    /// A stored value as a field shows it, in the document units.
    pub(crate) fn value_text(cx: &ViewCx<'_>, unit: Unit, value: f64) -> String {
        workspace_kit::ui::numbers::value_text(Self::units(cx), unit, value)
    }

    /// The expression to store for typed text, `None` for a plain number.
    pub(crate) fn typed_expression(cx: &ViewCx<'_>, text: &str) -> Option<Expression> {
        let expression = Expression::new(text.trim(), Self::units(cx));
        (!expression.is_plain()).then_some(expression)
    }

    fn step_expression(cx: &ViewCx<'_>, step_id: uuid::Uuid, input: Input) -> Option<Expression> {
        Self::step(cx, step_id).and_then(|step| {
            step.expressions
                .into_iter()
                .find(|(i, _)| *i == input)
                .map(|(_, e)| e)
        })
    }

    /// Types `expression` into the draft as its own undo step, or as part of `batch` while it runs.
    pub(crate) fn type_draft_expression(
        &mut self,
        cx: &mut Cx<'_>,
        batch: Option<DraftBatch>,
        step_id: uuid::Uuid,
        input: Input,
        expression: Option<Expression>,
    ) {
        if !Self::drafting(&cx.read(), step_id)
            || Self::tool(&cx.read()).holds_expression(step_id, input, expression.as_ref())
        {
            return;
        }
        let writes = Self::tool(&cx.read()).type_expression(
            &mut self.dialog.batch,
            batch,
            input,
            expression,
        );
        Self::commit_writes(cx, writes);
    }

    /// Types an input of a step as `expression`, or as a plain value, unless it already is.
    pub(crate) fn set_step_expression(
        cx: &mut Cx<'_>,
        step_id: uuid::Uuid,
        input: Input,
        expression: Option<Expression>,
    ) {
        if Self::step_expression(&cx.read(), step_id, input) == expression {
            return;
        }
        let to_draft = Self::drafting(&cx.read(), step_id);
        Self::commit(cx, |data, cb| {
            crate::draft::record_edit(
                data,
                cb,
                to_draft,
                ModelingTransaction::SetExpression {
                    step_id,
                    input,
                    expression,
                    settled: None,
                },
            );
        });
    }

    /// Switches the document units, keeping every value.
    pub(crate) fn set_units(&mut self, cx: &mut Cx<'_>, units: Units) {
        let data = Self::persistent(&cx.read());
        let scope = Self::scope_parameters(&cx.read());
        let parameters = data.parameters();
        let explicit = |expression: &Expression, unit: Option<Unit>| {
            (expression.units != units)
                .then(|| expression.explicit(unit, &scope))
                .flatten()
                .map(|text| Expression::new(text, units))
        };
        let mut persistent: Vec<ModelingTransaction> = parameters
            .iter()
            .filter_map(|p| {
                Some(ModelingTransaction::SetParameter(Parameter {
                    id: p.id,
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
                        settled: None,
                    })
                })
                .collect()
        };
        persistent.extend(data.steps().iter().flat_map(step_expressions));
        persistent.push(ModelingTransaction::SetUnits(units));
        let draft = Self::draft(&cx.read()).map_or_default(|d| step_expressions(&d.item));
        let typed: Vec<(Number, String)> = self
            .numbers
            .iter()
            .map(|(number, text)| {
                let typed = Expression::new(text.trim(), Self::units(&cx.read()));
                let text =
                    explicit(&typed, Some(number.unit())).map_or_else(|| text.clone(), |e| e.text);
                (*number, text)
            })
            .collect();
        Self::commit(cx, |data, cb| {
            crate::draft::record_persistent(data, cb, persistent);
            for tx in draft {
                data.apply_session(SessionChange::EditDraft(tx), cb);
            }
        });
        self.numbers.extend(typed);
        self.sync_offset_input(&cx.read());
        self.analysis.sync_section_offset(Self::units(&cx.read()));
        let plain = self
            .dimension_edit
            .as_ref()
            .filter(|e| Self::typed_expression(&cx.read(), &e.input).is_none())
            .map(|e| Self::dimension_text(&cx.read(), &e.ruler, e.existing));
        if let (Some(edit), Some(text)) = (&mut self.dimension_edit, plain) {
            edit.input = text;
        }
    }

    /// Completions for the name typed at the end of `text`.
    pub(crate) fn suggestions(cx: &ViewCx<'_>, field: Field, text: &str) -> Vec<Suggestion> {
        workspace_kit::parameters::suggestions(
            &Self::scope_parameters(cx),
            text,
            !matches!(field, Field::SectionOffset | Field::Calibration),
        )
    }

    /// A status block naming each of `fields` whose text is no value, shown above a dialog's footer.
    pub(crate) fn number_hints<'a>(
        &self,
        cx: &ViewCx<'_>,
        fields: impl IntoIterator<Item = (Field, &'static str, Option<String>)>,
    ) -> Option<iced::Element<'a, Message>> {
        let lines: Vec<_> = fields
            .into_iter()
            .filter_map(|(field, label, text)| {
                self.evaluate_field(cx, field, &text.unwrap_or_default())
                    .err()
                    .map(|hint| icara::StatusLine::error(format!("{label}: {hint}")))
            })
            .collect();
        (!lines.is_empty()).then(|| icara::status_block(lines))
    }

    /// The labelled input of `field` showing `text`, with completions while a name is typed.
    pub(crate) fn number_field<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        field: Field,
        label: &'a str,
        text: impl Into<Cow<'a, str>>,
        on_submit: Option<Message>,
        id: Option<iced::widget::Id>,
    ) -> iced::Element<'a, Message> {
        let text = text.into();
        let unit = self.field_unit(field);
        let evaluated = self.evaluate_field(cx, field, &text);
        let typed = Self::typed_expression(cx, &text);
        let is_expression = typed.is_some();
        let placed_note = typed
            .as_ref()
            .and_then(|expression| Self::field_placement_note(cx, expression, unit));
        let note = match &evaluated {
            Ok(value) if is_expression => Some(format!(
                "= {} {}",
                Self::value_text(cx, unit, *value),
                Self::units(cx).suffix(unit)
            )),
            _ => None,
        };
        // A stored value shows rounded, so only typed text and expressions can be wrong.
        let checked = is_expression
            || match field {
                Field::Step(number) => self.numbers.contains_key(&number),
                _ => true,
            };
        let suggestions = if self.params.typing == Some(field) {
            Self::suggestions(cx, field, &text)
        } else {
            vec![]
        };
        let ready = match field {
            Field::Step(number) => self.field_ready(cx, number),
            Field::SketchPattern(value) => {
                self.focused_pattern.is_none()
                    && self.pattern_typing_target(cx) == Some(value)
                    && !self.pattern_box_takes(cx, value)
            }
            Field::PolygonSides => !self.polygon_focused && Self::polygon_draft(cx).is_some(),
            Field::SketchFillet(value) => self.fillet_field_ready(cx, value),
            Field::SketchTransform(value) => self.transform_field_ready(cx, value),
            Field::Calibration => self.calibration.as_ref().is_some_and(|c| !c.focused),
            _ => false,
        };
        let mut input = icara::value_field(label, text, Self::units(cx).suffix(unit))
            .on_input(move |text| Message::Number(NumberMessage::NumberText(field, text)))
            .on_focus(Message::Number(NumberMessage::NumberFocused(field)))
            .on_blur(Message::Number(NumberMessage::NumberBlurred(field)))
            .on_escape(match field {
                Field::Dimension | Field::Calibration => Message::Escape,
                _ => Message::Number(NumberMessage::CancelTyping),
            })
            .ready(ready)
            .note(note)
            .caption(placed_note)
            // A weight stands beside other buttons, where an empty line under it would move the rows below.
            .keep_note_line(!matches!(
                field,
                Field::Dimension | Field::Step(Number::StartWeight | Number::EndWeight)
            ));
        let error = evaluated.err().filter(|_| checked);
        // These dialogs list the hint above their footer, so their rows stay in place.
        input = if matches!(
            field,
            Field::Step(_)
                | Field::SketchPattern(_)
                | Field::SketchFillet(_)
                | Field::SketchTransform(_)
                | Field::PolygonSides
                | Field::TextHeight
                | Field::SketchOffset
                | Field::PartnerTeeth
        ) {
            input.invalid(error.is_some())
        } else {
            input.error(error)
        };
        if let Some(message) = on_submit {
            input = input.on_submit(message);
        }
        if let Some(id) = id {
            input = input.id(id);
        }
        icara::drop_below(
            input,
            workspace_kit::parameters::suggestion_list(suggestions, |suggestion| {
                Message::Number(NumberMessage::Suggest(field, suggestion))
            }),
        )
    }

    pub(crate) fn update_number_text(&mut self, cx: &mut Cx<'_>, field: Field, text: String) {
        self.params.typing = Some(field);
        match field {
            Field::Step(number) => {
                self.step_number_input(cx, DraftBatch::Number(number), number, text);
            }
            Field::Dimension => {
                if let Some(edit) = &mut self.dimension_edit {
                    edit.input = text;
                }
            }
            Field::SketchOffset => self.offset_input = text,
            Field::SectionOffset => {
                let offset = self.parse_field(&cx.read(), Field::SectionOffset, &text);
                self.analysis.set_section_offset(text, offset);
            }
            Field::SketchPattern(value) => self.pattern_number_input(cx, value, text),
            Field::DrawSize => self.set_draw_size_text(&cx.read(), text),
            Field::PolygonSides => self.polygon_sides_input(cx, text),
            Field::TextHeight => self.text_height_input(cx, text),
            Field::SketchFillet(value) => self.fillet_number_input(cx, value, text),
            Field::PartnerTeeth => self.partner_teeth = text,
            Field::SketchTransform(value) => self.transform_number_input(cx, value, text),
            Field::Calibration => {
                if let Some(calibration) = &mut self.calibration {
                    calibration.distance = Some(text);
                }
            }
        }
    }

    /// Applies, as one undo step, the typed text of the open dialog's numbers that their
    /// fields take and the dialog doesn't hold yet, until none is left.
    pub(crate) fn apply_typed_numbers(&mut self, cx: &mut Cx<'_>) {
        let mut batch = None;
        for _ in 0..self.numbers.len() {
            let Some(step) = Self::draft(&cx.read()).map(|d| d.item.clone()) else {
                break;
            };
            let Some((number, text)) = self
                .numbers
                .iter()
                .find(|(number, text)| {
                    Number::of(&step.operation).contains(number)
                        && self
                            .parse_field(&cx.read(), Field::Step(**number), text)
                            .is_some_and(|value| {
                                !Self::holds(&cx.read(), &step, **number, text, value)
                            })
                })
                .map(|(number, text)| (*number, text.clone()))
            else {
                break;
            };
            let batch = *batch.get_or_insert_with(|| {
                self.dialog.batch.end();
                DraftBatch::Number(number)
            });
            self.step_number_input(cx, batch, number, text);
        }
        if batch.is_some() {
            self.dialog.batch.end();
        }
        if let Some(edit) = Self::pattern_draft(&cx.read()).cloned() {
            for (value, text) in edit.texts {
                let shown = value
                    .get(&edit.pattern.kind)
                    .map(|v| Self::value_text(&cx.read(), value.number().unit(), v));
                if shown.as_ref() != Some(&text) {
                    self.pattern_number_input(cx, value, text);
                }
            }
        }
        if let Some(edit) = Self::fillet_draft(&cx.read()).cloned() {
            for (value, text) in edit.texts {
                self.fillet_number_input(cx, value, text);
            }
        }
        self.follow_parameters(cx);
        if let Some(edit) = Self::transform_draft(&cx.read()).cloned() {
            for (value, text) in edit.texts {
                self.transform_number_input(cx, value, text);
            }
        }
        if let Some(text) = Self::polygon_draft(&cx.read()).and_then(|e| e.sides_text.clone()) {
            self.polygon_sides_input(cx, text);
        }
        if let Some(text) = Self::text_draft(&cx.read()).and_then(|e| e.height_text.clone()) {
            self.text_height_input(cx, text);
        }
    }

    /// Whether `step` holds `text` typed into `number`, which reads `value`.
    fn holds(cx: &ViewCx<'_>, step: &Step, number: Number, text: &str, value: f64) -> bool {
        let expression = Self::typed_expression(cx, text);
        let stored = step
            .expressions
            .iter()
            .find(|(input, _)| *input == Input::Number(number))
            .map(|(_, e)| e);
        if expression.as_ref() != stored {
            return false;
        }
        let mut operation = step.operation.clone();
        number.set(&mut operation, value);
        expression.is_some() || operation == step.operation
    }

    pub(crate) fn field_text(&self, cx: &ViewCx<'_>, field: Field) -> Option<String> {
        match field {
            Field::Step(number) => {
                let draft = Self::draft(cx)?;
                Some(
                    self.numbers
                        .get(&number)
                        .cloned()
                        .unwrap_or_else(|| Self::step_field_text(cx, &draft.item, number)),
                )
            }
            Field::Dimension => self.dimension_edit.as_ref().map(|e| e.input.clone()),
            Field::SketchOffset => Some(self.offset_input.clone()),
            Field::SectionOffset => self.analysis.section_offset_input().map(str::to_string),
            Field::SketchPattern(value) => Self::pattern_field_text(cx, value),
            Field::SketchFillet(value) => Self::fillet_field_text(cx, value),
            Field::SketchTransform(value) => Self::transform_field_text(cx, value),
            Field::Calibration => self.calibration.as_ref()?.distance.clone(),
            Field::DrawSize => self.draw_size_text(),
            Field::PartnerTeeth => Some(self.partner_teeth.clone()),
            Field::PolygonSides => Self::polygon_sides_text(cx),
            Field::TextHeight => Self::text_height_text(cx),
        }
    }

    /// The text a step number shows before it is typed into: its expression, else its value.
    pub(crate) fn step_field_text(
        cx: &ViewCx<'_>,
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
                        .map_or_default(|value| Self::value_text(cx, number.unit(), value))
                },
                |(_, expression)| expression.text.clone(),
            )
    }

    /// Completes the typed name, creating the parameter first when asked.
    pub(crate) fn accept_suggestion(
        &mut self,
        cx: &mut Cx<'_>,
        field: Field,
        suggestion: Suggestion,
    ) {
        let Some(text) = self.field_text(&cx.read(), field) else {
            return;
        };
        let stem = &text[..text.len() - typed_name(&text).len()];
        let name = match suggestion {
            Suggestion::Use(name) => name,
            Suggestion::Create(name) => {
                self.create_parameter_for(cx, field, &name);
                name
            }
        };
        let completed = format!("{stem}{name}");
        self.update_number_text(cx, field, completed);
        self.params.typing = None;
    }

    /// Tab in a number field takes its first completion.
    pub(crate) fn complete_typing(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(field) = self.params.typing else {
            return false;
        };
        let Some(first) = self.field_text(&cx.read(), field).and_then(|text| {
            Self::suggestions(&cx.read(), field, &text)
                .into_iter()
                .next()
        }) else {
            return false;
        };
        self.accept_suggestion(cx, field, first);
        true
    }

    /// Number field messages: typing, completions and the document units.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn update_numbers(
        &mut self,
        cx: &mut Cx<'_>,
        message: NumberMessage,
    ) -> iced::Task<Message> {
        match message {
            NumberMessage::Suggest(field, suggestion) => {
                self.accept_suggestion(cx, field, suggestion);
                // A click on a suggestion ends the typing, as a click beside the field does.
                return iced::advanced::widget::operate(
                    iced::advanced::widget::operation::focusable::unfocus(),
                );
            }
            NumberMessage::TabKey(direction) => {
                if let Some(task) = self.tab_draw_size(&cx.read(), direction) {
                    return task;
                }
                let forward = direction == icara::focus::Direction::Forward;
                if let Some(task) = self.tab_in_parameter().filter(|_| forward) {
                    return task;
                }
                if forward && self.complete_typing(cx) {
                    return iced::Task::none();
                }
                if self.params.typing == Some(Field::SketchOffset) && !self.keep_sketch_offset(cx) {
                    return iced::Task::none();
                }
                return self.step_ring(cx, direction);
            }
            NumberMessage::RingAt(field) => self.ring_at(cx, field.as_ref()),
            NumberMessage::TypeKey(text) => return self.type_key(cx, &text),
            NumberMessage::Submit => return self.submit_number(cx),
            NumberMessage::CancelTyping => self.cancel_typing(cx),
            NumberMessage::NumberBlurred(field) => {
                match field {
                    Field::Step(number) => self.number_blurred(cx, number),
                    Field::SketchPattern(value) => {
                        if self.focused_pattern == Some(value) {
                            self.focused_pattern = None;
                        }
                        if self.pattern_edit.as_ref().is_some_and(|e| e.value == value) {
                            self.pattern_edit = None;
                        }
                    }
                    Field::PolygonSides => {
                        self.polygon_focused = false;
                        self.polygon_typing = None;
                    }
                    Field::TextHeight => self.text_typing = None,
                    Field::SketchFillet(value)
                        if self
                            .fillet_typing
                            .as_ref()
                            .is_some_and(|(v, _)| *v == value) =>
                    {
                        self.fillet_typing = None;
                    }
                    Field::SketchTransform(value)
                        if self
                            .transform_typing
                            .as_ref()
                            .is_some_and(|(v, _)| *v == value) =>
                    {
                        self.transform_typing = None;
                    }
                    Field::Calibration => {
                        if let Some(calibration) = &mut self.calibration {
                            calibration.focused = false;
                        }
                        if self.params.typing == Some(field) {
                            self.params.typing = None;
                        }
                    }
                    Field::SketchOffset if self.params.typing == Some(field) => {
                        self.params.typing = None;
                        self.apply_sketch_offset(cx);
                    }
                    Field::PartnerTeeth if self.params.typing == Some(field) => {
                        self.params.typing = None;
                    }
                    _ => {}
                }
                self.apply_typed_numbers(cx);
            }
            NumberMessage::SetUnits(units) => {
                if units != Self::units(&cx.read()) {
                    self.set_units(cx, units);
                }
            }
            NumberMessage::NumberText(field, text) => {
                match field {
                    Field::Step(number) => self.note_number_edit(&cx.read(), number, false),
                    Field::SketchPattern(value) => self.note_pattern_edit(&cx.read(), value),
                    Field::PolygonSides => self.note_polygon_typing(&cx.read()),
                    Field::TextHeight => self.note_text_typing(&cx.read()),
                    Field::SketchFillet(value) => self.note_fillet_typing(&cx.read(), value),
                    Field::PartnerTeeth if self.params.typing != Some(field) => {
                        self.partner_before.clone_from(&self.partner_teeth);
                    }
                    Field::SketchTransform(value) => {
                        self.note_transform_typing(&cx.read(), value);
                    }
                    _ => {}
                }
                self.update_number_text(cx, field, text);
            }
            NumberMessage::NumberFocused(field) => {
                match field {
                    Field::Step(number) => {
                        self.focused_number = Some(number);
                        self.follow_set(cx, number);
                    }
                    Field::SketchPattern(value) => self.focused_pattern = Some(value),
                    Field::PolygonSides => self.polygon_focused = true,
                    Field::Calibration => {
                        if let Some(calibration) = &mut self.calibration {
                            calibration.focused = true;
                        }
                    }
                    Field::SketchFillet(value) => self.note_fillet_typing(&cx.read(), value),
                    Field::SketchTransform(value) => {
                        self.note_transform_typing(&cx.read(), value);
                    }
                    _ => {}
                }
                if self.params.typing != Some(field) {
                    self.params.typing = None;
                }
            }
        }
        iced::Task::none()
    }
}

impl PartWorkspace {
    /// The unit entries of the title box menu.
    pub(crate) fn units_menu_items(cx: &ViewCx<'_>) -> Vec<icara::MenuItem<Message>> {
        use icara::menu_item;
        use modeling_module::expression::{AngleUnit, LengthUnit, Units};
        let units = Self::units(cx);
        let lengths = LengthUnit::ALL
            .into_iter()
            .map(|length| {
                menu_item(
                    length.name(),
                    Some(Message::Number(NumberMessage::SetUnits(Units {
                        length,
                        ..units
                    }))),
                )
                .checked(length == units.length)
            })
            .collect();
        let angles = AngleUnit::ALL
            .into_iter()
            .map(|angle| {
                menu_item(
                    angle.name(),
                    Some(Message::Number(NumberMessage::SetUnits(Units {
                        angle,
                        ..units
                    }))),
                )
                .checked(angle == units.angle)
            })
            .collect();
        vec![
            menu_item(format!("Length: {}", units.length.name()), None).submenu(lengths),
            menu_item(format!("Angle: {}", units.angle.name()), None).submenu(angles),
        ]
    }
}
