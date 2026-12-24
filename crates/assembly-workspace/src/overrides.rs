//! The Parameters group of the instance dialogs: the placed part's
//! parameters, each overridable for this instance.

use crate::boundary::{DraftMessage, Message};
use crate::dialogs::Batch;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange};
use assembly_module::build::SourceError;
use assembly_module::session::DraftItem;
use modeling_module::expression::{self, Expression, Parameter, ParameterOverrides};
use modeling_module::number::Unit;
use modeling_module::parameters::Parameters;
use modeling_module::persistent_data::PersistentData;
use modeling_module::ModelingModule;
use project::DataId;
use uuid::Uuid;

impl AssemblyWorkspace {
    /// The design of the part `source` places, `None` for a placed assembly.
    pub(crate) fn placed_part<'v>(cx: &ViewCx<'v>, source: DataId) -> Option<&'v PersistentData> {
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
                let outer = model_cache::outer_parameters(cx.view, instance.source);
                let overridden = overridden(part, &instance.overrides);
                let value = overridden.iter().find(|p| p.id == *id).and_then(|set| {
                    let unit = parameter_unit(part, &outer, parameter);
                    workspace_kit::parameters::value_in(
                        set,
                        &overridden.scoped(&outer),
                        unit,
                        part.units(),
                    )
                });
                Some(format!(
                    "{} {}",
                    parameter.name,
                    value.unwrap_or_else(|| expression.text.clone())
                ))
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
            .any(|(i, e)| *i == instance.id && *e == SourceError::NothingWithValues)
        {
            return Some(format!(
                "{} builds nothing with these values.",
                Self::source_name(cx, instance.source)
            ));
        }
        let (_, failed) = built
            .override_failures
            .iter()
            .find(|(i, _)| *i == instance.id)?;
        let occurrence = built
            .model
            .occurrences
            .iter()
            .find(|o| o.id == instance.id)?;
        let error = occurrence
            .source
            .errors
            .iter()
            .find(|e| e.step == *failed)?;
        let step = part
            .steps()
            .iter()
            .find(|s| s.id == *failed)
            .map_or("A step", |s| s.name.as_str());
        Some(format!("{step} fails with these values. {error}"))
    }

    /// The overrides typed text would set, or why the text can't stand for parameter `id`.
    fn typed_overrides(
        part: &PersistentData,
        outer: &[Parameter],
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
        part.check_override(id, &expression, &instance.overrides, outer)
            .map_err(|e| e.to_string())?;
        if instance.overrides.get(&id) != Some(&expression) {
            let set = ParameterOverrides::from([(id, expression.clone())]);
            let mut scope = overridden(part, &instance.overrides);
            scope.apply_overrides(&set);
            let refusal = scope.iter().find(|p| p.id == id).and_then(|parameter| {
                workspace_kit::parameters::size_refusal(
                    parameter,
                    &scope.scoped(outer),
                    &part.parameter_units(&parameter.name, None),
                )
            });
            if let Some(refusal) = refusal {
                return Err(refusal.into());
            }
        }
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
        let outer = model_cache::outer_parameters(cx.view, instance.source);
        self.typed_overrides
            .iter()
            .any(|(id, text)| Self::typed_overrides(part, &outer, instance, *id, text).is_err())
    }

    /// Types `text` into the field of parameter `id`, setting the override when it reads as one.
    pub(crate) fn type_override(&mut self, cx: &mut Cx<'_>, id: Uuid, text: String) {
        let Some(instance) = Self::draft_instance(&cx.read()).cloned() else {
            return;
        };
        let Some(part) = Self::placed_part(&cx.read(), instance.source) else {
            return;
        };
        let outer = model_cache::outer_parameters(cx.view, instance.source);
        let overrides = Self::typed_overrides(part, &outer, &instance, id, &text);
        self.typed_overrides.insert(id, text);
        self.typed_override = Some(id);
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
        let outer = model_cache::outer_parameters(cx.view, instance.source);
        let own_scope = part.parameters().scoped(&outer);
        let overridden = overridden(part, &instance.overrides);
        let scope = overridden.scoped(&outer);
        let units = part.units();
        let mut fields = column![text("Parameters").size(icara::theme::TEXT_SMALL)].spacing(4);
        for parameter in part.parameters().iter() {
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
                        part.check_override(id, expression, &instance.overrides, &outer)
                            .err()
                            .map(|e| e.to_string())
                    })
                },
                |text| Self::typed_overrides(part, &outer, instance, id, text).err(),
            );
            let unit = parameter_unit(part, &outer, parameter);
            let value = (error.is_none() && !expression::is_literal(&shown))
                .then(|| {
                    let set = overridden.iter().find(|p| p.id == id)?;
                    workspace_kit::parameters::value_in(set, &scope, unit, units)
                })
                .flatten()
                .map(|v| format!("= {v}"));
            let is_set = stored.is_some_and(|e| *e != parameter.expression);
            let own = is_set.then(|| {
                let own = workspace_kit::parameters::value_in(parameter, &own_scope, unit, units)
                    .unwrap_or_else(|| parameter.expression.text.clone());
                format!("{source}: {own}")
            });
            let note = match (value, own) {
                (Some(value), Some(own)) => Some(format!("{value}, in {own}")),
                (value, own) => value.or_else(|| own.map(|own| format!("In {own}"))),
            };
            let field =
                icara::value_field(&parameter.name, shown, unit.map_or("", |u| units.suffix(u)))
                    .id(override_field_id(id))
                    .on_input(move |text| Message::Draft(DraftMessage::Override(id, text)))
                    .on_focus(Message::Draft(DraftMessage::OverrideFocused(id)))
                    .on_blur(Message::Draft(DraftMessage::OverrideBlurred(id)))
                    .on_submit(Message::Draft(DraftMessage::SubmitOverride(id)))
                    .ready(self.focused_override.is_none() && self.override_target == Some(id))
                    .error(error)
                    .note(note);
            let reset = is_set.then(|| {
                icara::link_button(
                    "Reset",
                    Some(Message::Draft(DraftMessage::ResetOverride(id))),
                )
            });
            // A row with or without Reset, so the field keeps its focus when Reset comes.
            fields = fields.push(
                row![iced::Element::from(field)]
                    .push(reset)
                    .spacing(6)
                    .align_y(iced::Alignment::Center),
            );
        }
        // A field's error line that leaves keeps its place, so the footer stays under the pointer.
        Some(icara::held_height_top(fields, instance.id.as_u64_pair().0))
    }
}

/// The widget id of the field of part parameter `id`.
pub fn override_field_id(id: Uuid) -> iced::widget::Id {
    iced::widget::Id::from(format!("assembly-override-{id}"))
}

/// The parameters of `part` with `overrides` in place of their own expressions.
fn overridden(part: &PersistentData, overrides: &ParameterOverrides) -> Parameters {
    let mut table = part.parameters().clone();
    table.apply_overrides(overrides);
    table
}

/// The unit parameter `parameter` of `part` shows in, `outer` holding what the part reads from its assembly.
fn parameter_unit(
    part: &PersistentData,
    outer: &[Parameter],
    parameter: &Parameter,
) -> Option<Unit> {
    workspace_kit::parameters::shown_unit(
        parameter,
        &part.parameters().scoped(outer),
        &part.parameter_units(&parameter.name, None),
    )
}
