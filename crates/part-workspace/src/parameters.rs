//! The Parameters panel: named values of the document that number fields use.

use crate::row_selection::RowSelection;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;
use workspace_kit::look_up::LookUp;

use crate::design_panel::MenuTarget;
use crate::numbers::{Field, Unit};
use crate::parts_panel::PanelMessage;

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange};
use assembly_module::AssemblyModule;
use modeling_module::expression::{self, Expression, Parameter, Units};
use modeling_module::operation::ModelingOperation;
use modeling_module::parameters::Parameters;
use modeling_module::persistent_data::{Fitted, ModelingTransaction, ParameterReads};
use modeling_module::session_data::{ReadParameters, SessionChange};
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use std::sync::Arc;
use uuid::Uuid;

pub use workspace_kit::parameters::ParamMessage;
use workspace_kit::parameters::{
    EditError, EditField, ParamEdit, Row, EXPRESSION_FIELD, NAME_FIELD,
};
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
    /// The number field whose `fx` lists the parameters, with its text before the caret.
    pub names: Option<(Field, String)>,
    /// The own parameters and those of the assembly around the part, as the dialogs last read them.
    seen: ReadParameters,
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
            notes: placements::row_notes(parameter, table, reads, &placed, units),
            ..Row::new(parameter, reads)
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
                self.params.edit = Some(ParamEdit::default());
                cx.shared.look_ups.open(LookUp::Parameters);
                return icara::system_keyboard::focus(NAME_FIELD)
                    .chain(icara::scrollable::show_focused());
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
                if Self::parameter_users(&cx.read(), &name).is_empty() {
                    self.delete_parameter(cx, &name);
                } else {
                    self.params.confirm_delete = Some(name);
                    cx.request(workspace::Request::ShowView);
                }
            }
            ParamMessage::ConfirmDelete => {
                if let Some(name) = self.params.confirm_delete.take() {
                    self.delete_parameter(cx, &name);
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
        // A menu opened by a hold sits above the editor and takes its outside tap.
        // Never replace a row whose value still needs fixing.
        self.commit_parameter(cx);
        if self.params.edit.is_some() {
            return iced::Task::none();
        }
        let Some(parameter) = Self::persistent(&cx.read())
            .parameters()
            .iter()
            .find(|p| p.name == name)
        else {
            return iced::Task::none();
        };
        let text = self.parameter_reads(&cx.read()).text(parameter);
        self.params.edit = Some(ParamEdit::of(parameter, text));
        cx.shared.look_ups.open(LookUp::Parameters);
        icara::system_keyboard::focus(field).chain(iced::widget::operation::select_all(field))
    }

    fn parameter_uses(cx: &ViewCx<'_>, name: &str) -> Vec<Uuid> {
        Self::persistent(cx).parameter_uses(name, Self::draft(cx).map(|d| &d.item))
    }

    /// The steps using parameter `name`, then the placements of an inline part whose value reads it.
    fn parameter_users(cx: &ViewCx<'_>, name: &str) -> Vec<String> {
        let steps = Self::parameter_uses(cx, name).into_iter();
        let steps = steps.filter_map(|id| Some(Self::step(cx, id)?.name));
        let placed = Self::placements_naming(cx, name).into_iter();
        steps
            .chain(placed.map(|i| Self::placement_name(cx, i)))
            .collect()
    }

    /// The placements of an inline part with a value for one of its parameters that names `name`.
    fn placements_naming<'v>(cx: &ViewCx<'v>, name: &str) -> Vec<&'v Instance> {
        let own = Self::persistent(cx).parameters();
        assembly_module::host_of(cx.view, cx.data)
            .map_or_default(|(_, assembly)| assembly.overrides_naming(cx.data, own, name).collect())
    }

    fn placement_name(cx: &ViewCx<'_>, placed: &Instance) -> String {
        let host = assembly_module::host_of(cx.view, cx.data);
        let instances = host.map_or_default(|(_, assembly)| assembly.instances());
        workspace_kit::documents::instance_name(cx.view, instances, placed.id)
    }

    /// Commits `changes`, which give parameter `from` the name `to` or without one delete it, and
    /// has the values set for placements of an inline part follow in the same undo step.
    fn commit_replacing(
        cx: &mut Cx<'_>,
        changes: Vec<ModelingTransaction>,
        from: &str,
        to: Option<&str>,
    ) {
        let read = cx.read();
        let (part, outer) = (Self::persistent(&read), Self::outer_parameters(&read));
        let follow: Vec<AssemblyTransaction> = Self::placements_naming(&read, from)
            .into_iter()
            .filter_map(|placed| {
                let to = to.map(str::to_owned).or_else(|| {
                    let part = part.overridden(&placed.overrides);
                    expression::parameter_literal(from, &part.parameters().scoped(&outer))
                })?;
                let mut overrides = placed.overrides.clone();
                for value in overrides.values_mut() {
                    value.text = expression::replace_name(&value.text, from, &to);
                }
                let change = InstanceChange::SetOverrides(overrides);
                Some(AssemblyTransaction::EditInstance {
                    id: placed.id,
                    change,
                })
            })
            .collect();
        let view = cx.view.clone();
        Self::commit(cx, |data, cb| {
            crate::draft::record_persistent(data, cb, changes);
            let host = assembly_module::host_of(&view, data.id);
            let host = host.and_then(|(id, _)| view.open_data_by_id::<AssemblyModule>(id));
            if let Some(host) = host {
                for change in follow {
                    host.apply_persistent(change, cb);
                }
            }
        });
    }

    pub(crate) fn clear_parameter_selection(&mut self) {
        self.params.selected = None;
        self.params.shown_uses.clear();
    }

    /// Removes parameter `name`, putting its value where it was used.
    fn delete_parameter(&mut self, cx: &mut Cx<'_>, name: &str) {
        let value = expression::parameter_literal(name, &Self::scope_parameters(&cx.read()));
        if let Some(value) = &value {
            if !Self::may_replace(&cx.read(), name, value) {
                cx.request(workspace::Request::Notice(
                    workspace_kit::parameters::kept_notice(name),
                ));
                return;
            }
        }
        let delete = ModelingTransaction::DeleteParameter {
            name: name.to_string(),
            value,
            settled: None,
        };
        Self::commit_replacing(cx, vec![delete], name, None);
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
                    &Self::persistent(cx).parameter_reads(
                        &Self::outer_parameters(cx),
                        Self::draft(cx).map(|d| &d.item),
                    ),
                    Self::units(cx),
                )
            })
            .or_else(|| Self::name_taken(cx, edit.name.trim()))
    }

    /// Why the part takes no parameter `name`: a placement reads the assembly's parameter of that
    /// name and would read the part's from then on.
    fn name_taken(cx: &ViewCx<'_>, name: &str) -> Option<EditError> {
        let has = |table: &[Parameter]| table.iter().any(|p| p.name == name);
        if has(Self::persistent(cx).parameters()) || !has(&Self::outer_parameters(cx)) {
            return None;
        }
        let placed = *Self::placements_naming(cx, name).first()?;
        Some(workspace_kit::parameters::read_by_placement(
            &Self::placement_name(cx, placed),
            name,
        ))
    }

    /// Whether the part, the values set for its placements and the open dialog may take `to` in
    /// place of parameter `from`.
    fn may_replace(cx: &ViewCx<'_>, from: &str, to: &str) -> bool {
        let placed = Self::placements_naming(cx, from).into_iter();
        let values = placed.flat_map(|i| i.overrides.values().map(|e| e.text.as_str()));
        Self::persistent(cx).may_replace_parameter(from, to)
            && expression::may_replace(values, from, to)
            && Self::draft(cx).is_none_or(|draft| draft.item.may_replace_parameter(from, to))
    }

    /// Gives the row being typed what changed of its parameter outside it, a parameter deleted
    /// there leaving a new row with what was typed.
    pub(crate) fn follow_edited_parameter(&mut self, cx: &Cx<'_>) -> iced::Task<Message> {
        if cx.read_only.is_some() {
            return iced::Task::none();
        }
        if self.params.edit.is_none() {
            return iced::Task::none();
        }
        let reads = self.parameter_reads(&cx.read());
        let gone = workspace_kit::parameters::follow(
            &mut self.params.edit,
            Self::persistent(&cx.read()).parameters(),
            |parameter| reads.text(parameter),
        );
        gone.map_or_else(iced::Task::none, |notice| {
            self.notify(notice);
            icara::system_keyboard::focus(EXPRESSION_FIELD)
        })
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
        let Some(mut edit) = self.params.edit.clone() else {
            return;
        };
        if edit.is_blank() {
            self.params.edit = None;
            return;
        }
        if Self::edit_error(&cx.read(), &edit).is_some() {
            edit.refused = true;
            self.params.edit = Some(edit);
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
        if let Some(from) = renamed {
            transactions.push(ModelingTransaction::RenameParameter {
                from: from.clone(),
                to: name.clone(),
            });
            Self::commit_replacing(cx, transactions, &from, Some(&name));
        } else {
            Self::commit(cx, |data, cb| {
                crate::draft::record_persistent(data, cb, transactions);
            });
        }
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
            Field::SectionOffset | Field::Calibration | Field::DrawSize | Field::PartnerTeeth => {
                None
            }
            Field::SketchPattern(value) => {
                Self::pattern_draft(&cx.read()).and_then(|e| value.get(&e.pattern.kind))
            }
            Field::PolygonSides => {
                Self::polygon_draft(&cx.read()).map(|edit| f64::from(edit.polygon.sides))
            }
            Field::SketchTransform(value) => {
                Self::transform_draft(&cx.read()).map(|e| e.dialog.values.get(value))
            }
            Field::TextHeight => Self::text_draft(&cx.read()).map(|edit| edit.text.height),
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
        let units = Self::units(cx);
        let placements = Self::placements(cx);
        let mut shown = self.parameter_rows.borrow_mut();
        let current = shown.as_ref().is_some_and(|shown| {
            shown.units == units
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
            units,
            parameters: part.parameters().clone(),
            reads: Arc::new(part.parameter_reads(&outer, draft).shown_in(units)),
            outer,
            placements,
            inputs: part.inputs(draft).map(|(u, e)| (u, e.clone())).collect(),
            rows: None,
        }))
    }

    /// The Parameters panel.
    pub(crate) fn parameters_side<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> workspace::SidePanel<'a, Message> {
        let edit = self.params.edit.as_ref();
        let own = Self::persistent(cx).parameters();
        let host = assembly_module::host_of(cx.view, cx.data);
        let reads = host.and_then(|(assembly, _)| self.host_reads.of(cx.view, assembly));
        let outer = host.zip(reads).map(|((assembly, data), reads)| {
            let row = |parameter: &Parameter| {
                if own.iter().any(|p| p.name == parameter.name) {
                    return Row {
                        name: parameter.name.clone(),
                        expression: workspace_kit::parameters::shown_expression(&reads, parameter),
                        value: Some("hidden by own".into()),
                        notes: Vec::new(),
                    };
                }
                Row::new(parameter, &reads)
            };
            workspace_kit::parameters::Outer {
                heading: format!(
                    "From {}",
                    workspace_kit::documents::source_name(cx.view, assembly)
                ),
                rows: data.parameters().iter().map(row).collect(),
            }
        });
        workspace_kit::parameters::Panel {
            rows: self.parameter_rows(cx),
            outer,
            edit,
            error: edit.and_then(|edit| Self::edit_error(cx, edit)),
            note: edit.and_then(|edit| Self::edit_note(cx, edit)),
            selected: self.params.selected.as_deref(),
            wrap: Message::Params,
            is_commit: |m| matches!(m, Message::Params(ParamMessage::Commit)),
            on_menu: |name, at| Message::OpenMenu(MenuTarget::Parameter(name), at),
            toggle: Message::Panel(PanelMessage::Fold(LookUp::Parameters)),
            escape: Message::Escape,
            read_only: cx.read_only,
        }
        .side(
            cx.shared.look_ups,
            Message::Panel(PanelMessage::Open(LookUp::Parameters)),
        )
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
        let names = Self::parameter_users(cx, name);
        Some(workspace_kit::parameters::delete_dialog(
            name,
            &names,
            Message::Params,
        ))
    }
}
