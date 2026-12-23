//! What the part says about its placements while it is edited in place in an assembly.

use crate::boundary::Message;
use crate::{PartWorkspace, ViewCx};
use assembly_module::build::BuiltAssembly;
use assembly_module::AssemblyModule;
use modeling_module::expression::Parameter;
use modeling_module::persistent_data::{BuiltModel, Step};
use modeling_module::step_error::{StepError, StepWarning};
use std::sync::Arc;
use uuid::Uuid;
use workspace_kit::placements::{self, Placement};

/// How many other placements whose builds fail a dialog names before it counts the rest.
const NAMED_FAILURES: usize = 3;

impl PartWorkspace {
    /// The placements of the part in the assembly it is edited in place in, in the order of that
    /// assembly's Parts panel, `None` in its own tab.
    pub(crate) fn placements(cx: &ViewCx<'_>) -> Option<Vec<Placement>> {
        let in_place = cx.in_place?;
        let instances = cx
            .view
            .open_data_by_id::<AssemblyModule>(in_place.host)?
            .persistent
            .instances();
        let part = Self::persistent(cx);
        Some(
            instances
                .iter()
                .filter(|instance| instance.source == cx.data)
                .map(|instance| Placement {
                    name: workspace_kit::documents::instance_name(cx.view, instances, instance.id),
                    edited: instance.id == in_place.instance,
                    overrides: part.effective_overrides(&instance.overrides),
                })
                .collect(),
        )
    }

    /// The placement edited in place, `None` in the part's own tab.
    pub(crate) fn edited_placement(cx: &ViewCx<'_>) -> Option<Placement> {
        Self::placements(cx)?.into_iter().find(|p| p.edited)
    }

    /// The note under a dialog's number field reading `expression` in `unit` while the part is
    /// edited in place, naming the edited placement's value where it differs from the part's.
    pub(crate) fn field_placement_note(
        cx: &ViewCx<'_>,
        expression: &modeling_module::expression::Expression,
        unit: modeling_module::number::Unit,
    ) -> Option<String> {
        let edited = Self::edited_placement(cx)?;
        placements::field_note(
            expression,
            unit,
            Self::persistent(cx).parameters(),
            &Self::outer_parameters(cx),
            &edited,
            Self::units(cx),
        )
    }

    /// The notes under the Parameters row of `parameter` naming its value at each placement.
    pub(crate) fn parameter_notes(cx: &ViewCx<'_>, parameter: &Parameter) -> Vec<String> {
        let Some(placements) = Self::placements(cx) else {
            return Vec::new();
        };
        let part = Self::persistent(cx);
        let uses = part.parameter_units(&parameter.name, Self::draft(cx).map(|d| &d.item));
        let unit =
            workspace_kit::parameters::shown_unit(parameter, &Self::scope_parameters(cx), &uses);
        placements::row_notes(
            parameter,
            part.parameters(),
            &Self::outer_parameters(cx),
            &placements,
            unit,
            Self::units(cx),
        )
    }

    /// The part to its end with its own values, as Accept would leave it with the open draft,
    /// `None` in its own tab, while the edited placement builds with the part's own values and
    /// before the build lands.
    pub(crate) fn own_values(&self, cx: &ViewCx<'_>) -> Option<Arc<BuiltModel>> {
        if Self::edited_placement(cx)?.overrides.is_empty() {
            return None;
        }
        if Self::draft(cx).is_some() {
            self.cache.drafted_ready(cx.view, cx.data)
        } else {
            self.cache.built_ready(cx.view, cx.data)
        }
    }

    /// What a step failing only at the edited placement says after its error.
    pub(crate) fn builds_with_own_values(&self, cx: &ViewCx<'_>, step: Uuid) -> Option<String> {
        let own = self.own_values(cx)?;
        own.errors.iter().all(|e| e.step != step).then(|| {
            format!(
                "{} builds with its own values.",
                workspace_kit::documents::source_name(cx.view, cx.data)
            )
        })
    }

    /// The assembly around the part edited in place as last built behind it.
    pub(crate) fn hosted_assembly(
        cx: &ViewCx<'_>,
        cache: &model_cache::ModelCache,
    ) -> Option<Arc<BuiltAssembly>> {
        let in_place = cx.in_place?;
        cache
            .hosted(in_place.host, in_place.instance, cx.data)?
            .output::<BuiltAssembly>()
    }

    /// The lines of the draft's dialog for what the other builds of the draft found that the
    /// edited placement's build, holding `errors` and `warnings`, did not: the part with its own
    /// values, then each other placement that fails.
    pub(crate) fn other_build_lines(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
        errors: &[StepError],
        warnings: &[StepWarning],
    ) -> Vec<icara::StatusLine<'static, Message>> {
        let mut lines = Vec::new();
        if !Self::drafting(cx, step.id) {
            return lines;
        }
        let name = workspace_kit::documents::source_name(cx.view, cx.data);
        if let Some(own) = self.own_values(cx) {
            let status = Self::tool(cx).status(step, &self.dialog, &own.errors, &own.warnings, &[]);
            for error in status.errors.into_iter().filter(|e| !errors.contains(e)) {
                let text = error.text(Self::units(cx));
                let line = icara::StatusLine::error(format!("With {name}'s own values: {text}"));
                lines.push(match self.failed_input(cx, &error.error, step) {
                    Some((_, repair)) => line.action("Pick again", repair),
                    None => line,
                });
            }
            for warning in status
                .warnings
                .into_iter()
                .filter(|w| !warnings.contains(w))
            {
                let Some(failed) = &warning.pick_again else {
                    continue;
                };
                let repair = self
                    .failed_input(cx, failed, step)
                    .and_then(|(_, repair)| repair);
                lines.push(
                    icara::StatusLine::warning(format!(
                        "With {name}'s own values: a pick was repaired, check it."
                    ))
                    .action("Pick again", repair),
                );
            }
        }
        lines.extend(self.failing_placement_lines(cx, errors));
        lines
    }

    /// "With Leg 3's values: Fillet 1 fails." for each other placement whose build fails at a
    /// step where the part's own values and the edited placement's `errors` don't, the first
    /// [`NAMED_FAILURES`] by name and "And 2 more placements fail." for the rest.
    fn failing_placement_lines(
        &self,
        cx: &ViewCx<'_>,
        errors: &[StepError],
    ) -> Vec<icara::StatusLine<'static, Message>> {
        let (Some(in_place), Some(built)) = (cx.in_place, Self::hosted_assembly(cx, &self.cache))
        else {
            return Vec::new();
        };
        let Some(host) = cx.view.open_data_by_id::<AssemblyModule>(in_place.host) else {
            return Vec::new();
        };
        let instances = host.persistent.instances();
        let mut lines: Vec<_> = built
            .override_failures
            .iter()
            .filter(|(instance, step)| {
                *instance != in_place.instance
                    && errors.iter().all(|e| e.step != *step)
                    && instances
                        .iter()
                        .any(|i| i.id == *instance && i.source == cx.data)
            })
            .map(|(instance, step)| {
                let placement =
                    workspace_kit::documents::instance_name(cx.view, instances, *instance);
                let name = Self::step(cx, *step).map_or_else(|| "A step".into(), |s| s.name);
                let reason = built
                    .model
                    .occurrences
                    .iter()
                    .find(|o| o.id == *instance)
                    .and_then(|o| o.source.errors.iter().find(|e| e.step == *step))
                    .map_or_default(|e| format!(" {}", e.text(Self::units(cx))));
                icara::StatusLine::error(format!(
                    "With {placement}'s values: {name} fails.{reason}"
                ))
            })
            .collect();
        let more = lines.len().saturating_sub(NAMED_FAILURES);
        if more > 0 {
            lines.truncate(NAMED_FAILURES);
            lines.push(icara::StatusLine::error(if more == 1 {
                "And 1 more placement fails.".to_string()
            } else {
                format!("And {more} more placements fail.")
            }));
        }
        lines
    }
}
