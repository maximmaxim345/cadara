//! The Parameters panel: named values of the document that number fields use.

use crate::row_selection::RowSelection;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::design_panel::MenuTarget;
use crate::numbers::{Field, Unit};
use crate::parts_panel::PanelMessage;

use assembly_module::AssemblyModule;
use modeling_module::expression::{self, Expression, Parameter};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::{ReadParameters, SessionChange};
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use uuid::Uuid;

pub use workspace_kit::parameters::ParamMessage;
use workspace_kit::parameters::{EditError, EditField, ParamEdit, EXPRESSION_FIELD, NAME_FIELD};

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
    /// The own parameters and those of the assembly around the part, as the dialogs last read them.
    seen: ReadParameters,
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
                self.params.edit = Some(ParamEdit::default());
                cx.shared.params_collapsed = false;
                cx.shared.params_opened = true;
                return icara::system_keyboard::focus(NAME_FIELD);
            }
            ParamMessage::Edit(name) => return self.edit_parameter(cx, &name, NAME_FIELD),
            ParamMessage::EditValue(name) => {
                return self.edit_parameter(cx, &name, EXPRESSION_FIELD);
            }
            ParamMessage::Select(name) => {
                if self.params.selected.as_ref() != Some(&name) {
                    self.params.shown_uses.clear();
                }
                self.params.selected = Some(name);
                self.rows = RowSelection::default();
            }
            ParamMessage::NameInput(text) => {
                self.params.typing = None;
                if let Some(edit) = &mut self.params.edit {
                    edit.set_name(text);
                }
            }
            ParamMessage::ExpressionInput(text) => {
                self.params.typing = None;
                if let Some(edit) = &mut self.params.edit {
                    edit.set_expression(text);
                }
            }
            ParamMessage::NameEntered => {
                let edit = self.params.edit.as_ref();
                let error = edit.and_then(|edit| Self::edit_error(&cx.read(), edit));
                if error.is_some_and(|e| e.field == EditField::Value) {
                    return self.tab_in_parameter().unwrap_or_else(iced::Task::none);
                }
                self.commit_parameter(cx);
            }
            ParamMessage::Commit => self.commit_parameter(cx),
            ParamMessage::AskDelete(name) => {
                self.menu = None;
                if Self::parameter_uses(&cx.read(), &name).is_empty() {
                    self.delete_parameter(cx, name);
                } else {
                    self.params.confirm_delete = Some(name);
                    cx.request(workspace::Request::ShowView);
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
        name: &str,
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
        self.params.edit = Some(ParamEdit::of(parameter));
        cx.shared.params_opened = true;
        icara::system_keyboard::focus(field).chain(iced::widget::operation::select_all(field))
    }

    fn parameter_uses(cx: &ViewCx<'_>, name: &str) -> Vec<Uuid> {
        Self::persistent(cx).parameter_uses(name, Self::draft(cx).map(|d| &d.item))
    }

    pub(crate) fn clear_parameter_selection(&mut self) {
        self.params.selected = None;
        self.params.shown_uses.clear();
    }

    /// Removes parameter `name`, putting its value where it was used.
    fn delete_parameter(&mut self, cx: &mut Cx<'_>, name: String) {
        let value = expression::parameter_literal(&name, &Self::scope_parameters(&cx.read()));
        if let Some(value) = &value {
            if !Self::may_replace(&cx.read(), &name, value) {
                cx.request(workspace::Request::Notice(
                    workspace_kit::parameters::kept_notice(&name),
                ));
                return;
            }
        }
        Self::commit(cx, |data, cb| {
            crate::draft::record_persistent(
                data,
                cb,
                vec![ModelingTransaction::DeleteParameter {
                    name,
                    value,
                    settled: None,
                }],
            );
        });
        self.follow_parameters(cx);
        self.clear_parameter_selection();
    }

    /// Puts the new name of a parameter renamed since the last call, or the value of one deleted,
    /// into the open dialog and the text typed into number fields, by whomever it was changed.
    pub(crate) fn follow_parameters(&mut self, cx: &mut Cx<'_>) -> bool {
        if cx.read_only.is_some() {
            return false;
        }
        let now = Self::read_parameters(cx.view, cx.data).expect("the tab's part is open");
        if now == self.params.seen {
            return false;
        }
        let was = std::mem::replace(&mut self.params.seen, now);
        let replaced = Self::stand_ins(&was, &self.params.seen);
        for (from, to) in &replaced {
            self.replace_in_typed(from, to);
            if let Some((edited, _)) = &mut self.edited {
                edited.replace_parameter(from, to);
            }
            if Self::draft(&cx.read()).is_some() {
                let (from, to) = (from.clone(), to.clone());
                Self::commit_session(cx, SessionChange::ReplaceParameter { from, to });
            }
        }
        !replaced.is_empty()
    }

    /// Has a dialog left open by a tab that closed or went to the background follow from the
    /// parameters it read there.
    pub(crate) fn enter_parameters(&mut self, cx: &Cx<'_>) {
        if cx.read_only.is_some() {
            return;
        }
        if let Some(seen) = &Self::session(&cx.read()).draft_parameters {
            self.params.seen.clone_from(seen);
        }
    }

    /// Keeps the parameters the open dialog read for the tab that shows it next.
    pub(crate) fn leave_parameters(&self, cx: &mut Cx<'_>) {
        let read = cx.read();
        // Without parameters there is nothing to keep.
        let kept = Self::session(&read).draft_parameters.clone();
        let changed = kept.unwrap_or_default() != self.params.seen;
        if cx.read_only.is_none() && Self::draft(&read).is_some() && changed {
            let seen = self.params.seen.clone();
            Self::commit_session(cx, SessionChange::SetDraftParameters(seen));
        }
    }

    /// The own parameters of the part `data` in `view` and those of the assembly around it.
    pub(crate) fn read_parameters(view: &ProjectView, data: DataId) -> Option<ReadParameters> {
        let part = view.open_data_by_id::<ModelingModule>(data)?;
        let outer = model_cache::outer_parameters(view, data);
        Some((part.persistent.parameters().clone(), outer))
    }

    /// What stands in for each parameter of `was` that `now` holds under another name or no more,
    /// to be put in place in this order.
    pub(crate) fn stand_ins(
        (own, outer): &ReadParameters,
        (own_now, outer_now): &ReadParameters,
    ) -> Vec<(String, String)> {
        let scope = own.scoped(outer);
        let hidden = |name: &str| own.iter().any(|p| p.name == name);
        let mut replaced = workspace_kit::parameters::replaced(own, own_now, &scope);
        replaced.extend(
            workspace_kit::parameters::replaced(outer, outer_now, &scope)
                .into_iter()
                .filter(|(from, _)| !hidden(from)),
        );
        replaced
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
    fn edit_error(cx: &ViewCx<'_>, edit: &ParamEdit) -> Option<EditError> {
        workspace_kit::parameters::rename_too_long(edit, |from, to| Self::may_replace(cx, from, to))
            .or_else(|| {
                workspace_kit::parameters::edit_error(
                    Self::persistent(cx).parameters(),
                    &Self::outer_parameters(cx),
                    edit,
                    Self::units(cx),
                )
            })
    }

    /// Whether the part and the open dialog may take `to` in place of parameter `from`.
    fn may_replace(cx: &ViewCx<'_>, from: &str, to: &str) -> bool {
        Self::persistent(cx).may_replace_parameter(from, to)
            && Self::draft(cx).is_none_or(|draft| draft.item.may_replace_parameter(from, to))
    }

    /// Gives the row being typed what changed of its parameter outside it, a parameter deleted
    /// there leaving a new row with what was typed.
    pub(crate) fn follow_edited_parameter(&mut self, cx: &Cx<'_>) -> iced::Task<Message> {
        if cx.read_only.is_some() {
            return iced::Task::none();
        }
        let gone = workspace_kit::parameters::follow(
            &mut self.params.edit,
            Self::persistent(&cx.read()).parameters(),
        );
        gone.map_or_else(iced::Task::none, |notice| {
            self.notify(notice);
            icara::system_keyboard::focus(EXPRESSION_FIELD)
        })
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
            self.params.edit = Some(ParamEdit {
                refused: true,
                ..edit
            });
            return;
        }
        self.params.edit = None;
        let saved = workspace_kit::parameters::saved(
            Self::persistent(&cx.read()).parameters(),
            edit,
            Self::units(&cx.read()),
        );
        let name = saved.name;
        let mut transactions: Vec<ModelingTransaction> = saved
            .set
            .into_iter()
            .map(ModelingTransaction::SetParameter)
            .collect();
        if let Some(from) = saved.renamed {
            transactions.push(ModelingTransaction::RenameParameter {
                from,
                to: name.clone(),
            });
        }
        Self::commit(cx, |data, cb| {
            crate::draft::record_persistent(data, cb, transactions);
        });
        self.drop_vanished_picks(&cx.read());
        self.follow_parameters(cx);
        self.apply_typed_numbers(cx);
        self.params.selected = Some(name);
    }

    /// Adds parameter `name` holding the value `field` has now.
    pub(crate) fn create_parameter_for(&self, cx: &mut Cx<'_>, field: Field, name: &str) {
        let unit = self.field_unit(field);
        let resolved = Self::draft(&cx.read()).and_then(|d| {
            Self::persistent(&cx.read())
                .resolve(&d.item, &Self::outer_parameters(&cx.read()))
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
            Field::SketchTransform(value) => {
                Self::transform_draft(&cx.read()).map(|e| e.dialog.values.get(value))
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
        let text = workspace_kit::parameters::value_parameter_text(units, unit, value);
        Self::commit_tx(
            cx,
            ModelingTransaction::SetParameter(Parameter {
                id: Uuid::new_v4(),
                name: name.to_string(),
                expression: Expression::new(text, units),
            }),
        );
    }

    /// The unit the fields reading a value without a unit take it in: a length while
    /// nothing reads it, `None` for counts or fields of different units.
    fn plain_unit(cx: &ViewCx<'_>, parameter: &Parameter) -> Option<Unit> {
        parameter
            .expression
            .evaluate(Unit::Count, &Self::scope_parameters(cx))
            .ok()?;
        let units =
            Self::persistent(cx).parameter_units(&parameter.name, Self::draft(cx).map(|d| &d.item));
        match units.as_slice() {
            [] => Some(Unit::Millimeter),
            [unit @ (Unit::Millimeter | Unit::Degree)] => Some(*unit),
            _ => None,
        }
    }

    /// The expression of a row, with the unit it is read in after a number without one.
    pub(crate) fn parameter_expression_text(cx: &ViewCx<'_>, parameter: &Parameter) -> String {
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
        let parameters = Self::scope_parameters(cx);
        if let Some(unit) = Self::plain_unit(cx, parameter) {
            let value = parameter.expression.evaluate(unit, &parameters).ok()?;
            return Some(format!(
                "= {} {}",
                Self::value_text(cx, unit, value),
                Self::units(cx).suffix(unit)
            ));
        }
        workspace_kit::parameters::value_text(parameter, &parameters, Self::units(cx))
    }

    /// The Parameters panel folded to its title row with the number of parameters.
    pub(crate) fn folded_parameters_panel<'a>(cx: &ViewCx<'_>) -> iced::Element<'a, Message> {
        workspace_kit::parameters::folded_panel(
            Self::persistent(cx).parameters().len(),
            Message::Panel(PanelMessage::OpenParamsPanel),
        )
    }

    pub(crate) fn parameters_panel<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        if cx.shared.params_collapsed {
            return Self::folded_parameters_panel(cx);
        }
        let edit = self.params.edit.as_ref();
        let own = Self::persistent(cx).parameters();
        let host = assembly_module::host_parameters(cx.view, cx.data);
        let outer = host
            .as_ref()
            .map(|(assembly, table)| workspace_kit::parameters::Outer {
                heading: format!(
                    "From {}",
                    workspace_kit::documents::source_name(cx.view, *assembly)
                ),
                rows: table
                    .iter()
                    .map(|parameter| {
                        if own.iter().any(|p| p.name == parameter.name) {
                            return workspace_kit::parameters::Row {
                                name: parameter.name.clone(),
                                expression: expression::spaced_units(&parameter.expression.text),
                                value: Some("hidden by own".into()),
                                notes: Vec::new(),
                            };
                        }
                        let uses = cx
                            .view
                            .open_data_by_id::<AssemblyModule>(*assembly)
                            .map_or_else(Vec::new, |data| {
                                workspace_kit::documents::parameter_units(
                                    cx.view,
                                    data.persistent,
                                    &parameter.name,
                                )
                            });
                        workspace_kit::parameters::Row::new(
                            parameter,
                            table,
                            &uses,
                            Self::units(cx),
                        )
                    })
                    .collect(),
            });
        workspace_kit::parameters::Panel {
            rows: own
                .iter()
                .map(|parameter| workspace_kit::parameters::Row {
                    name: parameter.name.clone(),
                    expression: Self::parameter_expression_text(cx, parameter),
                    value: Self::parameter_value_text(cx, parameter),
                    notes: Self::parameter_notes(cx, parameter),
                })
                .collect(),
            outer,
            edit,
            error: edit.and_then(|edit| Self::edit_error(cx, edit)),
            selected: self.params.selected.as_deref(),
            wrap: Message::Params,
            on_menu: |name, at| Message::OpenMenu(MenuTarget::Parameter(name), at),
            toggle: Message::Panel(PanelMessage::ToggleParamsPanel),
            escape: Message::Escape,
            read_only: cx.read_only,
        }
        .view()
    }

    pub(crate) fn parameter_menu_items(name: &str) -> Vec<icara::MenuItem<Message>> {
        workspace_kit::parameters::menu_items(name, Message::Params)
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
        Some(workspace_kit::parameters::delete_dialog(
            name,
            &names,
            Message::Params,
        ))
    }
}
