//! The Parameters panel: named values of the document that number fields use.

use crate::part::design_panel::MenuTarget;
use crate::part::numbers::{format_value, Field, Input, Unit};
use crate::part::parts_panel::PanelMessage;
use crate::{App, Message};
use icara::menu_item;
use modeling_module::expression::{self, AngleUnit, Expression, Parameter};
use modeling_module::operation::sketch::{Sketch, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::SessionChange;
use uuid::Uuid;

const NAME_FIELD: &str = "parameter-name";
const EXPRESSION_FIELD: &str = "parameter-expression";

/// A parameter row being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamEdit {
    /// The parameter's name before the edit, `None` for a new row.
    pub original: Option<String>,
    pub name: String,
    pub expression: String,
}

/// Per-document state of the Parameters panel and of typing into number fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParamsUi {
    pub edit: Option<ParamEdit>,
    pub selected: Option<String>,
    /// Steps highlighted by Show uses.
    pub shown_uses: Vec<Uuid>,
    pub confirm_delete: Option<String>,
    /// The number field last typed into, which shows completions.
    pub typing: Option<Field>,
}

#[derive(Debug, Clone)]
pub enum ParamMessage {
    Add,
    Edit(String),
    Select(String),
    NameInput(String),
    ExpressionInput(String),
    Commit,
    AskDelete(String),
    ConfirmDelete,
    CancelDelete,
    ShowUses(String),
}

impl App {
    pub(crate) fn update_parameters(&mut self, message: ParamMessage) -> iced::Task<Message> {
        match message {
            ParamMessage::Add => {
                self.doc.menu = None;
                self.doc.part.params.edit = Some(ParamEdit {
                    original: None,
                    name: String::new(),
                    expression: String::new(),
                });
                self.part_session.params_collapsed = false;
                return iced::widget::operation::focus(NAME_FIELD);
            }
            ParamMessage::Edit(name) => {
                self.doc.menu = None;
                let Some(parameter) = self
                    .persistent()
                    .parameters()
                    .iter()
                    .find(|p| p.name == name)
                else {
                    return iced::Task::none();
                };
                self.doc.part.params.edit = Some(ParamEdit {
                    original: Some(name),
                    name: parameter.name.clone(),
                    expression: parameter.expression.text.clone(),
                });
                return iced::widget::operation::focus(NAME_FIELD)
                    .chain(iced::widget::operation::select_all(NAME_FIELD));
            }
            ParamMessage::Select(name) => {
                self.doc.part.params.selected = Some(name);
                self.doc.part.params.shown_uses.clear();
                self.doc.part.tree_selected = None;
            }
            ParamMessage::NameInput(text) => {
                self.doc.part.params.typing = None;
                if let Some(edit) = &mut self.doc.part.params.edit {
                    edit.name = text;
                }
            }
            ParamMessage::ExpressionInput(text) => {
                self.doc.part.params.typing = None;
                if let Some(edit) = &mut self.doc.part.params.edit {
                    edit.expression = text;
                }
            }
            ParamMessage::Commit => self.commit_parameter(),
            ParamMessage::AskDelete(name) => {
                self.doc.menu = None;
                if self.parameter_uses(&name).is_empty() {
                    self.delete_parameter(name);
                } else {
                    self.doc.part.params.confirm_delete = Some(name);
                }
            }
            ParamMessage::ConfirmDelete => {
                if let Some(name) = self.doc.part.params.confirm_delete.take() {
                    self.delete_parameter(name);
                }
            }
            ParamMessage::CancelDelete => self.doc.part.params.confirm_delete = None,
            ParamMessage::ShowUses(name) => {
                self.doc.menu = None;
                self.doc.part.params.shown_uses = self.parameter_uses(&name);
                self.doc.part.params.selected = Some(name);
            }
        }
        iced::Task::none()
    }

    fn parameter_uses(&self, name: &str) -> Vec<Uuid> {
        self.persistent()
            .parameter_uses(name, self.draft().map(|d| &d.step))
    }

    pub(crate) fn clear_parameter_selection(&mut self) {
        self.doc.part.params.selected = None;
        self.doc.part.params.shown_uses.clear();
    }

    /// Removes parameter `name`, putting its value where it was used.
    fn delete_parameter(&mut self, name: String) {
        let value = expression::parameter_literal(&name, self.persistent().parameters());
        if let Some(value) = &value {
            self.replace_in_typed(&name, value);
        }
        let drafting = self.draft().is_some();
        self.commit(|data, cb| {
            if let (Some(to), true) = (&value, drafting) {
                data.apply_session(
                    SessionChange::ReplaceParameter {
                        from: name.clone(),
                        to: to.clone(),
                    },
                    cb,
                );
            }
            data.apply_persistent(ModelingTransaction::DeleteParameter { name, value }, cb);
        });
        self.clear_parameter_selection();
    }

    /// Puts `to` in place of parameter `from` in the text typed into number fields.
    fn replace_in_typed(&mut self, from: &str, to: &str) {
        for text in self.doc.part.numbers.values_mut() {
            *text = expression::replace_name(text, from, to);
        }
        if let Some(edit) = &mut self.doc.part.dimension_edit {
            edit.input = expression::replace_name(&edit.input, from, to);
        }
        self.doc.part.offset_input =
            expression::replace_name(&self.doc.part.offset_input, from, to);
        if let Some(panel) = &mut self.doc.part.section {
            panel.offset_input = expression::replace_name(&panel.offset_input, from, to);
        }
    }

    /// Tab in the name field of a parameter row moves to its expression.
    pub(crate) fn tab_in_parameter(&self) -> Option<iced::Task<Message>> {
        self.doc.part.params.edit.as_ref()?;
        Some(iced::widget::operation::focus(EXPRESSION_FIELD))
    }

    /// Why the typed row cannot be saved, `None` when it can.
    fn edit_error(&self, edit: &ParamEdit) -> Option<String> {
        let name = edit.name.trim();
        if name.is_empty() {
            return Some("Enter a name.".into());
        }
        if expression::is_unit(name) {
            return Some(format!("\u{201c}{name}\u{201d} is a unit."));
        }
        if !expression::valid_name(name) {
            return Some("Use letters, digits and _, not starting with a digit.".into());
        }
        let parameters = self.persistent().parameters();
        if edit.original.as_deref() != Some(name) && parameters.iter().any(|p| p.name == name) {
            return Some(format!(
                "There already is a parameter \u{201c}{name}\u{201d}."
            ));
        }
        if edit.expression.trim().is_empty() {
            return Some("Enter a value, like 10 mm.".into());
        }
        let candidate = self.edited_parameters(edit);
        expression::parameter_value(name, &candidate)
            .err()
            .map(|e| e.to_string())
    }

    /// The parameters as they are after saving `edit`.
    fn edited_parameters(&self, edit: &ParamEdit) -> Vec<Parameter> {
        let name = edit.name.trim();
        let mut parameters: Vec<Parameter> = self
            .persistent()
            .parameters()
            .iter()
            .filter(|p| Some(&p.name) != edit.original.as_ref())
            .cloned()
            .map(|mut p| {
                if let Some(original) = &edit.original {
                    p.expression.text =
                        expression::replace_name(&p.expression.text, original, name);
                }
                p
            })
            .collect();
        parameters.push(Parameter {
            name: name.to_string(),
            expression: Expression::new(edit.expression.trim(), self.units()),
        });
        parameters
    }

    fn commit_parameter(&mut self) {
        let Some(edit) = self.doc.part.params.edit.clone() else {
            return;
        };
        if edit.original.is_none() && edit.name.trim().is_empty() {
            self.doc.part.params.edit = None;
            return;
        }
        if self.edit_error(&edit).is_some() {
            return;
        }
        self.doc.part.params.edit = None;
        let name = edit.name.trim().to_string();
        let text = edit.expression.trim().to_string();
        let old = edit.original.as_ref().and_then(|original| {
            self.persistent()
                .parameters()
                .iter()
                .find(|p| &p.name == original)
                .cloned()
        });
        let mut transactions = vec![];
        let expression = match old {
            Some(old) if old.expression.text == text => None,
            _ => Some(Expression::new(text, self.units())),
        };
        // Setting the value under the old name leaves a `name` created meanwhile alone.
        if let Some(expression) = expression {
            transactions.push(ModelingTransaction::SetParameter(Parameter {
                name: edit.original.clone().unwrap_or_else(|| name.clone()),
                expression,
            }));
        }
        let renamed = edit.original.filter(|o| *o != name);
        if let Some(original) = &renamed {
            transactions.push(ModelingTransaction::RenameParameter {
                from: original.clone(),
                to: name.clone(),
            });
        }
        self.commit(|data, cb| {
            for tx in transactions {
                data.apply_persistent(tx, cb);
            }
        });
        let parameters = self.persistent().parameters();
        if let Some(from) = renamed.filter(|o| parameters.iter().all(|p| p.name != *o)) {
            self.replace_in_typed(&from, &name);
            if self.draft().is_some() {
                self.commit_session(SessionChange::ReplaceParameter {
                    from,
                    to: name.clone(),
                });
            }
        }
        self.doc.part.params.selected = Some(name);
    }

    /// Adds parameter `name` holding the value `field` has now.
    pub(crate) fn create_parameter_for(&mut self, field: Field, name: &str) {
        let unit = self.field_unit(field);
        let resolved = self
            .draft()
            .and_then(|d| self.persistent().resolve(&d.step).ok());
        let value = match field {
            Field::Step(number) => resolved.and_then(|s| number.get(&s.operation)),
            Field::Dimension => self.doc.part.dimension_edit.as_ref().map(|e| e.ruler.value),
            Field::SketchOffset => resolved.map(|s| match s.operation {
                ModelingOperation::Sketch(Sketch {
                    plane: SketchPlane::Offset { distance, .. },
                    ..
                }) => distance,
                _ => 0.0,
            }),
            Field::SectionOffset | Field::Calibration => None,
            Field::SketchPattern(value) => self
                .doc
                .part
                .sketch_pattern
                .as_ref()
                .and_then(|e| value.get(&e.pattern.kind)),
        }
        .unwrap_or(0.0);
        let units = self.units();
        let (suffix, stored) = match (unit, units.angle) {
            (Unit::Millimeter, _) => (units.length.suffix(), "mm"),
            (Unit::Degree, AngleUnit::Degree) => ("deg", "deg"),
            (Unit::Degree, AngleUnit::Radian) => ("rad", "deg"),
            (Unit::Count | Unit::Percent, _) => ("", ""),
        };
        let shown = self.value_text(unit, value);
        let exact = shown.parse::<f64>().is_ok_and(|v| {
            v.mul_add(units.factor(unit), -value).abs() <= 1e-9 * value.abs().max(1.0)
        });
        let text = if exact {
            format!("{shown} {suffix}")
        } else {
            format!("{value} {stored}")
        };
        self.commit_tx(ModelingTransaction::SetParameter(Parameter {
            name: name.to_string(),
            expression: Expression::new(text.trim_end(), units),
        }));
    }

    /// The value next to a row, unless the expression is a plain number.
    fn parameter_value_text(&self, parameter: &Parameter) -> Option<String> {
        if expression::is_literal(&parameter.expression.text) {
            return None;
        }
        let value = expression::parameter_value(&parameter.name, self.persistent().parameters());
        Some(match value {
            Ok(value) => format!(
                "= {}",
                value.display(self.units(), |shown, unit| match unit {
                    Unit::Count => format_value(shown),
                    _ => self.shown_text(unit, shown),
                })
            ),
            Err(e) => e.to_string(),
        })
    }

    pub(crate) fn parameters_panel(&self) -> iced::Element<'_, Message> {
        use icara::theme::{DANGER, TEXT_CAPTION};
        use iced::widget::{column, container, row, text};

        let mut rows = column![].spacing(2);
        let editing = self.doc.part.params.edit.as_ref();
        let parameters = self.persistent().parameters();
        let editor = |edit: &ParamEdit| -> iced::Element<'_, Message> {
            let fields = row![
                icara::inline_text(
                    NAME_FIELD,
                    &edit.name,
                    |t| Message::Params(ParamMessage::NameInput(t)),
                    Message::Params(ParamMessage::Commit),
                )
                .width(iced::Length::FillPortion(2)),
                icara::inline_text(
                    EXPRESSION_FIELD,
                    &edit.expression,
                    |t| Message::Params(ParamMessage::ExpressionInput(t)),
                    Message::Params(ParamMessage::Commit),
                )
                .width(iced::Length::FillPortion(3)),
            ]
            .spacing(4);
            let error = (!edit.name.trim().is_empty() || !edit.expression.trim().is_empty())
                .then(|| self.edit_error(edit))
                .flatten();
            icara::commit_outside(
                column![fields]
                    .push(error.map(|e| text(e).size(TEXT_CAPTION).color(DANGER)))
                    .spacing(2),
                Message::Params(ParamMessage::Commit),
                Message::Escape,
            )
        };
        for parameter in parameters {
            if let Some(edit) = editing.filter(|e| e.original.as_ref() == Some(&parameter.name)) {
                rows = rows.push(editor(edit));
                continue;
            }
            let name = parameter.name.clone();
            let line = row![
                text(parameter.name.clone())
                    .size(icara::theme::TEXT_ROW)
                    .width(iced::Length::FillPortion(2)),
                text(parameter.expression.text.clone())
                    .size(icara::theme::TEXT_ROW)
                    .width(iced::Length::FillPortion(3)),
            ]
            .push(
                text(self.parameter_value_text(parameter).unwrap_or_default())
                    .size(icara::theme::TEXT_BODY)
                    .color(icara::theme::DISABLED_INK)
                    .width(iced::Length::FillPortion(2)),
            )
            .spacing(6)
            .align_y(iced::Alignment::Center);
            rows = rows.push(
                icara::tree_row(
                    icara::RowIcon::Text("\u{192}x"),
                    icara::NameCell::Editor(line.into()),
                )
                .selected(self.doc.part.params.selected.as_ref() == Some(&parameter.name))
                .on_press(Message::Params(ParamMessage::Select(name.clone())))
                .on_double_click(Message::Params(ParamMessage::Edit(name.clone())))
                .on_right_press(move |at| {
                    Message::OpenMenu(MenuTarget::Parameter(name.clone()), at)
                }),
            );
        }
        if let Some(edit) = editing.filter(|e| e.original.is_none()) {
            rows = rows.push(editor(edit));
        }
        if parameters.is_empty() && editing.is_none() {
            rows = rows.push(
                container(
                    text("No parameters yet")
                        .size(icara::theme::TEXT_ROW)
                        .color(icara::theme::DISABLED_INK),
                )
                .padding([6, 6]),
            );
        }
        icara::collapsible_panel(
            "Parameters",
            self.part_session.params_collapsed,
            Message::Panel(PanelMessage::ToggleParamsPanel),
            Some(("+ Parameter", Message::Params(ParamMessage::Add))),
            container(rows).padding(iced::Padding {
                left: icara::timeline::GUTTER,
                ..iced::Padding::ZERO
            }),
        )
        .style(icara::theme::panel_translucent_style)
        .width(iced::Length::Fill)
        .into()
    }

    pub(crate) fn parameter_menu_items(name: &str) -> Vec<icara::MenuItem<Message>> {
        vec![
            menu_item(
                "Rename",
                Some(Message::Params(ParamMessage::Edit(name.to_string()))),
            )
            .shortcut("F2"),
            menu_item(
                "Delete",
                Some(Message::Params(ParamMessage::AskDelete(name.to_string()))),
            ),
            menu_item(
                "Show uses",
                Some(Message::Params(ParamMessage::ShowUses(name.to_string()))),
            ),
        ]
    }

    /// The question before deleting a parameter that steps use.
    pub(crate) fn delete_parameter_dialog(&self) -> Option<iced::Element<'_, Message>> {
        let name = self.doc.part.params.confirm_delete.as_ref()?;
        let names: Vec<String> = self
            .parameter_uses(name)
            .into_iter()
            .filter_map(|id| Some(self.step_title(&self.step(id)?)))
            .collect();
        let users = match names.as_slice() {
            [] => String::new(),
            [one] => format!(" {one} uses it and keeps its current value."),
            [rest @ .., last] => format!(
                " {} and {last} use it and keep its current value.",
                rest.join(", ")
            ),
        };
        let body = iced::widget::column![
            iced::widget::text(format!("Delete parameter \u{201c}{name}\u{201d}?{users}"))
                .size(icara::theme::TEXT_BODY),
            icara::dialog_footer(
                ("Cancel", Some(Message::Params(ParamMessage::CancelDelete))),
                ("Delete", Some(Message::Params(ParamMessage::ConfirmDelete))),
            ),
        ]
        .spacing(12);
        Some(iced::widget::opaque(
            iced::widget::container(
                icara::panel("Delete", body)
                    .style(icara::theme::panel_translucent_style)
                    .width(420),
            )
            .center(iced::Length::Fill),
        ))
    }

    /// The parameter a step input uses when its whole expression is one name.
    pub(crate) fn input_parameter(
        step: &modeling_module::persistent_data::Step,
        input: Input,
    ) -> Option<String> {
        let (_, expression) = step.expressions.iter().find(|(i, _)| *i == input)?;
        let names = expression::names(&expression.text);
        match names.as_slice() {
            [one] => Some(one.clone()),
            _ => None,
        }
    }
}
