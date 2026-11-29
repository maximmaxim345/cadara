//! The Parameters panel: named values of the document that number fields use.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::design_panel::MenuTarget;
use crate::part::numbers::{Field, Input};
use crate::part::parts_panel::PanelMessage;

use modeling_module::expression::{self, Expression, Parameter};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::SessionChange;
use uuid::Uuid;

pub use crate::parameters::{ParamEdit, ParamMessage};
use crate::parameters::{EXPRESSION_FIELD, NAME_FIELD};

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
                return icara::system_keyboard::focus(NAME_FIELD);
            }
            ParamMessage::Edit(name) => {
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
                return icara::system_keyboard::focus(NAME_FIELD)
                    .chain(iced::widget::operation::select_all(NAME_FIELD));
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

    /// Tab in the name field of a parameter row moves to its expression.
    pub(crate) fn tab_in_parameter(&self) -> Option<iced::Task<Message>> {
        self.params.edit.as_ref()?;
        Some(icara::system_keyboard::focus(EXPRESSION_FIELD))
    }

    fn edit_error(cx: &ViewCx<'_>, edit: &ParamEdit) -> Option<String> {
        crate::parameters::edit_error(
            Self::persistent(cx).parameters(),
            &Self::outer_parameters(cx),
            edit,
            Self::units(cx),
        )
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
        let saved = crate::parameters::saved(
            Self::persistent(&cx.read()).parameters(),
            edit,
            Self::units(&cx.read()),
        );
        let name = saved.name;
        let renamed = saved.renamed.map(|(from, _)| from);
        let mut transactions: Vec<ModelingTransaction> = saved
            .set
            .into_iter()
            .map(ModelingTransaction::SetParameter)
            .collect();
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
        }
        .unwrap_or(0.0);
        let units = Self::units(&cx.read());
        let text = crate::parameters::value_parameter_text(units, unit, value);
        Self::commit_tx(
            cx,
            ModelingTransaction::SetParameter(Parameter {
                name: name.to_string(),
                expression: Expression::new(text, units),
            }),
        );
    }

    pub(crate) fn parameters_panel<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        let own = Self::persistent(cx).parameters();
        let host = assembly_module::host_parameters(cx.view, cx.data);
        let values = host.as_ref().map_or_default(|(_, table)| table.as_outer());
        let scope = own.scoped(&values);
        crate::parameters::Panel {
            own,
            outer: host
                .as_ref()
                .map(|(assembly, table)| crate::parameters::Outer {
                    heading: format!("From {}", crate::assembly::source_name(cx.view, *assembly)),
                    parameters: table,
                    values: &values,
                }),
            scope: &scope,
            units: Self::units(cx),
            edit: self.params.edit.as_ref(),
            refusal: None,
            selected: self.params.selected.as_deref(),
            collapsed: cx.shared.params_collapsed,
            wrap: Message::Params,
            on_menu: |name, at| Message::OpenMenu(MenuTarget::Parameter(name), at),
            toggle: Message::Panel(PanelMessage::ToggleParamsPanel),
            escape: Message::Escape,
        }
        .view()
    }

    pub(crate) fn parameter_menu_items(name: &str) -> Vec<icara::MenuItem<Message>> {
        crate::parameters::menu_items(name, Message::Params)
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
        Some(crate::parameters::delete_dialog(
            name,
            &names,
            Message::Params,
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
            [one] if expression.text.trim() == one => Some(one.clone()),
            _ => None,
        }
    }
}
