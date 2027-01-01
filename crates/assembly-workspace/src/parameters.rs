//! The assembly's Parameters panel, and the parameter completions of its dialog numbers.

use crate::boundary::Message;
use crate::dialogs::Number;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;
use workspace_kit::look_up::LookUp;
use workspace_kit::parameters::{
    EditError, EditField, ParamEdit, ParamMessage, Suggestion, EXPRESSION_FIELD, NAME_FIELD,
};

use assembly_module::assembly::Instance;
use assembly_module::session::{DraftItem, SessionChange};
use assembly_module::tool::host::HostWrites;
use assembly_module::tool::parameters::{value_inside, ParameterTool, RenameRefusal};
use modeling_module::expression::{self, Expression, Parameter};
use modeling_module::parameters::Parameters;
use modeling_module::persistent_data::ParameterReads;
use modeling_module::ModelingModule;
use project::DataId;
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
                let refused = Self::parameter_tool(&cx.read()).stand_in(&name).err();
                if let Some(stays) = refused {
                    cx.request(workspace::Request::Refusal(stays.to_string()));
                } else if Self::parameter_users(&cx.read(), &name).is_empty() {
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
                self.params.shown_uses = Self::parameter_tool(&cx.read()).uses(&name);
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

    /// The parameters of the assembly, with the parts made in it that read them.
    pub(crate) fn parameter_tool<'v>(cx: &ViewCx<'v>) -> ParameterTool<'v> {
        let draft = Self::draft(cx).map(|d| &d.draft.item);
        ParameterTool::new(cx.view, Self::assembly(cx), draft)
    }

    /// Commits what an edit of a parameter writes to the assembly and its own parts as one undo step.
    fn commit_host(cx: &mut Cx<'_>, writes: HostWrites) {
        if !writes.is_empty() {
            let view = cx.view.clone();
            Self::commit(cx, |data, cb| writes.record(&view, data, cb));
        }
    }

    /// What reads parameter `name`: instances, joints, patterns, then steps of inline parts, by name.
    fn parameter_users(cx: &ViewCx<'_>, name: &str) -> Vec<String> {
        let assembly = Self::assembly(cx);
        let tool = Self::parameter_tool(cx);
        let mut users: Vec<String> = tool
            .uses(name)
            .into_iter()
            .map(|id| {
                let joint = assembly.joint(id).map(|joint| joint.name.clone());
                joint
                    .or_else(|| assembly.pattern(id).map(|pattern| pattern.name.clone()))
                    .unwrap_or_else(|| Self::instance_name(cx, id))
            })
            .collect();
        for data in tool.reading_parts(name) {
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
                Self::replace_in_item(&cx.read(), &was, edited, from, to);
            }
            let read = cx.read();
            let set = Self::draft(&read)
                .and_then(|d| Self::in_overrides(&read, &was, &d.draft.item, from, to));
            for text in self.numbers.values_mut() {
                *text = expression::replace_name(text, from, to);
            }
            if let Some(to) = set {
                for typed in self.typed_overrides.values_mut() {
                    typed.text = expression::replace_name(&typed.text, from, &to);
                }
                let from = from.clone();
                Self::commit_session(cx, SessionChange::ReplaceInOverrides { from, to });
            }
            if Self::draft(&cx.read()).is_some() {
                let (from, to) = (from.clone(), to.clone());
                let change = SessionChange::ReplaceParameter {
                    from,
                    to,
                    overrides: false,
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
            for typed in self.typed_overrides.values_mut() {
                typed.text = expression::replace_name(&typed.text, &from, &to);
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

    /// Puts `to` in place of parameter `from` of `was` in `item`, as an edit of the assembly does.
    pub(crate) fn replace_in_item(
        cx: &ViewCx<'_>,
        was: &Parameters,
        item: &mut DraftItem,
        from: &str,
        to: &str,
    ) {
        if let Some(to) = Self::in_overrides(cx, was, item, from, to) {
            item.replace_in_overrides(from, &to);
        }
        item.replace_parameter(from, to, false);
    }

    /// What takes the place of parameter `from` of `was` in the overrides of `item` where `to` does
    /// in its numbers, `None` when they don't read it.
    fn in_overrides(
        cx: &ViewCx<'_>,
        was: &Parameters,
        item: &DraftItem,
        from: &str,
        to: &str,
    ) -> Option<String> {
        let DraftItem::Instance(placed) = item else {
            return None;
        };
        if !Self::parameter_tool(cx).item_override_reads(item, from) {
            return None;
        }
        if !expression::names(to).is_empty() {
            return Some(to.to_owned());
        }
        let mut own = Self::placed_part(cx, placed.source)?.parameters().clone();
        own.apply_overrides(&placed.overrides);
        value_inside(was, &own, from)
    }

    /// Why the typed row cannot be saved, `None` when it can.
    fn edit_error(cx: &ViewCx<'_>, edit: &ParamEdit) -> Option<EditError> {
        let tool = Self::parameter_tool(cx);
        let renamed = edit.original.as_deref();
        let refusal = renamed.and_then(|from| tool.rename_refusal(from, edit.name.trim()));
        let refusal = refusal.map(|refusal| EditError {
            field: EditField::Name,
            message: refusal.to_string(),
            // Another name of the part's own can mend it.
            unfinished: matches!(refusal, RenameRefusal::PartsOwn { .. }),
        });
        if refusal.as_ref().is_some_and(|refusal| !refusal.unfinished) {
            return refusal;
        }
        let assembly = Self::assembly(cx);
        let draft = Self::draft(cx).map(|d| &d.draft.item);
        workspace_kit::parameters::edit_error(
            assembly.parameters(),
            &[],
            edit,
            &workspace_kit::documents::formulas(cx.view, assembly, draft).reads(assembly.units()),
            assembly.units(),
        )
        .or(refusal)
    }

    /// How the parameters read, by the numbers and inline parts reading them.
    pub(crate) fn parameter_reads(&self, cx: &ViewCx<'_>) -> Arc<ParameterReads> {
        let reads = self.reads.of(cx.view, cx.data);
        reads.expect("the assembly workspace edits assembly data")
    }

    /// What becomes of the typed row, where that is not what the assembly's units say.
    fn edit_note(cx: &ViewCx<'_>, edit: &ParamEdit) -> Option<String> {
        let assembly = Self::assembly(cx);
        let units = assembly.units();
        let set = workspace_kit::parameters::saved(assembly.parameters(), edit.clone(), units);
        let note = Self::parameter_tool(cx).fitted(&set.set?).note?;
        Some(workspace_kit::parameters::typed_note(&note, units))
    }

    /// Removes parameter `name`, putting its value where it was used.
    fn delete_parameter(&mut self, cx: &mut Cx<'_>, name: &str) {
        match Self::parameter_tool(&cx.read()).delete(name) {
            Ok(writes) => Self::commit_host(cx, writes),
            Err(stays) => {
                cx.request(workspace::Request::Refusal(stays.to_string()));
                return;
            }
        }
        self.follow_parameters(cx);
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
        let read = cx.read();
        let (assembly, tool) = (Self::assembly(&read), Self::parameter_tool(&read));
        let row = workspace_kit::parameters::saved(assembly.parameters(), edit, assembly.units());
        let set = row.set.map(|parameter| Parameter {
            expression: tool.fitted(&parameter).expression,
            ..parameter
        });
        let new_name = row.renamed.is_some();
        let renamed = row.renamed.map(|from| (from, row.name.clone()));
        // The row holds nothing it refuses.
        let Ok(writes) = tool.save(set, renamed) else {
            return;
        };
        self.params.edit = None;
        Self::commit_host(cx, writes);
        if new_name {
            self.follow_parameters(cx);
        }
        self.apply_typed_numbers(cx);
        self.params.selected = Some(row.name);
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
                let expression = Expression::new(text, units);
                Self::commit_writes(cx, ParameterTool::create(name.clone(), expression));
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
