//! The assembly's Parameters panel, and the parameter completions of its dialog numbers.

use crate::assembly::boundary::Message;
use crate::assembly::dialogs::{number_value, Number, UNITS};
use crate::assembly::{AssemblyWorkspace, Cx, ViewCx};
use crate::parameters::{ParamEdit, ParamMessage, Suggestion, EXPRESSION_FIELD, NAME_FIELD};
use workspace::Read;

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::session::SessionChange;
use modeling_module::expression::{self, Expression, Parameter};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::ModelingModule;
use project::DataId;
use uuid::Uuid;

/// Per-tab state of the Parameters panel and of typing names into dialog numbers.
#[derive(Debug, Clone, Default)]
pub struct ParamsUi {
    pub edit: Option<ParamEdit>,
    pub selected: Option<String>,
    /// Instances and joints highlighted by Show uses.
    pub shown_uses: Vec<Uuid>,
    pub confirm_delete: Option<String>,
    /// The open row menu and where it opens.
    pub menu: Option<(String, iced::Point)>,
    /// The dialog number last typed into, which shows completions.
    pub typing: Option<Number>,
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
                self.params.edit = Some(ParamEdit {
                    original: None,
                    name: String::new(),
                    expression: String::new(),
                });
                cx.shared.params_collapsed = false;
                return icara::system_keyboard::focus(NAME_FIELD);
            }
            ParamMessage::Edit(name) => {
                self.params.menu = None;
                let Some(parameter) = Self::assembly(&cx.read())
                    .parameters()
                    .iter()
                    .find(|p| p.name == name)
                    .cloned()
                else {
                    return iced::Task::none();
                };
                self.params.edit = Some(ParamEdit {
                    original: Some(name),
                    name: parameter.name,
                    expression: parameter.expression.text,
                });
                return icara::system_keyboard::focus(NAME_FIELD)
                    .chain(iced::widget::operation::select_all(NAME_FIELD));
            }
            ParamMessage::Select(name) => {
                self.params.selected = Some(name);
                self.params.shown_uses.clear();
            }
            ParamMessage::NameInput(text) => {
                if let Some(edit) = &mut self.params.edit {
                    edit.name = text;
                }
            }
            ParamMessage::ExpressionInput(text) => {
                if let Some(edit) = &mut self.params.edit {
                    edit.expression = text;
                }
            }
            ParamMessage::Commit => self.commit_parameter(cx),
            ParamMessage::AskDelete(name) => {
                self.params.menu = None;
                if Self::parameter_users(&cx.read(), &name).is_empty() {
                    self.delete_parameter(cx, &name);
                } else {
                    self.params.confirm_delete = Some(name);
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
                self.params.shown_uses = Self::assembly(&cx.read()).parameter_uses(&name);
                self.params.selected = Some(name);
            }
        }
        iced::Task::none()
    }

    /// The inline parts that read parameter `name` of the assembly, having none of their own by that name.
    fn reading_parts(cx: &ViewCx<'_>, name: &str) -> Vec<DataId> {
        Self::assembly(cx)
            .parts()
            .iter()
            .map(|p| p.data)
            .filter(|data| {
                cx.view
                    .open_data_by_id::<ModelingModule>(*data)
                    .is_some_and(|part| part.persistent.parameters().iter().all(|p| p.name != name))
            })
            .collect()
    }

    /// What reads parameter `name`: instances, joints, then steps of inline parts, by name.
    fn parameter_users(cx: &ViewCx<'_>, name: &str) -> Vec<String> {
        let assembly = Self::assembly(cx);
        let mut users: Vec<String> = assembly
            .parameter_uses(name)
            .into_iter()
            .map(|id| {
                assembly
                    .joint(id)
                    .map_or_else(|| Self::instance_name(cx, id), |joint| joint.name.clone())
            })
            .collect();
        for data in Self::reading_parts(cx, name) {
            let Some(part) = cx.view.open_data_by_id::<ModelingModule>(data) else {
                continue;
            };
            let part_name = Self::source_name(cx, data);
            let draft = part.session_data.draft.as_ref().map(|d| &d.step);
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

    /// Records `assembly` and puts `to` in place of parameter `from` in the inline parts reading it and in the open drafts.
    fn rewrite_uses(
        &mut self,
        cx: &mut Cx<'_>,
        assembly: &AssemblyTransaction,
        from: &str,
        to: Option<&str>,
    ) {
        let view = cx.view.clone();
        let parts = Self::reading_parts(&cx.read(), from);
        let draft = Self::draft(&cx.read()).is_some();
        Self::commit(cx, |data, cb| {
            data.apply_persistent(assembly.clone(), cb);
            let Some(to) = to else {
                return;
            };
            if draft {
                data.apply_session(
                    SessionChange::ReplaceParameter {
                        from: from.to_string(),
                        to: to.to_string(),
                    },
                    cb,
                );
            }
            for part in parts
                .iter()
                .filter_map(|p| view.open_data_by_id::<ModelingModule>(*p))
            {
                let rewrite = match assembly {
                    AssemblyTransaction::RenameParameter { .. } => {
                        ModelingTransaction::RenameParameter {
                            from: from.to_string(),
                            to: to.to_string(),
                        }
                    }
                    _ => ModelingTransaction::DeleteParameter {
                        name: from.to_string(),
                        value: Some(to.to_string()),
                    },
                };
                part.apply_persistent(rewrite, cb);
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
        if let Some(to) = to {
            for text in self.numbers.values_mut() {
                *text = expression::replace_name(text, from, to);
            }
        }
    }

    /// Why renaming the row of `edit` would leave an inline part reading a name of its own.
    fn rename_refusal(cx: &ViewCx<'_>, edit: &ParamEdit) -> Option<String> {
        let from = edit.original.as_deref()?;
        let to = edit.name.trim();
        if from == to {
            return None;
        }
        let part = Self::reading_parts(cx, from).into_iter().find(|data| {
            cx.view
                .open_data_by_id::<ModelingModule>(*data)
                .is_some_and(|part| part.persistent.parameters().iter().any(|p| p.name == to))
        })?;
        Some(format!(
            "{} has its own parameter \u{201c}{to}\u{201d}.",
            Self::source_name(cx, part)
        ))
    }

    /// Removes parameter `name`, putting its value where it was used.
    fn delete_parameter(&mut self, cx: &mut Cx<'_>, name: &str) {
        let value = expression::parameter_literal(name, Self::assembly(&cx.read()).parameters());
        let delete = AssemblyTransaction::DeleteParameter {
            name: name.to_string(),
            value: value.clone(),
        };
        self.rewrite_uses(cx, &delete, name, value.as_deref());
        self.params.selected = None;
        self.params.shown_uses.clear();
    }

    fn commit_parameter(&mut self, cx: &mut Cx<'_>) {
        let Some(edit) = self.params.edit.clone() else {
            return;
        };
        if edit.original.is_none() && edit.name.trim().is_empty() {
            self.params.edit = None;
            return;
        }
        let own = Self::assembly(&cx.read()).parameters().clone();
        if crate::parameters::edit_error(&own, &[], &edit, UNITS).is_some()
            || Self::rename_refusal(&cx.read(), &edit).is_some()
        {
            return;
        }
        self.params.edit = None;
        let saved = crate::parameters::saved(&own, edit, UNITS);
        if let Some(parameter) = saved.set {
            Self::commit_tx(cx, AssemblyTransaction::SetParameter(parameter));
        }
        if let Some((from, to)) = saved.renamed {
            let rename = AssemblyTransaction::RenameParameter {
                from: from.clone(),
                to: to.clone(),
            };
            self.rewrite_uses(cx, &rename, &from, Some(&to));
        }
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
        let stem = text[..text.len() - crate::parameters::typed_name(&text).len()].to_string();
        let name = match suggestion {
            Suggestion::Use(name) => name,
            Suggestion::Create(name) => {
                let value = Self::draft(&cx.read())
                    .and_then(|d| number_value(&d.item, number))
                    .unwrap_or(0.0);
                let text = crate::parameters::value_parameter_text(UNITS, number.unit(), value);
                Self::commit_tx(
                    cx,
                    AssemblyTransaction::SetParameter(Parameter {
                        name: name.clone(),
                        expression: Expression::new(text, UNITS),
                    }),
                );
                name
            }
        };
        self.type_number(cx, number, format!("{stem}{name}"));
        self.params.typing = None;
    }

    /// Tab moves from a parameter row's name to its expression, else takes the first completion.
    pub(crate) fn tab_key(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if self.params.edit.is_some() {
            return icara::system_keyboard::focus(EXPRESSION_FIELD);
        }
        let Some(number) = self.params.typing else {
            return iced::Task::none();
        };
        let text = self.number_text(&cx.read(), number);
        let first =
            crate::parameters::suggestions(Self::assembly(&cx.read()).parameters(), &text, true)
                .into_iter()
                .next();
        if let Some(first) = first {
            self.accept_suggestion(cx, number, first);
        }
        iced::Task::none()
    }

    pub(crate) fn parameters_panel<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        let parameters = Self::assembly(cx).parameters();
        crate::parameters::Panel {
            own: parameters,
            outer: None,
            scope: parameters,
            units: UNITS,
            edit: self.params.edit.as_ref(),
            refusal: self
                .params
                .edit
                .as_ref()
                .and_then(|edit| Self::rename_refusal(cx, edit)),
            selected: self.params.selected.as_deref(),
            collapsed: cx.shared.params_collapsed,
            wrap: Message::Params,
            on_menu: Message::ParamMenu,
            toggle: Message::ToggleParamsPanel,
            escape: Message::Escape,
        }
        .view()
    }

    /// The open parameter row menu.
    pub(crate) fn parameter_menu<'a>(&self, cx: &ViewCx<'_>) -> Option<iced::Element<'a, Message>> {
        let (name, at) = self.params.menu.as_ref()?;
        let items = crate::parameters::menu_items(name, Message::Params);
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
        Some(crate::parameters::delete_dialog(
            name,
            &users,
            Message::Params,
        ))
    }
}
