//! The assembly's Parameters panel, and the parameter completions of its dialog numbers.

use crate::boundary::Message;
use crate::dialogs::Number;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;
use workspace_kit::documents::reading_parts;
use workspace_kit::look_up::LookUp;
use workspace_kit::parameters::{
    EditError, EditField, ParamEdit, ParamMessage, Suggestion, EXPRESSION_FIELD, NAME_FIELD,
};

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use assembly_module::number::Expressions;
use assembly_module::session::{DraftItem, SessionChange};
use assembly_module::AssemblyModule;
use modeling_module::expression::{self, Expression, Parameter, ParameterOverrides};
use modeling_module::parameters::Parameters;
use modeling_module::persistent_data::{Fitted, ModelingTransaction, ParameterReads};
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, DataView, ProjectView};
use std::sync::Arc;
use uuid::Uuid;

/// Per-tab state of the Parameters panel and of typing names into dialog numbers.
#[derive(Debug, Clone, Default)]
pub struct ParamsUi {
    pub edit: Option<ParamEdit>,
    pub selected: Option<String>,
    /// Instances, joints and patterns highlighted by Show uses.
    pub shown_uses: Vec<Uuid>,
    pub confirm_delete: Option<String>,
    /// The open row menu and where it opens.
    pub menu: Option<(String, iced::Point)>,
    /// The dialog number last typed into, which shows completions.
    pub typing: Option<Number>,
    /// The dialog number whose `fx` lists the parameters, with its text before the caret.
    pub names: Option<(Number, String)>,
    /// The parameters as the dialogs last read them.
    seen: Parameters,
    /// The inline part whose placement the open dialog edits and its parameters as last read.
    seen_part: Option<(DataId, Parameters)>,
}

/// Records `changes`, and in the inline parts what lets the copies in their sketches follow the
/// parameters these set.
fn record_with_parts(
    view: &ProjectView,
    data: &DataView<AssemblyModule>,
    cb: &mut ChangeBuilder,
    changes: Vec<AssemblyTransaction>,
) {
    let mut parameters = data.persistent.parameters().clone();
    let mut set = Vec::new();
    for change in &changes {
        if let AssemblyTransaction::SetParameter(parameter) = change {
            parameters.set(parameter.clone());
            set.push(parameter.name.clone());
        }
    }
    for change in changes {
        data.apply_persistent(change, cb);
    }
    let read: Vec<String> = set
        .iter()
        .flat_map(|name| parameters.readers(name))
        .collect();
    for part in data.persistent.parts() {
        let Some(part) = view.open_data_by_id::<ModelingModule>(part.data) else {
            continue;
        };
        for tx in part.persistent.settled_for_outer(&read) {
            part.apply_persistent(tx, cb);
        }
    }
}

impl AssemblyWorkspace {
    pub(crate) fn update_parameters(
        &mut self,
        cx: &mut Cx<'_>,
        message: ParamMessage,
    ) -> iced::Task<Message> {
        match message {
            ParamMessage::Add => {
                self.params.menu = None;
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
                self.select_parameter(&cx.read(), name);
            }
            ParamMessage::NameInput(text) => {
                if let Some(edit) = &mut self.params.edit {
                    edit.set_name(text);
                }
            }
            ParamMessage::ExpressionInput(text) => {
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
                self.params.menu = None;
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
                self.params.menu = None;
                self.params.shown_uses = Self::assembly_uses(&cx.read(), &name);
                self.select_parameter(&cx.read(), name);
            }
        }
        iced::Task::none()
    }

    /// Selects the row of parameter `name` instead of a part or joint.
    fn select_parameter(&mut self, cx: &ViewCx<'_>, name: String) {
        self.params.selected = Some(name);
        self.selected_joint = None;
        self.hovered_joint = None;
        Self::select_instance(cx, None);
    }

    pub(crate) fn clear_parameter_selection(&mut self) {
        self.params.selected = None;
        self.params.shown_uses.clear();
    }

    /// While the question before deleting a parameter shows, it takes every message but its answers and Esc, Enter answering Delete.
    pub(crate) fn delete_question_takes(
        &mut self,
        cx: &mut Cx<'_>,
        message: &Message,
    ) -> Option<iced::Task<Message>> {
        if self.params.confirm_delete.is_none()
            || matches!(
                message,
                Message::Poll
                    | Message::Escape
                    | Message::Params(ParamMessage::ConfirmDelete | ParamMessage::CancelDelete)
            )
        {
            return None;
        }
        Some(if matches!(message, Message::Confirm) {
            self.update_parameters(cx, ParamMessage::ConfirmDelete)
        } else {
            iced::Task::none()
        })
    }

    /// Opens row `name` for editing with the whole text of `field` selected.
    fn edit_parameter(
        &mut self,
        cx: &mut Cx<'_>,
        name: &str,
        field: &'static str,
    ) -> iced::Task<Message> {
        self.params.menu = None;
        // A menu opened by a hold sits above the editor and takes its outside tap.
        // Never replace a row whose value still needs fixing.
        self.commit_parameter(cx);
        if self.params.edit.is_some() {
            return iced::Task::none();
        }
        let Some(parameter) = Self::assembly(&cx.read())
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

    fn reading_parts(cx: &ViewCx<'_>, name: &str) -> Vec<DataId> {
        reading_parts(cx.view, Self::assembly(cx), name)
    }

    /// Whether `instance` places an inline part without a parameter `name` of its own and has an override reading `name`.
    fn override_reads(cx: &ViewCx<'_>, instance: &Instance, name: &str) -> bool {
        instance
            .overrides
            .values()
            .any(|e| expression::names(&e.text).iter().any(|n| n == name))
            && Self::overrides_read(cx.view, Self::assembly(cx), instance.source, name)
    }

    /// Whether `name` in an override of an instance of `part` reads the parameter of `assembly`:
    /// the part sits inline and has none of that name.
    pub(crate) fn overrides_read(
        view: &ProjectView,
        assembly: &Assembly,
        part: DataId,
        name: &str,
    ) -> bool {
        assembly.parts().iter().any(|p| p.data == part)
            && view
                .open_data_by_id::<ModelingModule>(part)
                .is_some_and(|part| part.persistent.parameters().iter().all(|p| p.name != name))
    }

    /// The instances, joints and patterns reading parameter `name`, by their numbers or overrides.
    fn assembly_uses(cx: &ViewCx<'_>, name: &str) -> Vec<Uuid> {
        let assembly = Self::assembly(cx);
        let mut uses = assembly.parameter_uses(name);
        for instance in assembly.instances() {
            if !uses.contains(&instance.id) && Self::override_reads(cx, instance, name) {
                uses.push(instance.id);
            }
        }
        uses
    }

    /// What reads parameter `name`: instances, joints, patterns, then steps of inline parts, by name.
    fn parameter_users(cx: &ViewCx<'_>, name: &str) -> Vec<String> {
        let assembly = Self::assembly(cx);
        let mut users: Vec<String> = Self::assembly_uses(cx, name)
            .into_iter()
            .map(|id| {
                let joint = assembly.joint(id).map(|joint| joint.name.clone());
                joint
                    .or_else(|| assembly.pattern(id).map(|pattern| pattern.name.clone()))
                    .unwrap_or_else(|| Self::instance_name(cx, id))
            })
            .collect();
        for data in Self::reading_parts(cx, name) {
            let Some(part) = cx.view.open_data_by_id::<ModelingModule>(data) else {
                continue;
            };
            let part_name = Self::source_name(cx, data);
            let draft = part.session_data.draft.as_ref().map(|d| &d.item);
            for step in part.persistent.parameter_uses(name, draft) {
                let step_name = part
                    .persistent
                    .steps()
                    .iter()
                    .chain(draft)
                    .find(|s| s.id == step)
                    .map_or_default(|s| s.name.clone());
                users.push(format!("{step_name} in {part_name}"));
            }
        }
        users
    }

    /// Records `changes` and puts `to` in place of parameter `from` in the inline parts reading it and in the open drafts.
    fn rewrite_uses(
        &mut self,
        cx: &mut Cx<'_>,
        changes: Vec<AssemblyTransaction>,
        from: &str,
        to: Option<&str>,
    ) {
        let view = cx.view.clone();
        let parts = Self::reading_parts(&cx.read(), from);
        let overridden: Vec<(Uuid, ParameterOverrides)> = Self::assembly(&cx.read())
            .instances()
            .iter()
            .filter(|i| Self::override_reads(&cx.read(), i, from))
            .map(|i| (i.id, i.overrides.clone()))
            .collect();
        let renaming = changes
            .iter()
            .any(|c| matches!(c, AssemblyTransaction::RenameParameter { .. }));
        Self::commit(cx, |data, cb| {
            record_with_parts(&view, data, cb, changes);
            let Some(to) = to else {
                return;
            };
            for (id, mut overrides) in overridden {
                for expression in overrides.values_mut() {
                    expression.text = expression::replace_name(&expression.text, from, to);
                }
                data.apply_persistent(
                    AssemblyTransaction::EditInstance {
                        id,
                        change: InstanceChange::SetOverrides(overrides),
                    },
                    cb,
                );
            }
            for part in parts
                .iter()
                .filter_map(|p| view.open_data_by_id::<ModelingModule>(*p))
            {
                let rewrite = if renaming {
                    ModelingTransaction::RenameParameter {
                        from: from.to_string(),
                        to: to.to_string(),
                    }
                } else {
                    ModelingTransaction::DeleteParameter {
                        name: from.to_string(),
                        value: Some(to.to_string()),
                        settled: None,
                    }
                };
                for tx in part.persistent.settled(vec![rewrite]) {
                    part.apply_persistent(tx, cb);
                }
                if part.session_data.draft.is_some() {
                    part.apply_session(
                        modeling_module::session_data::SessionChange::ReplaceParameter {
                            from: from.to_string(),
                            to: to.to_string(),
                        },
                        cb,
                    );
                }
            }
        });
        self.follow_parameters(cx);
    }

    /// Puts the new name of a parameter renamed since the last call, or the value of one deleted,
    /// into the open dialog and its typed numbers, by whomever it was changed.
    pub(crate) fn follow_parameters(&mut self, cx: &mut Cx<'_>) -> bool {
        if cx.read_only.is_some() {
            return false;
        }
        let now = Self::assembly(&cx.read()).parameters();
        if *now == self.params.seen {
            return false;
        }
        let was = std::mem::replace(&mut self.params.seen, now.clone());
        let replaced = workspace_kit::parameters::replaced(&was, &self.params.seen, &was);
        for (from, to) in &replaced {
            if let Some((edited, _)) = &mut self.edited {
                Self::replace_in_item(&cx.read(), edited, from, to);
            }
            let overrides = Self::draft(&cx.read())
                .is_some_and(|d| Self::item_override_reads(&cx.read(), &d.draft.item, from));
            let typed = self.numbers.values_mut();
            let typed_overrides = self.typed_overrides.values_mut().filter(|_| overrides);
            for text in typed.chain(typed_overrides) {
                *text = expression::replace_name(text, from, to);
            }
            if Self::draft(&cx.read()).is_some() {
                let (from, to) = (from.clone(), to.clone());
                let change = SessionChange::ReplaceParameter {
                    from,
                    to,
                    overrides,
                };
                Self::commit_session(cx, change);
            }
        }
        !replaced.is_empty()
    }

    /// Puts the new name of a parameter of the placed inline part renamed since the last call, or the
    /// value of one deleted, into the overrides of the open dialog.
    pub(crate) fn follow_part_parameters(&mut self, cx: &mut Cx<'_>) {
        if cx.read_only.is_some() {
            return;
        }
        let read = cx.read();
        let inline = |i: &&Instance| assembly_module::host_of(read.view, i.source).is_some();
        let placed = Self::draft_instance(&read).filter(inline).cloned();
        let now = placed.as_ref().and_then(|placed| {
            let part = Self::placed_part(&read, placed.source)?;
            Some((placed.source, part.parameters().clone()))
        });
        if now == self.params.seen_part {
            return;
        }
        let was = std::mem::replace(&mut self.params.seen_part, now);
        let (Some(placed), Some((source, mut was)), Some((_, now))) =
            (placed, was, &self.params.seen_part)
        else {
            return;
        };
        if source != placed.source {
            return;
        }
        was.apply_overrides(&placed.overrides);
        let scope = was.scoped(Self::assembly(&read).parameters()).into_owned();
        for (from, to) in workspace_kit::parameters::replaced(&was, now, &scope) {
            if let Some((edited, _)) = &mut self.edited {
                edited.replace_in_overrides(&from, &to);
            }
            for text in self.typed_overrides.values_mut() {
                *text = expression::replace_name(text, &from, &to);
            }
            Self::commit_session(cx, SessionChange::ReplaceInOverrides { from, to });
        }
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

    /// Puts `to` in place of parameter `from` in `item`.
    pub(crate) fn replace_in_item(cx: &ViewCx<'_>, item: &mut DraftItem, from: &str, to: &str) {
        let overrides = Self::item_override_reads(cx, item, from);
        item.replace_parameter(from, to, overrides);
    }

    /// [`Self::override_reads`] of a placed part, `false` for a joint.
    fn item_override_reads(cx: &ViewCx<'_>, item: &DraftItem, name: &str) -> bool {
        matches!(item, DraftItem::Instance(i) if Self::override_reads(cx, i, name))
    }

    /// Why renaming the row of `edit` would leave an inline part reading a name of its own.
    fn rename_refusal(cx: &ViewCx<'_>, edit: &ParamEdit) -> Option<EditError> {
        let from = edit.original.as_deref()?;
        let to = edit.name.trim();
        if from == to {
            return None;
        }
        let assembly = Self::assembly(cx);
        let overridden = assembly
            .instances()
            .iter()
            .filter(|i| Self::override_reads(cx, i, from))
            .map(|i| i.source);
        let part = Self::reading_parts(cx, from)
            .into_iter()
            .chain(overridden)
            .find(|data| {
                cx.view
                    .open_data_by_id::<ModelingModule>(*data)
                    .is_some_and(|part| part.persistent.parameters().iter().any(|p| p.name == to))
            })?;
        Some(EditError {
            field: EditField::Name,
            message: format!(
                "{} has its own parameter \u{201c}{to}\u{201d}.",
                Self::source_name(cx, part)
            ),
            unfinished: true,
        })
    }

    /// Why the typed row cannot be saved, `None` when it can.
    fn edit_error(cx: &ViewCx<'_>, edit: &ParamEdit) -> Option<EditError> {
        workspace_kit::parameters::rename_too_long(edit, |from, to| Self::may_replace(cx, from, to))
            .or_else(|| {
                let assembly = Self::assembly(cx);
                let draft = Self::draft(cx).map(|d| &d.draft.item);
                workspace_kit::parameters::edit_error(
                    assembly.parameters(),
                    &[],
                    edit,
                    &workspace_kit::documents::formulas(cx.view, assembly, draft)
                        .reads(assembly.units()),
                    assembly.units(),
                )
            })
            .or_else(|| Self::rename_refusal(cx, edit))
    }

    /// Whether the assembly, its overrides and the inline parts reading parameter `from` may take
    /// `to` in its place, open dialogs included.
    fn may_replace(cx: &ViewCx<'_>, from: &str, to: &str) -> bool {
        let assembly = Self::assembly(cx);
        let (drafted, numbers) = match Self::draft(cx).map(|d| &d.draft.item) {
            Some(DraftItem::Instance(instance)) => (Some(instance), Some(&instance.expressions)),
            Some(DraftItem::Joint(joint)) => (None, Some(&joint.expressions)),
            Some(DraftItem::Pattern(pattern)) => (None, Some(&pattern.expressions)),
            Some(DraftItem::Explosion(_) | DraftItem::MotionLink(_)) | None => (None, None),
        };
        let overrides = (assembly.instances().iter().chain(drafted))
            .filter(|instance| Self::override_reads(cx, instance, from))
            .flat_map(|instance| instance.overrides.values());
        let numbers = numbers.into_iter().flat_map(Expressions::iter);
        let written = overrides.chain(numbers.map(|(_, expression)| expression));
        assembly.may_replace_parameter(from, to)
            && expression::may_replace(written.map(|e| e.text.as_str()), from, to)
            && Self::reading_parts(cx, from)
                .into_iter()
                .filter_map(|part| cx.view.open_data_by_id::<ModelingModule>(part))
                .all(|part| {
                    let draft = part.session_data.draft.as_ref();
                    part.persistent.may_replace_parameter(from, to)
                        && draft.is_none_or(|draft| draft.item.may_replace_parameter(from, to))
                })
    }

    /// How the parameters read, by the numbers and inline parts reading them.
    pub(crate) fn parameter_reads(&self, cx: &ViewCx<'_>) -> Arc<ParameterReads> {
        let reads = self.reads.of(cx.view, cx.data);
        reads.expect("the assembly workspace edits assembly data")
    }

    /// The expression to store for `parameter` typed into its row.
    fn fitted(cx: &ViewCx<'_>, parameter: &Parameter) -> Fitted {
        let draft = Self::draft(cx).map(|d| &d.draft.item);
        workspace_kit::documents::formulas(cx.view, Self::assembly(cx), draft).fitting(parameter)
    }

    /// What becomes of the typed row, where that is not what the assembly's units say.
    fn edit_note(cx: &ViewCx<'_>, edit: &ParamEdit) -> Option<String> {
        let assembly = Self::assembly(cx);
        let units = assembly.units();
        let set = workspace_kit::parameters::saved(assembly.parameters(), edit.clone(), units);
        let note = Self::fitted(cx, &set.set?).note?;
        Some(workspace_kit::parameters::typed_note(&note, units))
    }

    /// Removes parameter `name`, putting its value where it was used.
    fn delete_parameter(&mut self, cx: &mut Cx<'_>, name: &str) {
        let value = expression::parameter_literal(name, Self::assembly(&cx.read()).parameters());
        if value
            .as_ref()
            .is_some_and(|value| !Self::may_replace(&cx.read(), name, value))
        {
            cx.request(workspace::Request::Notice(
                workspace_kit::parameters::kept_notice(name),
            ));
            return;
        }
        let delete = AssemblyTransaction::DeleteParameter {
            name: name.to_string(),
            value: value.clone(),
        };
        self.rewrite_uses(cx, vec![delete], name, value.as_deref());
        self.clear_parameter_selection();
    }

    /// Gives the row being typed what changed of its parameter outside it, a parameter deleted
    /// there leaving a new row with what was typed.
    pub(crate) fn follow_edited_parameter(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if cx.read_only.is_some() {
            return iced::Task::none();
        }
        if self.params.edit.is_none() {
            return iced::Task::none();
        }
        let reads = self.parameter_reads(&cx.read());
        let gone = workspace_kit::parameters::follow(
            &mut self.params.edit,
            Self::assembly(&cx.read()).parameters(),
            |parameter| reads.text(parameter),
        );
        gone.map_or_else(iced::Task::none, |notice| {
            cx.request(workspace::Request::Notice(notice));
            icara::system_keyboard::focus(EXPRESSION_FIELD)
        })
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
        let assembly = Self::assembly(&cx.read());
        let saved = workspace_kit::parameters::saved(assembly.parameters(), edit, assembly.units());
        let mut changes: Vec<AssemblyTransaction> = saved
            .set
            .map(|parameter| Parameter {
                expression: Self::fitted(&cx.read(), &parameter).expression,
                ..parameter
            })
            .into_iter()
            .map(AssemblyTransaction::SetParameter)
            .collect();
        if let Some(from) = saved.renamed {
            changes.push(AssemblyTransaction::RenameParameter {
                from: from.clone(),
                to: saved.name.clone(),
            });
            self.rewrite_uses(cx, changes, &from, Some(&saved.name));
        } else if !changes.is_empty() {
            let view = cx.view.clone();
            Self::commit(cx, |data, cb| record_with_parts(&view, data, cb, changes));
        }
        self.apply_typed_numbers(cx);
        self.params.selected = Some(saved.name);
    }

    /// Completes the name typed into `number`, creating the parameter first when asked.
    pub(crate) fn accept_suggestion(
        &mut self,
        cx: &mut Cx<'_>,
        number: Number,
        suggestion: Suggestion,
    ) {
        let text = self.number_text(&cx.read(), number);
        let stem =
            text[..text.len() - workspace_kit::parameters::typed_name(&text).len()].to_string();
        let name = match suggestion {
            Suggestion::Use(name) => name,
            Suggestion::Create(name) => {
                let value = Self::draft(&cx.read())
                    .and_then(|d| number.get(&d.draft.item))
                    .unwrap_or(0.0);
                let units = Self::units(&cx.read());
                let text =
                    workspace_kit::parameters::value_parameter_text(units, number.unit(), value);
                Self::commit_tx(
                    cx,
                    AssemblyTransaction::SetParameter(Parameter {
                        id: Uuid::new_v4(),
                        name: name.clone(),
                        expression: Expression::new(text, units),
                    }),
                );
                name
            }
        };
        self.type_number(cx, number, format!("{stem}{name}"));
        self.params.typing = None;
    }

    /// Tab in a dialog number takes its first completion, `false` when it offers none.
    pub(crate) fn complete_typing(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(number) = self.params.typing else {
            return false;
        };
        let text = self.number_text(&cx.read(), number);
        let first = workspace_kit::parameters::suggestions(
            Self::assembly(&cx.read()).parameters(),
            &text,
            true,
        )
        .into_iter()
        .next();
        let Some(first) = first else {
            return false;
        };
        self.accept_suggestion(cx, number, first);
        true
    }

    /// Tab outside the name field of a parameter row being typed moves to its expression.
    pub(crate) fn tab_in_parameter(&self) -> Option<iced::Task<Message>> {
        self.params.edit.as_ref()?;
        Some(
            icara::system_keyboard::focus(EXPRESSION_FIELD)
                .chain(iced::widget::operation::select_all(EXPRESSION_FIELD)),
        )
    }

    /// The Parameters panel.
    pub(crate) fn parameters_side<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> workspace::SidePanel<'a, Message> {
        let parameters = Self::assembly(cx).parameters();
        let reads = self.parameter_reads(cx);
        let edit = self.params.edit.as_ref();
        workspace_kit::parameters::Panel {
            rows: parameters
                .iter()
                .map(|parameter| workspace_kit::parameters::Row::new(parameter, &reads))
                .collect(),
            outer: None,
            edit,
            error: edit.and_then(|edit| Self::edit_error(cx, edit)),
            note: edit.and_then(|edit| Self::edit_note(cx, edit)),
            selected: self.params.selected.as_deref(),
            wrap: Message::Params,
            is_commit: |m| matches!(m, Message::Params(ParamMessage::Commit)),
            on_menu: Message::ParamMenu,
            toggle: Message::FoldLookUp(LookUp::Parameters),
            escape: Message::Escape,
            read_only: cx.read_only,
        }
        .side(cx.shared.look_ups, Message::OpenLookUp(LookUp::Parameters))
    }

    /// The open parameter row menu.
    pub(crate) fn parameter_menu<'a>(&self, cx: &ViewCx<'_>) -> Option<iced::Element<'a, Message>> {
        let (name, at) = self.params.menu.as_ref()?;
        let items = cx.guard_menu(
            workspace_kit::parameters::menu_items(name, Message::Params),
            Self::reads,
        );
        let window = cx.viewport.bounds();
        let height = icara::menu::menu_height(&items);
        let position = iced::Point::new(
            at.x.clamp(0.0, (window.width - icara::menu::MENU_WIDTH).max(0.0)),
            at.y.clamp(0.0, (window.height - height).max(0.0)),
        );
        Some(icara::context_menu(
            position,
            &items,
            None,
            |_| Message::Poll,
            Message::CloseMenu,
        ))
    }

    /// The question before deleting a parameter something reads.
    pub(crate) fn delete_parameter_dialog<'a>(
        &self,
        cx: &ViewCx<'_>,
    ) -> Option<iced::Element<'a, Message>> {
        let name = self.params.confirm_delete.as_ref()?;
        let users = Self::parameter_users(cx, name);
        Some(workspace_kit::parameters::delete_dialog(
            name,
            &users,
            Message::Params,
        ))
    }
}
