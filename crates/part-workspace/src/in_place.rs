//! What the part says about its placements while it is edited in place in an assembly.

use crate::boundary::Message;
use crate::{PartWorkspace, ViewCx};
use assembly_module::assembly::Instance;
use assembly_module::AssemblyModule;
use model_cache::DraftedRun;
use modeling_module::persistent_data::{BuiltModel, ParameterReads, PersistentData, Step};
use modeling_module::step_error::{StepError, StepWarning};
use project::DataId;
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use uuid::Uuid;
use workspace_kit::documents;
use workspace_kit::placements::{self, Placement};

/// How many other placements whose builds fail a dialog names before it counts the rest.
const NAMED_FAILURES: usize = 3;

impl PartWorkspace {
    /// The placements of the part in the assembly on screen it is edited in place in, those of the
    /// assembly holding the edited one first, then those of every other assembly it places. Each in
    /// the order of its assembly's Parts panel, `None` in the part's own tab.
    ///
    /// An assembly placed more than once sets the same values at each, so its placements count once.
    pub(crate) fn placements(cx: &ViewCx<'_>) -> Option<Vec<Placement>> {
        let in_place = cx.in_place?;
        let mut assemblies = vec![in_place.host];
        let mut around = VecDeque::from([in_place.around]);
        let mut seen = BTreeSet::new();
        while let Some(assembly) = around.pop_front() {
            if !seen.insert(assembly) {
                continue;
            }
            if assembly != in_place.host {
                assemblies.push(assembly);
            }
            let instances = Self::placed_in(cx, assembly).iter();
            around.extend(instances.map(|instance| instance.source));
        }
        let part = Self::persistent(cx);
        let placements = assemblies.into_iter().flat_map(|assembly| {
            let placed = Self::placed_in(cx, assembly).iter();
            let placed = placed.filter(|instance| instance.source == cx.data);
            placed.map(move |instance| Self::placement(cx, part, assembly, instance))
        });
        Some(placements.collect())
    }

    /// The instances of `assembly`, none for a part.
    fn placed_in<'v>(cx: &ViewCx<'v>, assembly: DataId) -> &'v [Instance] {
        let assembly = cx.view.open_data_by_id::<AssemblyModule>(assembly);
        assembly.map_or_default(|assembly| assembly.persistent.instances())
    }

    /// `instance` of `assembly`, named with that assembly when it is not the one holding the edited
    /// placement.
    fn placement(
        cx: &ViewCx<'_>,
        part: &PersistentData,
        assembly: DataId,
        instance: &Instance,
    ) -> Placement {
        let instances = Self::placed_in(cx, assembly);
        let name = documents::instance_name(cx.view, instances, instance.id);
        let beside = cx.in_place.is_some_and(|at| at.host == assembly);
        Placement {
            name: if beside {
                name
            } else {
                documents::placed_in(&name, &documents::source_name(cx.view, assembly))
            },
            edited: beside && cx.in_place.is_some_and(|at| at.instance == instance.id),
            overrides: part.effective_overrides(&instance.overrides),
        }
    }

    /// The placement edited in place, `None` in the part's own tab.
    pub(crate) fn edited_placement(cx: &ViewCx<'_>) -> Option<Placement> {
        let at = cx.in_place?;
        let mut instances = Self::placed_in(cx, at.host).iter();
        let instance = instances.find(|instance| instance.id == at.instance)?;
        Some(Self::placement(cx, Self::persistent(cx), at.host, instance))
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
            || Self::placed_reads(cx, &edited),
            Self::units(cx),
        )
    }

    /// How the part reads its parameters with the overrides of `placement`.
    pub(crate) fn placed_reads(cx: &ViewCx<'_>, placement: &Placement) -> ParameterReads {
        Self::persistent(cx)
            .overridden(&placement.overrides)
            .parameter_reads(
                &Self::outer_parameters(cx),
                Self::draft(cx).map(|d| &d.item),
            )
            .shown_in(Self::units(cx))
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
                documents::source_name(cx.view, cx.data)
            )
        })
    }

    /// The builds of the part to its end with its draft that the assembly around it placed last.
    pub(crate) fn placed_runs(&self, cx: &ViewCx<'_>) -> Vec<DraftedRun> {
        cx.in_place.map_or_default(|at| {
            let cache = &self.cache;
            cache.hosted_runs(at.around, &at.way, cx.data)
        })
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
        let name = documents::source_name(cx.view, cx.data);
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
        let placements = Self::placements(cx).unwrap_or_default();
        let others = placements.iter().filter(|placement| !placement.edited);
        // Only values of their own let a placement fail where the part does not.
        if others
            .clone()
            .all(|placement| placement.overrides.is_empty())
        {
            return Vec::new();
        }
        // A step the part's own values fail at says so on its own.
        let Some(own) = self.cache.drafted_ready(cx.view, cx.data) else {
            return Vec::new();
        };
        let known = |step: Uuid| {
            let mut known = errors.iter().chain(&own.errors);
            known.any(|error| error.step == step)
        };
        let runs = self.placed_runs(cx);
        let mut lines: Vec<_> = others
            .filter_map(|placement| {
                let id = model_cache::override_id(cx.view, cx.data, &placement.overrides)?;
                let run = runs.iter().find(|run| run.overrides == Some(id))?;
                let mut failed = run.value.as_ref().ok()?.errors.iter();
                let failed = failed.find(|error| !known(error.step))?;
                let name = Self::step(cx, failed.step).map_or_else(|| "A step".into(), |s| s.name);
                Some(icara::StatusLine::error(format!(
                    "With {}'s values: {name} fails. {}",
                    placement.name,
                    failed.text(Self::units(cx))
                )))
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
