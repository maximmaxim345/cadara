//! The Parameters panel: named values of the document that number fields use.

use crate::row_selection::RowSelection;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::design_panel::MenuTarget;
use crate::numbers::{Field, Unit};
use crate::parts_panel::PanelMessage;

use assembly_module::AssemblyModule;
use modeling_module::expression::{self, Expression, Parameter, Units};
use modeling_module::operation::ModelingOperation;
use modeling_module::parameters::Parameters;
use modeling_module::persistent_data::{Fitted, ModelingTransaction, ParameterReads};
use modeling_module::session_data::SessionChange;
use std::sync::Arc;
use uuid::Uuid;

pub use workspace_kit::parameters::ParamMessage;
use workspace_kit::parameters::{ParamEdit, Row, EXPRESSION_FIELD, NAME_FIELD};
use workspace_kit::placements::{self, Placement};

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

/// The rows of the Parameters panel, with everything they show.
#[derive(Debug)]
pub struct ShownRows {
    units: Units,
    parameters: Parameters,
    outer: Vec<Parameter>,
    placements: Option<Vec<Placement>>,
    inputs: Vec<(Unit, Expression)>,
    reads: Arc<ParameterReads>,
    rows: Option<Vec<Row>>,
}

/// The expression `parameter` shows, with the unit it is read in after a value without one.
pub fn shown_expression(reads: &ParameterReads, parameter: &Parameter) -> String {
    let text = if expression::is_literal(&parameter.expression.text) {
        reads.with_unit(parameter).expression.text
    } else {
        reads.text(parameter)
    };
    expression::spaced_units(&text)
}

/// The value next to a row, unless the expression is a number in `units`.
fn shown_value(reads: &ParameterReads, parameter: &Parameter, units: Units) -> Option<String> {
    let taken = reads.with_unit(parameter);
    if let Some(suffix) = reads.read_as(parameter) {
        let value = parameter
            .expression
            .evaluate(Unit::Count, reads.scope())
            .ok()?;
        let value = workspace_kit::ui::numbers::format_value(value);
        return Some(format!("read as {value} {suffix}"));
    }
    if expression::is_literal(&parameter.expression.text) && !taken.expression.is_foreign_in(units)
    {
        return None;
    }
    if taken == *parameter {
        return workspace_kit::parameters::value_text(parameter, reads.scope(), units);
    }
    workspace_kit::parameters::value_in(&taken, reads.scope(), reads.unit(parameter), units)
        .map(|value| format!("= {value}"))
}

/// The rows of the part's own parameters, noting their values at `placements`.
fn rows(cx: &ViewCx<'_>, reads: &ParameterReads, placements: Option<&[Placement]>) -> Vec<Row> {
    let units = PartWorkspace::units(cx);
    let table = PartWorkspace::persistent(cx).parameters();
    let placed: Vec<_> = placements
        .unwrap_or_default()
        .iter()
        .map(|placement| {
            let reads = if placement.overrides.is_empty() {
                reads.clone()
            } else {
                PartWorkspace::placed_reads(cx, placement)
            };
            (placement.clone(), reads)
        })
        .collect();
    table
        .iter()
        .map(|parameter| Row {
            name: parameter.name.clone(),
            expression: shown_expression(reads, parameter),
            value: shown_value(reads, parameter, units),
            notes: placements::row_notes(parameter, table, reads, &placed, units),
        })
        .collect()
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
                    opened: String::new(),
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
                if self.params.selected.as_ref() != Some(&name) {
                    self.params.shown_uses.clear();
                }
                self.params.selected = Some(name);
                self.rows = RowSelection::default();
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
        let text = self.parameter_reads(&cx.read()).text(parameter);
        self.params.edit = Some(ParamEdit {
            original: Some(name),
            name: parameter.name.clone(),
            expression: text.clone(),
            opened: text,
        });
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
        workspace_kit::parameters::edit_error(
            Self::persistent(cx).parameters(),
            &Self::outer_parameters(cx),
            edit,
            Self::units(cx),
        )
    }

    /// The expression to store for `parameter` typed into its row.
    fn fitted(cx: &ViewCx<'_>, parameter: &Parameter) -> Fitted {
        Self::persistent(cx).fitting(
            parameter,
            &Self::outer_parameters(cx),
            Self::draft(cx).map(|d| &d.item),
        )
    }

    /// What becomes of the typed row, where that is not what the document's units say.
    fn edit_note(cx: &ViewCx<'_>, edit: &ParamEdit) -> Option<String> {
        let units = Self::units(cx);
        let own = Self::persistent(cx).parameters();
        let set = workspace_kit::parameters::saved(own, edit.clone(), units).set?;
        let note = Self::fitted(cx, &set).note?;
        Some(workspace_kit::parameters::typed_note(&note, units))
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
        let part = Self::persistent(&cx.read());
        let saved =
            workspace_kit::parameters::saved(part.parameters(), edit, Self::units(&cx.read()));
        let name = saved.name;
        let renamed = saved.renamed;
        let set = saved.set.map(|parameter| Parameter {
            expression: Self::fitted(&cx.read(), &parameter).expression,
            ..parameter
        });
        let mut transactions: Vec<ModelingTransaction> = set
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
            crate::draft::record_persistent(data, cb, transactions);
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

    /// How the part reads its parameters, reading its formulas again only once they changed.
    pub(crate) fn parameter_reads(&self, cx: &ViewCx<'_>) -> Arc<ParameterReads> {
        self.with_rows(cx, |shown| shown.reads.clone())
    }

    /// The part's own rows of the Parameters panel, made again only once something they show changed.
    pub(crate) fn parameter_rows(&self, cx: &ViewCx<'_>) -> Vec<Row> {
        self.with_rows(cx, |shown| {
            shown
                .rows
                .get_or_insert_with(|| rows(cx, &shown.reads, shown.placements.as_deref()))
                .clone()
        })
    }

    fn with_rows<T>(&self, cx: &ViewCx<'_>, read: impl FnOnce(&mut ShownRows) -> T) -> T {
        let part = Self::persistent(cx);
        let draft = Self::draft(cx).map(|d| &d.item);
        let outer = Self::outer_parameters(cx);
        let placements = Self::placements(cx);
        let mut shown = self.parameter_rows.borrow_mut();
        let current = shown.as_ref().is_some_and(|shown| {
            shown.units == part.units()
                && shown.parameters == *part.parameters()
                && shown.outer == outer
                && shown.placements == placements
                && part
                    .inputs(draft)
                    .eq(shown.inputs.iter().map(|(unit, e)| (*unit, e)))
        });
        if !current {
            *shown = None;
        }
        read(shown.get_or_insert_with(|| ShownRows {
            units: part.units(),
            parameters: part.parameters().clone(),
            reads: Arc::new(part.parameter_reads(&outer, draft)),
            outer,
            placements,
            inputs: part.inputs(draft).map(|(u, e)| (u, e.clone())).collect(),
            rows: None,
        }))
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
            rows: self.parameter_rows(cx),
            outer,
            edit,
            error: edit.and_then(|edit| Self::edit_error(cx, edit)),
            note: edit.and_then(|edit| Self::edit_note(cx, edit)),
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
