//! The Parameters group of the instance dialogs: the placed part's
//! parameters, each overridable for this instance.

use crate::boundary::{DraftMessage, Message};
use crate::dialogs::Batch;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;

use assembly_module::assembly::{AssemblyTransaction, Instance};
use assembly_module::build::SourceError;
use assembly_module::session::DraftItem;
use assembly_module::tool::overrides::OverrideTool;
use modeling_module::expression::{self, Expression, Parameter, Units};
use modeling_module::persistent_data::PersistentData;
use modeling_module::ModelingModule;
use project::DataId;
use uuid::Uuid;

/// A text typed into a parameter field of the open dialog.
#[derive(Debug)]
pub struct TypedOverride {
    pub text: String,
    /// The draft took it. One it refused waits until it reads.
    taken: bool,
}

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
                let value = set.and_then(|set| workspace_kit::parameters::read_value(&reads, set));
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

    /// The parameters the drafted instance sets for its part, whose formulas also read `outer`.
    fn override_tool<'v>(cx: &ViewCx<'v>, outer: &'v [Parameter]) -> Option<OverrideTool<'v>> {
        let instance = Self::draft_instance(cx)?;
        let part = Self::placed_part(cx, instance.source)?;
        Some(OverrideTool::new(part, outer, instance))
    }

    /// The parameters around the part of the drafted instance, which its formulas read.
    fn override_scope(cx: &ViewCx<'_>) -> Vec<Parameter> {
        Self::draft_instance(cx).map_or_else(Vec::new, |instance| {
            model_cache::outer_parameters(cx.view, instance.source)
        })
    }

    /// Whether a parameter field of the open dialog shows text the draft has not taken or that
    /// no longer reads.
    pub(crate) fn has_invalid_override(&self, cx: &ViewCx<'_>) -> bool {
        let outer = Self::override_scope(cx);
        let Some(tool) = Self::override_tool(cx, &outer) else {
            return false;
        };
        let units = Self::units(cx);
        (self.typed_overrides.iter())
            .any(|(id, typed)| !typed.taken || tool.typed(*id, &typed.text, units).is_err())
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
        let tool = OverrideTool::new(part, &outer, instance);
        for (id, TypedOverride { text, .. }) in &mut self.typed_overrides {
            let set = overridden.parameters().iter().find(|p| p.id == *id);
            if let Some(set) = set {
                // Emptied or refused text stays as it was typed.
                let typed = tool.typed(*id, text, before);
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
        let read = cx.read();
        let outer = Self::override_scope(&read);
        let Some(tool) = Self::override_tool(&read, &outer) else {
            return;
        };
        let overrides = tool.typed(id, &text, Self::units(&read));
        let taken = overrides.is_ok();
        (self.typed_overrides).insert(id, TypedOverride { text, taken });
        self.typed_override = Some(id);
        if let Ok(overrides) = overrides {
            self.set_overrides(cx, Some(Batch::Override(id)), tool.set(overrides));
        }
    }

    /// Applies `edits` as one step with those of the same `batch`, and then the texts of other
    /// fields they make readable.
    fn set_overrides(
        &mut self,
        cx: &mut Cx<'_>,
        batch: Option<Batch>,
        edits: Vec<AssemblyTransaction>,
    ) {
        self.edit_draft(cx, batch, edits);
        self.apply_waiting_overrides(cx);
    }

    /// Sets what the texts say that the draft refused and that read now, since another field or a
    /// change of the part can make them readable.
    pub(crate) fn apply_waiting_overrides(&mut self, cx: &mut Cx<'_>) {
        if cx.read_only.is_some() {
            return;
        }
        // Each one set can break a cycle that kept another from applying.
        while let Some((id, edits)) = self.readable_override(&cx.read()) {
            if let Some(typed) = self.typed_overrides.get_mut(&id) {
                typed.taken = true;
            }
            self.edit_draft(cx, Some(Batch::Override(id)), edits);
        }
    }

    /// The first field whose text the draft refused and that reads now, with what it sets.
    fn readable_override(&self, cx: &ViewCx<'_>) -> Option<(Uuid, Vec<AssemblyTransaction>)> {
        let mut waiting = (self.typed_overrides.iter())
            .filter(|(_, typed)| !typed.taken)
            .peekable();
        waiting.peek()?;
        let outer = Self::override_scope(cx);
        let tool = Self::override_tool(cx, &outer)?;
        let units = Self::units(cx);
        waiting.find_map(|(id, typed)| {
            let set = tool.typed(*id, &typed.text, units).ok()?;
            Some((*id, tool.set(set)))
        })
    }

    /// Puts the part's own value back into the field of parameter `id`, which says why when it
    /// can't take it.
    pub(crate) fn reset_override(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        let read = cx.read();
        let outer = Self::override_scope(&read);
        let Some(tool) = Self::override_tool(&read, &outer) else {
            return;
        };
        if let Ok(overrides) = tool.reset(id) {
            self.typed_overrides.remove(&id);
            self.set_overrides(cx, None, tool.set(overrides));
        } else if let Some(own) = tool.own_text(id, Self::units(&read)) {
            let typed = TypedOverride {
                text: own,
                taken: false,
            };
            self.typed_overrides.insert(id, typed);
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
        let tool = OverrideTool::new(part, &outer, instance);
        let units = Self::units(cx);
        let own_reads = part.parameter_reads(&outer, None).shown_in(units);
        let overridden = part.overridden(&instance.overrides);
        let reads = overridden.parameter_reads(&outer, None).shown_in(units);
        let mut fields =
            column![text("Sizes of this copy only").size(icara::theme::TEXT_SMALL)].spacing(4);
        for parameter in part.parameters().iter() {
            let id = parameter.id;
            let stored = instance.overrides.get(&id);
            let typed = self.typed_overrides.get(&id).map(|typed| &typed.text);
            let with = |expression| Parameter {
                expression,
                ..parameter.clone()
            };
            let set = with(stored.unwrap_or(&parameter.expression).clone());
            let shown = typed.cloned().unwrap_or_else(|| reads.text(&set));
            let error = typed.map_or_else(
                || {
                    stored.and_then(|expression| {
                        let refused = tool.check(id, expression).err();
                        refused.map(|e| e.to_string())
                    })
                },
                |text| tool.typed(id, text, units).err().map(|e| e.to_string()),
            );
            let unit = reads.unit(&set);
            let literal = Expression::new(shown.as_str(), units);
            let value = (error.is_none()
                && (!expression::is_literal(&shown) || literal.is_foreign_in(units)))
            .then(|| workspace_kit::parameters::read_value(&reads, &set))
            .flatten()
            .map(|v| format!("= {v}"));
            let is_set = stored.is_some_and(|e| *e != parameter.expression);
            let own = is_set.then(|| {
                let own = workspace_kit::parameters::read_value(&own_reads, parameter)
                    .unwrap_or_else(|| parameter.expression.text.clone());
                format!("{source}: {own}")
            });
            let note = match (value, own) {
                (Some(value), Some(own)) => Some(format!("{value}, in {own}")),
                (value, own) => value.or_else(|| own.map(|own| format!("In {own}"))),
            };
            let typed = typed.filter(|text| error.is_none() && !text.trim().is_empty());
            let typed_note = typed.and_then(|text| {
                let typed = Expression::new(text.trim(), units);
                let note = tool.fitted(parameter, typed).note?;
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
