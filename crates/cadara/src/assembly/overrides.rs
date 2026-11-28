//! The Parameters group of the instance dialogs: the placed part's
//! parameters, each overridable for this instance.

use crate::assembly::boundary::{DraftMessage, Message};
use crate::assembly::dialogs::Batch;
use crate::assembly::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange};
use assembly_module::build::SourceError;
use assembly_module::session::DraftItem;
use modeling_module::expression::{Expression, ParameterOverrides};
use modeling_module::persistent_data::PersistentData;
use modeling_module::ModelingModule;
use project::DataId;
use uuid::Uuid;

impl AssemblyWorkspace {
    /// The design of the part `source` places, `None` for a placed assembly.
    fn placed_part<'v>(cx: &ViewCx<'v>, source: DataId) -> Option<&'v PersistentData> {
        Some(
            cx.view
                .open_data_by_id::<ModelingModule>(source)?
                .persistent,
        )
    }

    /// Why `id` has no parameters to set, `None` when it has some.
    pub(crate) fn parameters_blocker(cx: &ViewCx<'_>, id: Uuid) -> Option<String> {
        let source = Self::assembly(cx).instance(id)?.source;
        match Self::placed_part(cx, source) {
            None => Some("Only parts have parameters".into()),
            Some(part) if part.parameters().is_empty() => Some(format!(
                "{} has no parameters",
                Self::source_name(cx, source)
            )),
            Some(_) => None,
        }
    }

    /// Opens the dialog of `id` showing only its part's parameters.
    pub(crate) fn edit_parameters(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if Self::draft(&cx.read()).is_some() || Self::parameters_blocker(&cx.read(), id).is_some() {
            return;
        }
        let Some(instance) = Self::assembly(&cx.read()).instance(id).cloned() else {
            return;
        };
        self.picker = None;
        self.close_analysis(&cx.read());
        self.open_draft(cx, DraftItem::Instance(instance), false, true);
    }

    /// What the Parts row of `instance` says about its overrides.
    pub(crate) fn overrides_note(cx: &ViewCx<'_>, instance: &Instance) -> Option<String> {
        let part = Self::placed_part(cx, instance.source)?;
        let effective = part.effective_overrides(&instance.overrides);
        match effective.len() {
            0 => None,
            1 => {
                let (id, expression) = effective.first_key_value()?;
                let parameter = part.parameters().iter().find(|p| p.id == *id)?;
                Some(format!("{} {}", parameter.name, expression.text))
            }
            n => Some(format!("{n} parameters set")),
        }
    }

    /// Why `instance`'s part fails with its overrides where it builds with its own values.
    pub(crate) fn override_failure(&self, cx: &ViewCx<'_>, instance: &Instance) -> Option<String> {
        let part = Self::placed_part(cx, instance.source)?;
        if part.effective_overrides(&instance.overrides).is_empty() {
            return None;
        }
        let built = self.built(cx)?;
        if built
            .instance_errors
            .iter()
            .any(|(i, e)| *i == instance.id && *e == SourceError::Empty)
        {
            return Some(format!(
                "{} builds nothing with these values.",
                Self::source_name(cx, instance.source)
            ));
        }
        let own = self.cache.built(cx.view, instance.source).ok()?;
        let occurrence = built
            .model
            .occurrences
            .iter()
            .find(|o| o.id == instance.id)?;
        let error = occurrence
            .source
            .errors
            .iter()
            .find(|e| own.errors.iter().all(|o| o.step != e.step))?;
        let step = part
            .steps()
            .iter()
            .find(|s| s.id == error.step)
            .map_or("A step", |s| s.name.as_str());
        Some(format!("{step} fails with these values. {error}"))
    }

    /// The overrides typed text would set, or why the text can't stand for parameter `id`.
    fn typed_overrides(
        part: &PersistentData,
        instance: &Instance,
        id: Uuid,
        text: &str,
    ) -> Result<ParameterOverrides, String> {
        let mut overrides = instance.overrides.clone();
        let own = part.parameters().iter().find(|p| p.id == id);
        let text = text.trim();
        if text.is_empty() || own.is_some_and(|p| p.expression.text == text) {
            overrides.remove(&id);
            return Ok(overrides);
        }
        let expression = Expression::new(text, part.units());
        part.check_override(id, &expression, &instance.overrides)
            .map_err(|e| e.to_string())?;
        overrides.insert(id, expression);
        Ok(overrides)
    }

    /// Whether a parameter field of the open dialog holds text that can't be set.
    pub(crate) fn has_invalid_override(&self, cx: &ViewCx<'_>) -> bool {
        let Some(instance) = Self::draft_instance(cx) else {
            return false;
        };
        let Some(part) = Self::placed_part(cx, instance.source) else {
            return false;
        };
        self.typed_overrides
            .iter()
            .any(|(id, text)| Self::typed_overrides(part, instance, *id, text).is_err())
    }

    /// Types `text` into the field of parameter `id`, setting the override when it reads as one.
    pub(crate) fn type_override(&mut self, cx: &mut Cx<'_>, id: Uuid, text: String) {
        let Some(instance) = Self::draft_instance(&cx.read()).cloned() else {
            return;
        };
        let Some(part) = Self::placed_part(&cx.read(), instance.source) else {
            return;
        };
        let overrides = Self::typed_overrides(part, &instance, id, &text);
        self.typed_overrides.insert(id, text);
        if let Ok(overrides) = overrides {
            self.set_overrides(cx, &instance, overrides, Some(Batch::Override(id)));
        }
    }

    /// Puts the part's own value back into the field of parameter `id`.
    pub(crate) fn reset_override(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        let Some(instance) = Self::draft_instance(&cx.read()).cloned() else {
            return;
        };
        self.typed_overrides.remove(&id);
        let mut overrides = instance.overrides.clone();
        overrides.remove(&id);
        self.set_overrides(cx, &instance, overrides, None);
    }

    fn set_overrides(
        &mut self,
        cx: &mut Cx<'_>,
        instance: &Instance,
        overrides: ParameterOverrides,
        batch: Option<Batch>,
    ) {
        if overrides != instance.overrides {
            self.edit_draft(
                cx,
                batch,
                vec![AssemblyTransaction::EditInstance {
                    id: instance.id,
                    change: InstanceChange::SetOverrides(overrides),
                }],
            );
        }
    }

    /// The Parameters group of `instance`'s dialog, `None` when its part has no parameters.
    pub(crate) fn parameter_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        instance: &Instance,
    ) -> Option<iced::Element<'a, Message>> {
        use iced::widget::{column, row, text};
        let part = Self::placed_part(cx, instance.source)?;
        if part.parameters().is_empty() {
            return None;
        }
        let source = Self::source_name(cx, instance.source);
        let mut fields = column![text("Parameters").size(icara::theme::TEXT_SMALL)].spacing(4);
        if let Some(failure) = self.override_failure(cx, instance) {
            fields = fields.push(icara::status_block(vec![icara::StatusLine::error(failure)]));
        }
        for parameter in part.parameters() {
            let id = parameter.id;
            let stored = instance.overrides.get(&id);
            let typed = self.typed_overrides.get(&id);
            let shown = typed.map_or_else(
                || stored.unwrap_or(&parameter.expression).text.clone(),
                Clone::clone,
            );
            let error = typed.map_or_else(
                || {
                    stored.and_then(|expression| {
                        part.check_override(id, expression, &instance.overrides)
                            .err()
                            .map(|e| e.to_string())
                    })
                },
                |text| Self::typed_overrides(part, instance, id, text).err(),
            );
            let overridden = stored.is_some_and(|e| *e != parameter.expression);
            let field = icara::value_field(&parameter.name, shown, "")
                .on_input(move |text| Message::Draft(DraftMessage::Override(id, text)))
                .on_submit(Message::Draft(DraftMessage::Accept))
                .error(error)
                .note(overridden.then(|| format!("In {source}: {}", parameter.expression.text)));
            fields = fields.push(if overridden {
                row![
                    iced::Element::from(field),
                    icara::link_button(
                        "Reset",
                        Some(Message::Draft(DraftMessage::ResetOverride(id)))
                    ),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center)
                .into()
            } else {
                iced::Element::from(field)
            });
        }
        Some(fields.into())
    }
}
