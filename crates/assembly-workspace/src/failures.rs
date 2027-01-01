//! Why placed parts fail, as their rows, their joints and the dialogs say it.

use crate::{AssemblyWorkspace, ViewCx};
use assembly_module::assembly::Instance;
use assembly_module::build::{Failure, FailureReason, JointError, SourceError};
use assembly_module::joint::Joint;
use assembly_module::AssemblyModule;
use modeling_module::occurrence::Occurrence;
use modeling_module::step_error::StepError;
use project::{DataId, WayBack, WriteRefusal};
use uuid::Uuid;
use workspace_kit::documents::occurrence_name;
use workspace_kit::wrongs::Failure as Wrongly;

/// Whether `failure` says of a part inside a placed assembly what `wrong` says.
fn is_of(cx: &ViewCx<'_>, failure: &Failure, wrong: Wrongly) -> bool {
    match (&failure.reason, wrong) {
        (FailureReason::Step(error), Wrongly::Step { part, step }) => {
            failure.source == part && error.step == step
        }
        (FailureReason::Source(_), Wrongly::Instance { assembly, instance }) => {
            let inside = cx.view.open_data_by_id::<AssemblyModule>(assembly);
            let placed = (inside.as_ref()).and_then(|inside| inside.persistent.instance(instance));
            failure.inside == Some(assembly) && placed.is_some_and(|i| i.source == failure.source)
        }
        _ => false,
    }
}

impl AssemblyWorkspace {
    /// What fails in the parts instance `id` places. Its own values failing its part is
    /// [`Self::override_failure`], which comes first.
    pub(crate) fn failures_at(&self, cx: &ViewCx<'_>, id: Uuid) -> Vec<Failure> {
        let Some(built) = self.built(cx) else {
            return Vec::new();
        };
        let mut failures: Vec<_> = (built.failures.iter())
            .filter(|f| f.instance == id)
            .cloned()
            .collect();
        // The Parts panel asks for every row, and most fail nothing.
        if !failures.is_empty() {
            let overridden = Self::instances(cx)
                .iter()
                .find(|i| i.id == id)
                .is_some_and(|i| self.override_failure(cx, i).is_some());
            failures.retain(|f| !(overridden && f.inside.is_none()));
        }
        failures
    }

    /// Why each part failing at instance `id` fails and where to fix it, one line each, with
    /// whether nothing of the part is placed.
    fn failure_texts(&self, cx: &ViewCx<'_>, id: Uuid) -> Vec<(String, bool)> {
        let mut lines = Vec::new();
        for failure in self.failures_at(cx, id) {
            let line = (Self::failure_line(cx, &failure), failure.missing);
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
        lines
    }

    pub(crate) fn failure_lines(
        &self,
        cx: &ViewCx<'_>,
        id: Uuid,
    ) -> impl Iterator<Item = String> + use<> {
        self.failure_texts(cx, id).into_iter().map(|(line, _)| line)
    }

    /// The same lines for the status block of a dialog, a part that is placed as a warning.
    pub(crate) fn failure_statuses(
        &self,
        cx: &ViewCx<'_>,
        id: Uuid,
    ) -> impl Iterator<Item = icara::StatusLine<'static, crate::boundary::Message>> + use<> {
        self.failure_texts(cx, id)
            .into_iter()
            .map(|(line, missing)| {
                if missing {
                    icara::StatusLine::error(line)
                } else {
                    icara::StatusLine::warning(line)
                }
            })
    }

    /// What an export of the instances and copies `written` accepts lacks of the parts `instance`
    /// and its copies place and why, one line each.
    pub(crate) fn failure_gaps(
        &self,
        cx: &ViewCx<'_>,
        instance: &Instance,
        written: impl Fn(Uuid) -> bool,
    ) -> Vec<String> {
        let Some(built) = self.built(cx) else {
            return Vec::new();
        };
        // The positions of a flexible one take nothing away, and [`Self::wrong_gaps`] says them.
        let own_values = instance.flexible.is_none();
        let overridden = own_values
            .then(|| self.override_failure(cx, instance))
            .flatten();
        let mut failures = self.failures_at(cx, instance.id);
        // Asked of every part with each frame, and most fail nothing.
        if overridden.is_none() && failures.is_empty() {
            return Vec::new();
        }
        let of = |o: &&Occurrence| o.copy.map_or(o.id, |copy| copy.instance) == instance.id;
        let mut placed = built.model.occurrences.iter().filter(of).peekable();
        let missing = placed.peek().is_none();
        let first = placed.find(|o| written(o.id));
        if first.is_none() && !(missing && written(instance.id)) {
            return Vec::new();
        }
        let overridden = overridden.map(|why| {
            let name = first.map_or_else(
                || Self::instance_name(cx, instance.id),
                |placed| occurrence_name(cx.view, Self::assembly(cx).instances(), placed),
            );
            if missing {
                format!("{name} will be missing from the file. {why}")
            } else {
                format!("{name} will be incomplete in the file. {why}")
            }
        });
        if failures.iter().any(|f| f.inside.is_some()) {
            let hidden = self.failures_hidden_in(cx, instance.id);
            failures.retain(|f| !hidden.iter().any(|hidden| is_of(cx, f, *hidden)));
        }
        let own = failures.into_iter().map(|f| {
            let name = Self::failing_name(cx, &f);
            let gap = if f.missing {
                "missing from"
            } else {
                "incomplete in"
            };
            format!(
                "{name} will be {gap} the file. {}",
                Self::failure_line(cx, &f)
            )
        });
        overridden.into_iter().chain(own).collect()
    }

    fn failure_line(cx: &ViewCx<'_>, failure: &Failure) -> String {
        let source = Self::source_name(cx, failure.source);
        let name = Self::failing_name(cx, failure);
        match (&failure.reason, failure.inside) {
            (FailureReason::Step(error), _) => {
                let step = Self::failing_step(cx, failure, error);
                let fails = if failure.missing {
                    format!("{name} doesn't build, {step} fails.")
                } else {
                    format!("{step} of {name} fails.")
                };
                format!("{fails} {error} Open {source} to fix it.")
            }
            (FailureReason::Source(_), Some(assembly)) => {
                let assembly = Self::source_name(cx, assembly);
                format!("{name} isn't placed. Open {assembly} to see why.")
            }
            (FailureReason::Source(SourceError::Missing), None) => {
                Self::missing_line(cx, failure.source)
            }
            (FailureReason::Source(error), None) => error.to_string(),
        }
    }

    /// Why a row places nothing whose `source` is gone, with only what works right now for this
    /// user to bring it back.
    fn missing_line(cx: &ViewCx<'_>, source: DataId) -> String {
        let help = match cx.project.write_refusal() {
            Some(WriteRefusal::ViewOnly | WriteRefusal::OtherBranch) => {
                " Someone who can edit this branch can delete the row."
            }
            Some(_) => "",
            // An earlier state in History takes no change.
            None if cx.read_only.is_some() => "",
            None => match cx.project.way_back(source) {
                Some(WayBack::Undo) => {
                    " Undo its deletion on the Projects page, or delete the row from the Parts panel."
                }
                Some(WayBack::Branch) => {
                    " Delete the row from the Parts panel, or select an earlier version in History and choose Create branch from here."
                }
                None => return SourceError::Missing.to_string(),
            },
        };
        format!("What this row places can't be found.{help}")
    }

    /// The failing part, with the placed assembly it lies in.
    pub(crate) fn failing_name(cx: &ViewCx<'_>, failure: &Failure) -> String {
        let source = Self::source_name(cx, failure.source);
        failure.inside.map_or_else(
            || source.clone(),
            |assembly| format!("{source} in {}", Self::source_name(cx, assembly)),
        )
    }

    /// The name of the step of `failure`'s part that fails with `error`.
    pub(crate) fn failing_step(cx: &ViewCx<'_>, failure: &Failure, error: &StepError) -> String {
        Self::placed_part(cx, failure.source)
            .and_then(|part| part.steps().iter().find(|s| s.id == error.step))
            .map_or_else(|| "a step".into(), |s| s.name.clone())
    }

    /// Why `joint` holds nothing, naming the part of it that is not there.
    pub(crate) fn joint_error_text(
        &self,
        cx: &ViewCx<'_>,
        joint: &Joint,
        error: &JointError,
    ) -> String {
        let missing = (*error == JointError::MissingPart)
            .then(|| self.built(cx))
            .flatten()
            .and_then(|built| {
                built
                    .instance_errors
                    .iter()
                    .find(|(id, _)| joint.uses(*id))
                    .copied()
            });
        let Some((id, why)) = missing else {
            return Self::joint_text(cx, error);
        };
        let name = Self::instance_name(cx, id);
        match why {
            SourceError::Empty => {
                format!("{name} has no body, so this joint can't hold it.")
            }
            SourceError::NothingWithValues => format!(
                "{name} builds nothing with its values, so this joint can't hold it. Change its parameters."
            ),
            SourceError::Fails => {
                format!("{name} doesn't build, so this joint can't hold it. Open it to fix it.")
            }
            _ => format!("{name} isn't placed, so this joint can't hold it."),
        }
    }
}
