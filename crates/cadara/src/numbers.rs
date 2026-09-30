//! Labelled numeric inputs of the step dialogs, with their units.

use crate::{App, Message};
pub use modeling_module::number::{Number, Unit};
use modeling_workspace::viewport::ruler::Measure;

/// A value for a number field with 2 decimals, trailing zeros trimmed.
pub fn format_value(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    let text = format!("{rounded:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_string()
}

/// Parses number field text in `unit`, `None` when it is not a finite number.
///
/// Lengths accept a unit suffix (model units are mm): "0.5", "10mm",
/// "1.2cm", "0.5in", "2m". Angles accept "deg" or a degree sign.
pub fn parse(unit: Unit, input: &str) -> Option<f64> {
    let t = input.trim();
    let value = match unit {
        Unit::Millimeter => {
            let (number, factor) = [("mm", 1.0), ("cm", 10.0), ("in", 25.4), ("m", 1000.0)]
                .into_iter()
                .find_map(|(suffix, factor)| t.strip_suffix(suffix).map(|v| (v.trim(), factor)))
                .unwrap_or((t, 1.0));
            number.parse::<f64>().ok()? * factor
        }
        Unit::Degree => t
            .strip_suffix("deg")
            .or_else(|| t.strip_suffix('\u{b0}'))
            .unwrap_or(t)
            .trim()
            .parse::<f64>()
            .ok()?,
        Unit::Count => f64::from(t.parse::<u32>().ok()?),
    };
    value.is_finite().then_some(value)
}

/// A number input of the app. Every one parses, shows and updates through this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// A number of the drafted step's dialog.
    Step(Number),
    /// The value of the dimension being typed.
    Dimension,
    SketchOffset,
    SectionOffset,
}

impl App {
    pub(crate) fn field_unit(&self, field: Field) -> Unit {
        match field {
            Field::Step(number) => number.unit(),
            Field::Dimension => match self.dimension_edit.as_ref().map(|e| e.ruler.measure) {
                Some(Measure::Angle) => Unit::Degree,
                _ => Unit::Millimeter,
            },
            Field::SketchOffset | Field::SectionOffset => Unit::Millimeter,
        }
    }

    /// Parses the field's text, `None` when the field does not accept it.
    pub(crate) fn parse_field(&self, field: Field, text: &str) -> Option<f64> {
        match field {
            Field::Step(number) => parse(number.unit(), text).filter(|v| number.accepts(*v)),
            _ => parse(self.field_unit(field), text),
        }
    }

    /// The line under a field whose text it does not accept.
    fn field_hint(&self, field: Field) -> &'static str {
        match field {
            Field::Step(number) => number.hint(),
            _ if self.field_unit(field) == Unit::Degree => "Enter an angle, like 30",
            Field::Dimension => "Enter a length, like 5 or 5 mm",
            _ => "Enter a length, like 5 or 5 mm.",
        }
    }

    /// The labelled input of `field` showing `text`, flagged when it does not parse.
    pub(crate) fn number_field<'a>(
        &self,
        field: Field,
        label: &'a str,
        text: impl Into<std::borrow::Cow<'a, str>>,
    ) -> icara::field::ValueField<'a, Message> {
        let text = text.into();
        let error = self
            .parse_field(field, &text)
            .is_none()
            .then(|| self.field_hint(field));
        icara::value_field(label, text, self.field_unit(field).suffix())
            .on_input(move |text| Message::NumberText(field, text))
            .error(error)
    }

    pub(crate) fn update_number_text(&mut self, field: Field, text: String) {
        match field {
            Field::Step(number) => self.step_number_input(number, text),
            Field::Dimension => {
                if let Some(edit) = &mut self.dimension_edit {
                    edit.input = text;
                }
            }
            Field::SketchOffset => self.offset_input = text,
            Field::SectionOffset => self.set_section_offset(text),
        }
    }
}
