//! An earlier edit can move a cut or a fit point after its immediate build.
//! Compare the result of the complete batch in each effective placement.
use super::{
    AssemblyModule, BuiltModel, DataId, Issue, ModelingModule, PlanError, ProjectView, Uuid,
    MAX_DIAGNOSTICS,
};
use assembly_module::assembly::Instance;
use modeling_module::operation::ModelingOperation;
use serde_json::{json, Value};

struct Source<'a> {
    part: DataId,
    instance: Option<&'a Instance>,
    prior: Option<&'a Instance>,
}

impl Source<'_> {
    fn issue(&self, kind: &'static str, step: Uuid, detail: Value) -> Issue {
        // A placement can expose its own ID, never its source's sketch
        // geometry, step IDs, or the text of a model warning.
        if let Some(instance) = self.instance {
            Issue::item(kind, instance.id, json!([self.part, step, detail]))
        } else {
            Issue {
                summary: json!({"severity":"error", "kind":kind, "step":step}),
                evidence: detail,
            }
        }
    }

    fn collect(
        &self,
        view: &ProjectView,
        other: &ProjectView,
        model: &BuiltModel,
        issues: &mut Vec<Issue>,
    ) -> Result<(), PlanError> {
        let Some(part) = view.open_data_by_id::<ModelingModule>(self.part) else {
            return Ok(());
        };
        for warning in &model.warnings {
            let sweep = part.persistent.steps().iter().any(|s| {
                s.id == warning.step && matches!(s.operation, ModelingOperation::Sweep(_))
            });
            if sweep {
                let kind = if warning.short_sweep_path() {
                    "short_path"
                } else {
                    &warning.message
                };
                issues.push(self.issue("sweep", warning.step, json!(kind)));
            } else if self.instance.is_none() {
                issues.push(Issue::visible(
                    json!({"severity":"warning","step":warning.step}),
                ));
            }
        }
        for (step, key) in crate::part_edit::missing_sweep_regions(
            view,
            other,
            self.part,
            model,
            self.instance,
            self.prior,
        ) {
            if issues.len() >= MAX_DIAGNOSTICS {
                return Err(PlanError::TooLarge);
            }
            issues.push(self.issue("sweep", step, json!(key)));
        }
        for (step, curve, pair) in crate::sketch_edit::image::collapsed_splines(model) {
            if issues.len() >= MAX_DIAGNOSTICS {
                return Err(PlanError::TooLarge);
            }
            issues.push(self.issue("spline", step, json!([curve, pair])));
        }
        Ok(())
    }
}

pub(super) fn collect(
    view: &ProjectView,
    other: &ProjectView,
    data: DataId,
    model: &BuiltModel,
    issues: &mut Vec<Issue>,
) -> Result<(), PlanError> {
    let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) else {
        return Source {
            part: data,
            instance: None,
            prior: None,
        }
        .collect(view, other, model, issues);
    };
    let previous = other.open_data_by_id::<AssemblyModule>(data);
    for placed in model.occurrences.iter().filter(|o| o.copy.is_none()) {
        let Some(item) = assembly.persistent.instance(placed.id) else {
            continue;
        };
        let prior = previous
            .as_ref()
            .and_then(|a| a.persistent.instance(item.id))
            .filter(|i| i.source == item.source);
        // A plain instance uses the source's check. Include both sides
        // of a changed override, even when the new value is the default.
        if item.overrides.is_empty()
            && prior.is_none_or(|i| i.overrides.is_empty())
            && assembly_module::host_of(view, item.source).is_none()
        {
            continue;
        }
        Source {
            part: item.source,
            instance: Some(item),
            prior,
        }
        .collect(view, other, &placed.source, issues)?;
    }
    Ok(())
}
