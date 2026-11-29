//! The Parameters panel: named values of the document that number fields use.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::design_panel::MenuTarget;
use crate::part::numbers::{format_value, Field, Unit};
use crate::part::parts_panel::PanelMessage;

use icara::menu_item;
use modeling_module::expression::{self, AngleUnit, Expression, Parameter};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::SessionChange;
use uuid::Uuid;

const NAME_FIELD: &str = "parameter-name";
const EXPRESSION_FIELD: &str = "parameter-expression";
/// Widest the name column of the Parameters rows grows, past which names end in an ellipsis.
const NAME_COLUMN_MAX: f32 = 90.0;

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
    /// Opens the row for editing with its value selected.
    EditValue(String),
    Select(String),
    NameInput(String),
    ExpressionInput(String),
    Commit,
    AskDelete(String),
    ConfirmDelete,
    CancelDelete,
    ShowUses(String),
}

impl PartWorkspace {
    pub(crate) fn update_parameters(
        &mut self,
        cx: &mut Cx<'_>,
        message: ParamMessage,
    ) -> iced::Task<Message> {
        match message {
            ParamMessage::Add => {
                self.menu = None;
                self.params.edit = Some(ParamEdit {
                    original: None,
                    name: String::new(),
                    expression: String::new(),
                });
                cx.shared.params_collapsed = false;
                cx.shared.params_opened = true;
                return icara::system_keyboard::focus(NAME_FIELD);
            }
            ParamMessage::Edit(name) => return self.edit_parameter(cx, name, NAME_FIELD),
            ParamMessage::EditValue(name) => {
                return self.edit_parameter(cx, name, EXPRESSION_FIELD);
            }
            ParamMessage::Select(name) => {
                self.params.selected = Some(name);
                self.params.shown_uses.clear();
                self.tree_selected = None;
            }
            ParamMessage::NameInput(text) => {
                self.params.typing = None;
                if let Some(edit) = &mut self.params.edit {
                    edit.name = text;
                }
            }
            ParamMessage::ExpressionInput(text) => {
                self.params.typing = None;
                if let Some(edit) = &mut self.params.edit {
                    edit.expression = text;
                }
            }
            ParamMessage::Commit => self.commit_parameter(cx),
            ParamMessage::AskDelete(name) => {
                self.menu = None;
                if Self::parameter_uses(&cx.read(), &name).is_empty() {
                    self.delete_parameter(cx, name);
                } else {
                    self.params.confirm_delete = Some(name);
                }
            }
            ParamMessage::ConfirmDelete => {
                if let Some(name) = self.params.confirm_delete.take() {
                    self.delete_parameter(cx, name);
                }
            }
            ParamMessage::CancelDelete => self.params.confirm_delete = None,
            ParamMessage::ShowUses(name) => {
                self.menu = None;
                self.params.shown_uses = Self::parameter_uses(&cx.read(), &name);
                self.params.selected = Some(name);
            }
        }
        iced::Task::none()
    }

    /// Opens row `name` for editing with the whole text of `field` selected.
    fn edit_parameter(
        &mut self,
        cx: &mut Cx<'_>,
        name: String,
        field: &'static str,
    ) -> iced::Task<Message> {
        self.menu = None;
        let Some(parameter) = Self::persistent(&cx.read())
            .parameters()
            .iter()
            .find(|p| p.name == name)
        else {
            return iced::Task::none();
        };
        self.params.edit = Some(ParamEdit {
            original: Some(name),
            name: parameter.name.clone(),
            expression: parameter.expression.text.clone(),
        });
        cx.shared.params_opened = true;
        icara::system_keyboard::focus(field).chain(iced::widget::operation::select_all(field))
    }

    fn parameter_uses(cx: &ViewCx<'_>, name: &str) -> Vec<Uuid> {
        Self::persistent(cx).parameter_uses(name, Self::draft(cx).map(|d| &d.step))
    }

    pub(crate) fn clear_parameter_selection(&mut self) {
        self.params.selected = None;
        self.params.shown_uses.clear();
    }

    /// Removes parameter `name`, putting its value where it was used.
    fn delete_parameter(&mut self, cx: &mut Cx<'_>, name: String) {
        let value = expression::parameter_literal(&name, Self::persistent(&cx.read()).parameters());
        if let Some(value) = &value {
            self.replace_in_typed(&name, value);
        }
        let drafting = Self::draft(&cx.read()).is_some();
        Self::commit(cx, |data, cb| {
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
        for text in self.numbers.values_mut() {
            *text = expression::replace_name(text, from, to);
        }
        if let Some(edit) = &mut self.dimension_edit {
            edit.input = expression::replace_name(&edit.input, from, to);
        }
        self.offset_input = expression::replace_name(&self.offset_input, from, to);
        if let Some(input) = self.analysis.section_offset_input_mut() {
            *input = expression::replace_name(input, from, to);
        }
    }

    /// Tab outside the name field of a parameter row being typed moves to its expression.
    pub(crate) fn tab_in_parameter(&self) -> Option<iced::Task<Message>> {
        self.params.edit.as_ref()?;
        Some(
            icara::system_keyboard::focus(EXPRESSION_FIELD)
                .chain(iced::widget::operation::select_all(EXPRESSION_FIELD)),
        )
    }

    /// Why the typed row cannot be saved, `None` when it can.
    fn edit_error(cx: &ViewCx<'_>, edit: &ParamEdit) -> Option<String> {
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
        let parameters = Self::persistent(cx).parameters();
        if edit.original.as_deref() != Some(name) && parameters.iter().any(|p| p.name == name) {
            return Some(format!(
                "There already is a parameter \u{201c}{name}\u{201d}."
            ));
        }
        if edit.expression.trim().is_empty() {
            return Some("Enter a value, like 10 mm.".into());
        }
        let candidate = Self::edited_parameters(cx, edit);
        expression::parameter_value(name, &candidate)
            .err()
            .map(|e| e.to_string())
    }

    /// The parameters as they are after saving `edit`.
    fn edited_parameters(cx: &ViewCx<'_>, edit: &ParamEdit) -> Vec<Parameter> {
        let name = edit.name.trim();
        let mut parameters: Vec<Parameter> = Self::persistent(cx)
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
            expression: Expression::new(edit.expression.trim(), Self::units(cx)),
        });
        parameters
    }

    fn commit_parameter(&mut self, cx: &mut Cx<'_>) {
        let Some(edit) = self.params.edit.clone() else {
            return;
        };
        if edit.original.is_none() && edit.name.trim().is_empty() {
            self.params.edit = None;
            return;
        }
        if Self::edit_error(&cx.read(), &edit).is_some() {
            return;
        }
        self.params.edit = None;
        let name = edit.name.trim().to_string();
        let text = edit.expression.trim().to_string();
        let old = edit.original.as_ref().and_then(|original| {
            Self::persistent(&cx.read())
                .parameters()
                .iter()
                .find(|p| &p.name == original)
                .cloned()
        });
        let mut transactions = vec![];
        let expression = match old {
            Some(old) if old.expression.text == text => None,
            _ => Some(Expression::new(text, Self::units(&cx.read()))),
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
        Self::commit(cx, |data, cb| {
            for tx in transactions {
                data.apply_persistent(tx, cb);
            }
        });
        self.drop_vanished_picks(&cx.read());
        let parameters = Self::persistent(&cx.read()).parameters();
        if let Some(from) = renamed.filter(|o| parameters.iter().all(|p| p.name != *o)) {
            self.replace_in_typed(&from, &name);
            if Self::draft(&cx.read()).is_some() {
                Self::commit_session(
                    cx,
                    SessionChange::ReplaceParameter {
                        from,
                        to: name.clone(),
                    },
                );
            }
        }
        self.params.selected = Some(name);
    }

    /// Adds parameter `name` holding the value `field` has now.
    pub(crate) fn create_parameter_for(&self, cx: &mut Cx<'_>, field: Field, name: &str) {
        let unit = self.field_unit(field);
        let resolved = Self::draft(&cx.read()).and_then(|d| {
            Self::persistent(&cx.read())
                .resolve(&d.step, &Self::outer_parameters(&cx.read()))
                .ok()
        });
        let value = match field {
            Field::Step(number) => resolved.and_then(|s| number.get(&s.operation)),
            Field::Dimension => self.dimension_edit.as_ref().map(|e| e.ruler.value),
            Field::SketchOffset => resolved.map(|s| match s.operation {
                ModelingOperation::Sketch(sketch) => sketch.plane.offset(),
                _ => 0.0,
            }),
            Field::SectionOffset | Field::Calibration | Field::DrawSize => None,
            Field::SketchPattern(value) => {
                Self::pattern_draft(&cx.read()).and_then(|e| value.get(&e.pattern.kind))
            }
            Field::PolygonSides => {
                Self::polygon_draft(&cx.read()).map(|edit| f64::from(edit.polygon.sides))
            }
            Field::SketchFillet(value) => Self::fillet_draft(&cx.read()).map(|e| {
                let stored = e.dialog.values.get(value);
                if unit == Unit::Degree {
                    stored.to_degrees()
                } else {
                    stored
                }
            }),
        }
        .unwrap_or(0.0);
        let units = Self::units(&cx.read());
        let (suffix, stored) = match (unit, units.angle) {
            (Unit::Millimeter, _) => (units.length.suffix(), "mm"),
            (Unit::Degree, AngleUnit::Degree) => ("deg", "deg"),
            (Unit::Degree, AngleUnit::Radian) => ("rad", "deg"),
            (Unit::Count | Unit::Percent, _) => ("", ""),
        };
        let shown = Self::value_text(&cx.read(), unit, value);
        let exact = shown.parse::<f64>().is_ok_and(|v| {
            v.mul_add(units.factor(unit), -value).abs() <= 1e-9 * value.abs().max(1.0)
        });
        let text = if exact {
            format!("{shown} {suffix}")
        } else {
            format!("{value} {stored}")
        };
        Self::commit_tx(
            cx,
            ModelingTransaction::SetParameter(Parameter {
                name: name.to_string(),
                expression: Expression::new(text.trim_end(), units),
            }),
        );
    }

    /// The unit the fields reading a value without a unit take it in: a length while
    /// nothing reads it, `None` for counts or fields of different units.
    fn plain_unit(cx: &ViewCx<'_>, parameter: &Parameter) -> Option<Unit> {
        let parameters = Self::persistent(cx).parameters();
        parameter
            .expression
            .evaluate(Unit::Count, parameters)
            .ok()?;
        let units =
            Self::persistent(cx).parameter_units(&parameter.name, Self::draft(cx).map(|d| &d.step));
        match units.as_slice() {
            [] => Some(Unit::Millimeter),
            [unit @ (Unit::Millimeter | Unit::Degree)] => Some(*unit),
            _ => None,
        }
    }

    /// The expression of a row, with the unit it is read in after a number without one.
    fn parameter_expression_text(cx: &ViewCx<'_>, parameter: &Parameter) -> String {
        let text = &parameter.expression.text;
        match Self::plain_unit(cx, parameter) {
            Some(unit) if expression::is_literal(text) => {
                format!("{text} {}", parameter.expression.units.suffix(unit))
            }
            _ => expression::spaced_units(text),
        }
    }

    /// The value next to a row, unless the expression is a plain number.
    fn parameter_value_text(cx: &ViewCx<'_>, parameter: &Parameter) -> Option<String> {
        if expression::is_literal(&parameter.expression.text) {
            return None;
        }
        let parameters = Self::persistent(cx).parameters();
        if let Some(unit) = Self::plain_unit(cx, parameter) {
            let value = parameter.expression.evaluate(unit, parameters).ok()?;
            return Some(format!(
                "= {} {}",
                Self::value_text(cx, unit, value),
                Self::units(cx).suffix(unit)
            ));
        }
        let value = expression::parameter_value(&parameter.name, parameters);
        Some(match value {
            Ok(value) => format!(
                "= {}",
                value.display(Self::units(cx), |shown, unit| match unit {
                    Unit::Count => format_value(shown),
                    _ => Self::shown_text(cx, unit, shown),
                })
            ),
            Err(e) => e.to_string(),
        })
    }

    /// The name and value fields of a row being typed, with why it cannot be saved.
    fn parameter_editor<'a>(cx: &ViewCx<'_>, edit: &'a ParamEdit) -> iced::Element<'a, Message> {
        use icara::theme::{DANGER, TEXT_CAPTION};
        use iced::widget::{column, row, text};

        let field = |id, hint, value: &'a str, on_input: fn(String) -> ParamMessage, portion| {
            let input = icara::inline_text_hint(
                hint,
                id,
                value,
                move |t| Message::Params(on_input(t)),
                Message::Params(ParamMessage::Commit),
            );
            icara::system_keyboard(
                icara::select_on_focus(
                    input.width(iced::Length::FillPortion(portion)),
                    None,
                    None,
                    None,
                ),
                value,
            )
        };
        let fields = icara::tab_to(
            row![
                field(NAME_FIELD, "Name", &edit.name, ParamMessage::NameInput, 2),
                field(
                    EXPRESSION_FIELD,
                    "Value",
                    &edit.expression,
                    ParamMessage::ExpressionInput,
                    3
                ),
            ]
            .spacing(4),
            NAME_FIELD,
            EXPRESSION_FIELD,
        );
        let error = (!edit.name.trim().is_empty() || !edit.expression.trim().is_empty())
            .then(|| Self::edit_error(cx, edit))
            .flatten();
        icara::commit_outside(
            column![fields]
                .push(error.map(|e| text(e).size(TEXT_CAPTION).color(DANGER)))
                .spacing(2),
            Message::Params(ParamMessage::Commit),
            Message::Escape,
        )
    }

    /// The Parameters panel folded to its title row with the number of parameters.
    pub(crate) fn folded_parameters_panel<'a>(cx: &ViewCx<'_>) -> iced::Element<'a, Message> {
        icara::folded_panel(
            "Parameters",
            Self::persistent(cx).parameters().len(),
            Message::Panel(PanelMessage::OpenParamsPanel),
        )
        .style(icara::theme::panel_translucent_style)
        .width(iced::Length::Fill)
        .into()
    }

    pub(crate) fn parameters_panel<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        use iced::widget::{column, container, row, scrollable, text};

        if cx.shared.params_collapsed {
            return Self::folded_parameters_panel(cx);
        }
        let mut rows = column![].spacing(2);
        let editing = self.params.edit.as_ref();
        let parameters = Self::persistent(cx).parameters();
        let name_widths: Vec<f32> = parameters
            .iter()
            .map(|p| icara::text_width(&p.name, icara::theme::TEXT_ROW))
            .collect();
        let name_column = name_widths
            .iter()
            .copied()
            .fold(0.0, f32::max)
            .min(NAME_COLUMN_MAX);
        for (parameter, name_width) in parameters.iter().zip(name_widths) {
            if let Some(edit) = editing.filter(|e| e.original.as_ref() == Some(&parameter.name)) {
                rows = rows.push(Self::parameter_editor(cx, edit));
                continue;
            }
            let name = parameter.name.clone();
            let name_cell = container(icara::ellipsized(
                parameter.name.clone(),
                icara::theme::TEXT_ROW,
                name_column,
            ))
            .width(name_column);
            let name_cell: iced::Element<'_, Message> = if name_width > name_column {
                icara::tooltip(name_cell, parameter.name.clone())
            } else {
                name_cell.into()
            };
            let line = row![
                name_cell,
                icara::tap_area(
                    text(Self::parameter_expression_text(cx, parameter))
                        .size(icara::theme::TEXT_ROW)
                        .width(iced::Length::Fill),
                )
                .on_press(Message::Params(ParamMessage::EditValue(name.clone())))
                .interaction(iced::mouse::Interaction::Text),
            ]
            .push(
                text(Self::parameter_value_text(cx, parameter).unwrap_or_default())
                    .size(icara::theme::TEXT_BODY)
                    .color(icara::theme::DISABLED_INK)
                    .wrapping(text::Wrapping::None),
            )
            .spacing(12)
            .align_y(iced::Alignment::Center);
            rows = rows.push(
                icara::tree_row(
                    icara::RowIcon::Icon(icara::Icon::Parameter),
                    icara::NameCell::Editor(line.into()),
                )
                .selected(self.params.selected.as_ref() == Some(&parameter.name))
                .on_press(Message::Params(ParamMessage::Select(name.clone())))
                .on_double_click(Message::Params(ParamMessage::Edit(name.clone())))
                .on_right_press(move |at| {
                    Message::OpenMenu(MenuTarget::Parameter(name.clone()), at)
                }),
            );
        }
        if let Some(edit) = editing.filter(|e| e.original.is_none()) {
            rows = rows.push(Self::parameter_editor(cx, edit));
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
            false,
            Message::Panel(PanelMessage::ToggleParamsPanel),
            Some(("+ Parameter", Message::Params(ParamMessage::Add))),
            scrollable(container(rows).padding(iced::Padding {
                left: icara::timeline::GUTTER,
                ..iced::Padding::ZERO
            }))
            .width(iced::Length::Fill),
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
    pub(crate) fn delete_parameter_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let name = self.params.confirm_delete.as_ref()?;
        let names: Vec<String> = Self::parameter_uses(cx, name)
            .into_iter()
            .filter_map(|id| Some(Self::step(cx, id)?.name))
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
}
