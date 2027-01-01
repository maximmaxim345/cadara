//! Number fields: every numeric input of the app parses, shows and updates through here.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::draft::DraftBatch;

use modeling_module::expression::{Expression, ExpressionError, Units};
pub use modeling_module::number::{Input, Number, Unit};
use modeling_module::operation::sketch_fillet::FilletValue;
use modeling_module::operation::sketch_transform::TransformValue;
use modeling_module::persistent_data::{PersistentData, Step};
use modeling_module::session_data::{SessionChange, TransformDraft};
use modeling_module::tool::expressions::is_shown;
use modeling_module::tool::sizes::Rounding;
use modeling_workspace::viewport::ruler::Measure;
use project::{DataId, ProjectView};
use std::borrow::Cow;

/// The units numbers of `part`, the data `data`, show and read in.
pub fn units_of(view: &ProjectView, data: DataId, part: &PersistentData) -> Units {
    assembly_module::host_of(view, data)
        .map_or_else(|| part.units(), |(_, assembly)| assembly.units())
}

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
    SketchFillet(FilletValue),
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
    /// The `fx` of a number field: lists the parameters for its text before the caret, `None`
    /// closes the list.
    Names(Field, Option<String>),
    /// Puts a listed name at the caret of the number field being typed into.
    PutName(Field, String),
    /// Tab outside widgets that take it, moving the ring that way.
    TabKey(icara::focus::Direction),
    /// Tab moved the ring to this number field, or to a control before it.
    RingAt(Option<iced::widget::Id>),
    /// A character typed outside text fields that goes into a number.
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
    /// The units of the document: an inline part has those of its assembly.
    pub(crate) fn units(cx: &ViewCx<'_>) -> Units {
        units_of(cx.view, cx.data, Self::persistent(cx))
    }

    /// The unit whose round numbers new sizes and drags use.
    pub(crate) fn rounding(cx: &ViewCx<'_>) -> Rounding {
        Rounding::of(Self::units(cx))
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
        let read = self.read_field(cx, field, text)?;
        Ok(self.shown_value(cx, field, text).unwrap_or(read))
    }

    /// The value `field` holds, or held when typing into it started, that it shows rounded as `text`.
    fn shown_value(&self, cx: &ViewCx<'_>, field: Field, text: &str) -> Option<f64> {
        let held = match field {
            Field::Step(number) => [
                self.typed_from(number),
                Self::draft(cx).and_then(|d| number.get(&d.item.operation)),
            ],
            Field::Dimension => [self.dimension_edit.as_ref().map(|e| e.ruler.value), None],
            Field::Calibration => [Self::calibration_measured(cx), None],
            Field::SketchPattern(value) => self.pattern_started_and_now(cx, value),
            Field::SketchFillet(value) => self.fillet_started_and_now(cx, value),
            Field::SketchTransform(value) => self.transform_started_and_now(cx, value),
            Field::TextHeight => [
                self.text_typing.as_ref().map(|(height, _)| *height),
                Self::text_draft(cx).map(|edit| edit.text.height),
            ],
            Field::SketchOffset
            | Field::SectionOffset
            | Field::DrawSize
            | Field::PolygonSides
            | Field::PartnerTeeth => return None,
        };
        let unit = self.field_unit(field);
        let shows = |held: &f64| Self::value_text(cx, unit, *held) == text.trim();
        held.into_iter().flatten().find(shows)
    }

    fn read_field(&self, cx: &ViewCx<'_>, field: Field, text: &str) -> Result<f64, String> {
        if let Field::Step(number) = field {
            return Self::tool(cx).evaluate(number, text, &Self::outer_parameters(cx));
        }
        let value = Expression::new(text, Self::units(cx))
            .evaluate(self.field_unit(field), &Self::scope_parameters(cx))
            .map_err(|e| match e {
                ExpressionError::Invalid => self.field_hint(field).to_string(),
                e => e.to_string(),
            })?;
        if let Some(refusal) = self.field_unit(field).size_refusal(value) {
            if !self.shows_held(cx, field, value) {
                return Err(refusal.to_string());
            }
        }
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
                value > 0.0 && (fillet != FilletValue::Angle || value < 180.0)
            }
        };
        if accepted {
            Ok(value)
        } else {
            Err(self.field_hint(field).to_string())
        }
    }

    /// Whether `value` is the one `field` holds already, as the field shows it.
    fn shows_held(&self, cx: &ViewCx<'_>, field: Field, value: f64) -> bool {
        let held = match field {
            Field::Dimension => self.dimension_edit.as_ref().map(|e| e.ruler.value),
            Field::SketchOffset => Self::active_sketch(cx).map(|(_, s)| s.plane.offset()),
            Field::SketchPattern(pattern) => {
                Self::pattern_draft(cx).and_then(|e| pattern.get(&e.pattern.kind))
            }
            Field::SketchFillet(fillet) => {
                Self::fillet_draft(cx).map(|e| e.dialog.values.get(fillet))
            }
            Field::SketchTransform(transform) => {
                Self::transform_draft(cx).map(|e| e.dialog.values.get(transform))
            }
            Field::SectionOffset => self.analysis.section_offset(),
            Field::Step(_)
            | Field::Calibration
            | Field::DrawSize
            | Field::PolygonSides
            | Field::PartnerTeeth
            | Field::TextHeight => None,
        };
        let shown = |value| Self::value_text(cx, self.field_unit(field), value);
        held.is_some_and(|held| shown(held) == shown(value))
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

    /// Whether `text` is a number only begun in the field or box of `number`, with nothing wrong yet.
    pub(crate) fn begins(&self, number: Number, text: &str) -> bool {
        self.typed_number() == Some(number) && workspace_kit::ui::numbers::unfinished(text)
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
            Field::SketchFillet(FilletValue::Angle) => {
                crate::constraint_tool::words::sketch_chamfer_angle()
            }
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

    /// The text of a stored formula of a field of `unit`, meaning the same typed now.
    pub(crate) fn formula_text(cx: &ViewCx<'_>, expression: &Expression, unit: Unit) -> String {
        expression.text_in(Self::units(cx), Some(unit), &Self::scope_parameters(cx))
    }

    /// The expression to store for typed text, `None` for a plain number.
    pub(crate) fn typed_expression(cx: &ViewCx<'_>, text: &str) -> Option<Expression> {
        let expression = Expression::new(text.trim(), Self::units(cx));
        (!expression.is_plain()).then_some(expression)
    }

    /// Whether `input` of step `step_id` reads `expression`, also as typed in another unit.
    fn holds_formula(
        cx: &ViewCx<'_>,
        step_id: uuid::Uuid,
        input: Input,
        expression: Option<&Expression>,
    ) -> bool {
        Self::tool(cx).holds_expression(step_id, input, expression, &Self::outer_parameters(cx))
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
            || Self::holds_formula(&cx.read(), step_id, input, expression.as_ref())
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
        let read = cx.read();
        let outer = Self::outer_parameters(&read);
        let writes = Self::tool(&read).set_expression(step_id, input, expression, &outer);
        Self::commit_writes(cx, writes);
    }

    pub(crate) fn units_menu_items(cx: &ViewCx<'_>) -> Vec<icara::MenuItem<Message>> {
        workspace_kit::units::menu_items(Self::units(cx), |units| {
            Message::Number(NumberMessage::SetUnits(units))
        })
    }

    /// Switches the units of the document, for an inline part those of its assembly.
    fn set_units(cx: &mut Cx<'_>, units: Units) {
        let view = cx.view.clone();
        let host = assembly_module::host_of(&view, cx.data)
            .and_then(|(host, _)| view.open_data_by_id::<assembly_module::AssemblyModule>(host));
        let Some(host) = host else {
            Self::commit_writes(cx, modeling_module::tool::units::switch(units));
            return;
        };
        Self::commit(cx, |_, cb| {
            for change in host.persistent.change_units(units) {
                host.apply_persistent(change, cb);
            }
        });
    }

    /// Writes the old units out in the texts being typed once the document's changed, here, in another tab or by Undo.
    pub(crate) fn follow_units(&mut self, cx: &mut Cx<'_>) {
        let units = Self::units(&cx.read());
        let Some(before) = self.typed_in.replace(units).filter(|b| *b != units) else {
            return;
        };
        let scope = Self::scope_parameters(&cx.read());
        let retyped = |text: &str, unit: Unit| {
            Expression::new(text.trim(), before).text_in(units, Some(unit), &scope)
        };
        // A field still showing what is stored keeps following it.
        if let Some(draft) = Self::draft(&cx.read()).map(|d| d.item.clone()) {
            self.numbers.retain(|number, text| {
                let input = Input::Number(*number);
                let stored = draft.expressions.iter().find(|(i, _)| *i == input);
                let typed = Expression::new(text.trim(), before);
                let unit = number.unit();
                let shown = |value| workspace_kit::ui::numbers::value_text(before, unit, value);
                !stored.map_or_else(
                    || (number.get(&draft.operation)).is_some_and(|v| shown(v) == typed.text),
                    |(_, e)| is_shown(e, &typed, unit, &scope),
                )
            });
        }
        for (number, text) in &mut self.numbers {
            *text = retyped(text, number.unit());
        }
        if let Some(text) = self
            .calibration
            .as_mut()
            .and_then(|calibration| calibration.distance.as_mut())
        {
            *text = retyped(text, Unit::Millimeter);
        }
        Self::change_pattern(cx, |edit| {
            for (value, text) in &mut edit.texts {
                *text = retyped(text, value.number().unit());
            }
        });
        Self::change_fillet(cx, |edit| {
            for (value, text) in &mut edit.texts {
                *text = retyped(text, crate::sketch_fillets::fillet_unit(*value));
            }
        });
        // Only the field texts change. Keep the previews and their undo steps intact.
        if let Some(mut edit) = Self::text_draft(&cx.read()).cloned() {
            if let Some(text) = &mut edit.height_text {
                *text = retyped(text, Unit::Millimeter);
                Self::commit_session(cx, SessionChange::SetSketchText(Some(edit)));
            }
        }
        if let Some((_, Some(text))) = &mut self.text_typing {
            *text = retyped(text, Unit::Millimeter);
        }
        let retype_move = |edit: &mut TransformDraft| {
            for (value, text) in &mut edit.texts {
                *text = retyped(text, crate::sketch_transforms::transform_unit(*value));
            }
        };
        if let Some(mut edit) = Self::transform_draft(&cx.read()).cloned() {
            retype_move(&mut edit);
            Self::commit_session(cx, SessionChange::SetSketchTransform(Some(edit)));
        }
        if let Some((_, edit)) = &mut self.transform_typing {
            retype_move(edit);
        }
        self.sync_offset_input(&cx.read());
        self.analysis.sync_section_offset(units);
        let dimension_unit = self.field_unit(Field::Dimension);
        if let Some(edit) = &mut self.dimension_edit {
            let shown =
                |units| Self::dimension_text_in(&cx.read(), units, &edit.ruler, edit.existing);
            edit.input = if edit.input == shown(before) {
                shown(units)
            } else {
                retyped(&edit.input, dimension_unit)
            };
        }
        if self.params.edit.is_some() {
            let reads = self.parameter_reads(&cx.read());
            if let Some(edit) = &mut self.params.edit {
                workspace_kit::units::follow_edit(edit, before, &reads);
            }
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

    /// What a sketch dialog asks for next over its number `hints`, which stands above the footer as in
    /// a step dialog.
    pub(crate) fn prompt_above_footer<'a>(
        &self,
        prompt: impl iced::widget::text::IntoFragment<'a>,
        hints: Option<iced::Element<'a, Message>>,
    ) -> iced::Element<'a, Message> {
        iced::widget::column![icara::prompt_line(prompt, self.prompt_blink.is_some())]
            .push(hints)
            .spacing(4)
            .into()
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
        let begun = matches!(field, Field::Step(number) if self.begins(number, &text));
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
        // The label of a polygon's sides says what they count.
        let suffix = if field == Field::PolygonSides {
            ""
        } else {
            Self::units(cx).suffix(unit)
        };
        let mut input = icara::value_field(label, text, suffix)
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
        let error = evaluated.err().filter(|_| checked && !begun);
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
        self.with_names(cx, field, input, suggestions)
    }

    /// `input` of `field` with its `fx` and the list open below it: of the names the `fx` opened or
    /// the `suggestions` while a name is typed.
    fn with_names<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        field: Field,
        input: icara::ValueField<'a, Message>,
        suggestions: Vec<Suggestion>,
    ) -> iced::Element<'a, Message> {
        let names = self.params.names.as_ref().filter(|(of, _)| *of == field);
        let input = input.names(names.is_some(), move |before| {
            Message::Number(NumberMessage::Names(field, before))
        });
        if let Some((_, before)) = names {
            let reads = self.parameter_reads(cx);
            let list = workspace_kit::parameters::name_list(&reads, before, |name| {
                Message::Number(NumberMessage::PutName(field, name))
            });
            return icara::drop_while_typing(input, Some(list));
        }
        if suggestions.is_empty() {
            return icara::drop_below(input, None);
        }
        let reads = self.parameter_reads(cx);
        icara::drop_below(
            input,
            workspace_kit::parameters::suggestion_list(suggestions, &reads, |suggestion| {
                Message::Number(NumberMessage::Suggest(field, suggestion))
            }),
        )
    }

    pub(crate) fn update_number_text(&mut self, cx: &mut Cx<'_>, field: Field, text: String) {
        let text = workspace_kit::ui::numbers::formula_text(text);
        self.params.typing = Some(field);
        self.params.names = None;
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
        self.restart_transform(cx);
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
        let same = match (&expression, stored) {
            (Some(typed), Some(stored)) => {
                is_shown(stored, typed, number.unit(), &Self::scope_parameters(cx))
            }
            (None, None) => true,
            _ => false,
        };
        if !same {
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
                |(_, expression)| Self::formula_text(cx, expression, number.unit()),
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
            NumberMessage::Names(field, before) => {
                self.params.names = before.map(|before| (field, before));
            }
            NumberMessage::PutName(field, name) => {
                self.params.names = None;
                let put = icara::type_in_place(move |text, selection| {
                    workspace_kit::parameters::put_name(text, selection, &name)
                });
                return iced::advanced::widget::operate(put)
                    .map(move |text| Message::Number(NumberMessage::NumberText(field, text)));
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
                self.params.names = None;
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
                    Self::set_units(cx, units);
                    self.follow_units(cx);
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
                self.params.names = None;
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
