//! The Parameters group of the instance dialogs: the placed part's
//! parameters, each overridable for this instance.

use crate::boundary::{DraftMessage, Message};
use crate::dialogs::Batch;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange};
use assembly_module::build::SourceError;
use assembly_module::session::DraftItem;
use modeling_module::expression::{self, Expression, Parameter, ParameterOverrides, Units};
use modeling_module::persistent_data::{ParameterReads, PersistentData};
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
                let overridden = part.overridden(&instance.overrides);
                let reads = overridden
                    .parameter_reads(&outer, None)
                    .shown_in(Self::units(cx));
                let set = overridden.parameters().iter().find(|p| p.id == *id);
                let value = set.and_then(|set| value_text(&reads, set));
                Some(format!(
                    "{} {}",
                    parameter.name,
                    value.unwrap_or_else(|| expression.text.clone())
                ))
            }
            n => Some(format!("{n} parameters set")),
        }
    }

    /// Why `instance`'s source fails with the values it sets where it builds with its own.
    pub(crate) fn override_failure(&self, cx: &ViewCx<'_>, instance: &Instance) -> Option<String> {
        if instance.flexible.is_some() {
            return self.position_failure(cx, instance);
        }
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
        let error = error.text(Self::units(cx));
        Some(format!("{step} fails with these values. {error}"))
    }

    /// The overrides typed text would set, or why the text can't stand for parameter `id`.
    fn typed_overrides(
        part: &PersistentData,
        units: Units,
        outer: &[Parameter],
        instance: &Instance,
        id: Uuid,
        text: &str,
    ) -> Result<ParameterOverrides, String> {
        let mut overrides = instance.overrides.clone();
        let own = part.parameters().iter().find(|p| p.id == id);
        let text = text.trim();
        let Some(own) = own else {
            overrides.remove(&id);
            return Ok(overrides);
        };
        overrides.remove(&id);
        let shown = |parameter: &Parameter, overrides: &ParameterOverrides| {
            let part = part.overridden(overrides);
            let reads = part.parameter_reads(outer, None).shown_in(units);
            reads.text(parameter)
        };
        if text.is_empty() || shown(own, &overrides) == text {
            return Ok(overrides);
        }
        let with = |expression| Parameter {
            expression,
            ..own.clone()
        };
        if let Some(stored) = instance.overrides.get(&id) {
            if shown(&with(stored.clone()), &instance.overrides) == text {
                return Ok(instance.overrides.clone());
            }
        }
        let typed = with(Expression::new(text, units));
        let expression = part
            .overridden(&instance.overrides)
            .fitting(&typed, outer, None)
            .expression;
        part.check_override(id, &expression, &instance.overrides, outer)
            .map_err(|e| e.to_string())?;
        if instance.overrides.get(&id) != Some(&expression) {
            let mut tried = instance.overrides.clone();
            tried.insert(id, expression.clone());
            let tried = part.overridden(&tried);
            let reads = tried.parameter_reads(outer, None);
            let set = tried.parameters().iter().find(|p| p.id == id);
            let refusal = set.and_then(|set| {
                let unit = reads.unit_in_place(Some(&set.name), set, reads.scope());
                workspace_kit::parameters::size_refusal(set, reads.scope(), unit)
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
        let units = Self::units(cx);
        self.typed_overrides.iter().any(|(id, text)| {
            Self::typed_overrides(part, units, &outer, instance, *id, text).is_err()
        })
    }

    /// Writes the units `before` out in the texts typed into parameter fields, once the assembly's changed.
    pub(crate) fn follow_override_units(&mut self, cx: &ViewCx<'_>, before: Units) {
        let Some(instance) = Self::draft_instance(cx) else {
            return;
        };
        let Some(part) = Self::placed_part(cx, instance.source) else {
            return;
        };
        let outer = model_cache::outer_parameters(cx.view, instance.source);
        let overridden = part.overridden(&instance.overrides);
        let reads = overridden
            .parameter_reads(&outer, None)
            .shown_in(Self::units(cx));
        for (id, text) in &mut self.typed_overrides {
            let set = overridden.parameters().iter().find(|p| p.id == *id);
            if let Some(set) = set {
                // Emptied or refused text stays as it was typed.
                let typed = Self::typed_overrides(part, before, &outer, instance, *id, text);
                if typed.is_ok_and(|overrides| overrides == instance.overrides) && !text.is_empty()
                {
                    *text = reads.text(set);
                }
            }
        }
    }

    /// Types `text` into the field of parameter `id`, setting the override when it reads as one.
    pub(crate) fn type_override(&mut self, cx: &mut Cx<'_>, id: Uuid, text: String) {
        let text = workspace_kit::ui::numbers::formula_text(text);
        let Some(instance) = Self::draft_instance(&cx.read()).cloned() else {
            return;
        };
        let Some(part) = Self::placed_part(&cx.read(), instance.source) else {
            return;
        };
        let outer = model_cache::outer_parameters(cx.view, instance.source);
        let overrides =
            Self::typed_overrides(part, Self::units(&cx.read()), &outer, &instance, id, &text);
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
        let units = Self::units(cx);
        let own_reads = part.parameter_reads(&outer, None).shown_in(units);
        let overridden = part.overridden(&instance.overrides);
        let reads = overridden.parameter_reads(&outer, None).shown_in(units);
        let mut fields =
            column![text("Sizes of this copy only").size(icara::theme::TEXT_SMALL)].spacing(4);
        for parameter in part.parameters().iter() {
            let id = parameter.id;
            let stored = instance.overrides.get(&id);
            let typed = self.typed_overrides.get(&id);
            let with = |expression| Parameter {
                expression,
                ..parameter.clone()
            };
            let set = with(stored.unwrap_or(&parameter.expression).clone());
            let shown = typed.cloned().unwrap_or_else(|| reads.text(&set));
            let error = typed.map_or_else(
                || {
                    stored.and_then(|expression| {
                        part.check_override(id, expression, &instance.overrides, &outer)
                            .err()
                            .map(|e| e.to_string())
                    })
                },
                |text| Self::typed_overrides(part, units, &outer, instance, id, text).err(),
            );
            let unit = reads.unit(&set);
            let literal = Expression::new(shown.as_str(), units);
            let value = (error.is_none()
                && (!expression::is_literal(&shown) || literal.is_foreign_in(units)))
            .then(|| value_text(&reads, &set))
            .flatten()
            .map(|v| format!("= {v}"));
            let is_set = stored.is_some_and(|e| *e != parameter.expression);
            let own = is_set.then(|| {
                let own = value_text(&own_reads, parameter)
                    .unwrap_or_else(|| parameter.expression.text.clone());
                format!("{source}: {own}")
            });
            let note = match (value, own) {
                (Some(value), Some(own)) => Some(format!("{value}, in {own}")),
                (value, own) => value.or_else(|| own.map(|own| format!("In {own}"))),
            };
            let typed = typed.filter(|text| error.is_none() && !text.trim().is_empty());
            let typed_note = typed.and_then(|text| {
                let typed = with(Expression::new(text.trim(), units));
                let note = overridden.fitting(&typed, &outer, None).note?;
                Some(workspace_kit::parameters::typed_note(&note, units))
            });
            let note = match (note, typed_note) {
                (Some(note), Some(typed)) => Some(format!("{note}. {typed}")),
                (note, typed) => note.or(typed),
            };
            let suffix = unit
                .filter(|_| !expression::names_unit(&shown))
                .map_or("", |unit| units.suffix(unit));
            let field = icara::value_field(&parameter.name, shown, suffix)
                .id(override_field_id(id))
                .on_input(move |text| Message::Draft(DraftMessage::Override(id, text)))
                .on_focus(Message::Draft(DraftMessage::OverrideFocused(id)))
                .on_blur(Message::Draft(DraftMessage::OverrideBlurred(id)))
                .on_submit(Message::Draft(DraftMessage::SubmitOverride(id)))
                .ready(self.focused_override.is_none() && self.override_target(cx) == Some(id))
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

/// The value of `parameter` in the part whose formulas are `reads`.
fn value_text(reads: &ParameterReads, parameter: &Parameter) -> Option<String> {
    workspace_kit::parameters::value_in(
        &reads.with_unit(parameter),
        reads.scope(),
        reads.unit(parameter),
        reads.units(),
    )
}
