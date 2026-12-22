//! Why placed parts fail, as their rows, their joints and the dialogs say it.

use crate::{AssemblyWorkspace, ViewCx};
use assembly_module::build::{Failure, FailureReason, JointError, SourceError};
use assembly_module::joint::Joint;
use modeling_module::step_error::StepError;
use uuid::Uuid;

impl AssemblyWorkspace {
    /// What fails in the parts instance `id` places. Its own values failing its part is
    /// [`Self::override_failure`], which comes first.
    pub(crate) fn failures_at(&self, cx: &ViewCx<'_>, id: Uuid) -> Vec<Failure> {
        let overridden = Self::instances(cx)
            .iter()
            .find(|i| i.id == id)
            .is_some_and(|i| self.override_failure(cx, i).is_some());
        self.built(cx).map_or_default(|built| {
            built
                .failures
                .iter()
                .filter(|f| f.instance == id && !(overridden && f.inside.is_none()))
                .cloned()
                .collect()
        })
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
            (FailureReason::Source(error), None) => error.to_string(),
        }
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
            return error.to_string();
        };
        let name = Self::instance_name(cx, id);
        match why {
            SourceError::Empty => {
                format!("{name} has no design yet, so this joint can't hold it.")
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
