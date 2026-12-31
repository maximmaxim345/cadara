//! An earlier edit can move a cut or a fit point after its immediate build.
//! Compare the result of the complete batch in each effective placement.
use super::{
    AssemblyModule, BuiltModel, DataId, Issue, ModelCache, ModelingModule, PlanError, ProjectView,
    Uuid, MAX_DIAGNOSTICS,
};
use assembly_module::assembly::Instance;
use modeling_module::operation::{extrude::RegionSelection, ModelingOperation};
use serde_json::{json, Value};
use std::collections::{btree_map::Entry, BTreeMap};

type Checked = BTreeMap<(DataId, Option<Uuid>, Option<Uuid>), Vec<(Uuid, Value)>>;

struct Source<'a> {
    part: DataId,
    instance: Option<&'a Instance>,
    prior: Option<&'a Instance>,
    baseline: bool,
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
                message: None,
            }
        }
    }

    /// What the model says, which stays private for a placed source.
    fn says(&self, message: &str) -> Option<String> {
        self.instance.is_none().then(|| message.to_owned())
    }

    // Several placements may use the same effective dimensions. Run the
    // individual tool previews once, still reporting each affected item.
    fn missing<'a>(
        &self,
        cache: &ModelCache,
        view: &ProjectView,
        other: &ProjectView,
        model: &BuiltModel,
        checked: &'a mut Checked,
    ) -> Result<&'a [(Uuid, Value)], PlanError> {
        let key = (
            self.part,
            self.instance
                .and_then(|i| model_cache::override_id(view, self.part, &i.overrides)),
            self.prior
                .and_then(|i| model_cache::override_id(other, self.part, &i.overrides)),
        );
        Ok(match checked.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(crate::part_edit::missing_regions(
                cache,
                view,
                other,
                self.part,
                model,
                (self.instance, self.prior),
                self.baseline,
            )?),
        })
    }

    fn collect(
        &self,
        cache: &ModelCache,
        view: &ProjectView,
        other: &ProjectView,
        model: &BuiltModel,
        checked: &mut Checked,
        issues: &mut Vec<Issue>,
    ) -> Result<(), PlanError> {
        let Some(part) = view.open_data_by_id::<ModelingModule>(self.part) else {
            return Ok(());
        };
        let kind = |id| {
            let step = part.persistent.steps().iter().find(|s| s.id == id)?;
            let regions = match &step.operation {
                ModelingOperation::Sweep(_) => return Some("sweep"),
                ModelingOperation::Extrude(e) if e.faces.is_empty() => &e.regions,
                ModelingOperation::Revolve(r) => &r.regions,
                _ => return None,
            };
            matches!(regions, RegionSelection::Regions(picks) if !picks.is_empty())
                .then_some("profile")
        };
        for warning in &model.warnings {
            match kind(warning.step) {
                Some("sweep") => {
                    let detail = if warning.short_sweep_path() {
                        "short_path"
                    } else {
                        &warning.message
                    };
                    let issue = self.issue("sweep", warning.step, json!(detail));
                    issues.push(issue.saying(self.says(&warning.message)));
                }
                // The same warning text can describe a different repaired
                // outline. Its proposed acceptance records the new keys.
                Some(profile) => {
                    let issue = self.issue(profile, warning.step, json!(warning));
                    issues.push(issue.saying(self.says(&warning.message)));
                }
                None if self.instance.is_none() => {
                    let summary = json!({"severity":"warning","step":warning.step});
                    issues.push(Issue::visible(summary).saying(self.says(&warning.message)));
                }
                None => {}
            }
        }
        for lost in &model.lost_picks {
            if kind(lost.step) == Some("profile") {
                issues.push(self.issue("profile", lost.step, json!(lost.pick)));
            }
        }
        for (step, detail) in self.missing(cache, view, other, model, checked)? {
            if issues.len() >= MAX_DIAGNOSTICS {
                return Err(super::too_many_diagnostics());
            }
            issues.push(self.issue(
                kind(*step).ok_or(PlanError::Invalid)?,
                *step,
                detail.clone(),
            ));
        }
        for (step, curve, pair) in crate::sketch_edit::image::collapsed_splines(model) {
            if issues.len() >= MAX_DIAGNOSTICS {
                return Err(super::too_many_diagnostics());
            }
            issues.push(self.issue("spline", step, json!([curve, pair])));
        }
        Ok(())
    }
}

pub(super) fn collect(
    cache: &ModelCache,
    view: &ProjectView,
    other: &ProjectView,
    data: DataId,
    baseline: bool,
    model: &BuiltModel,
    issues: &mut Vec<Issue>,
) -> Result<(), PlanError> {
    let mut checked = Checked::new();
    let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) else {
        return Source {
            part: data,
            instance: None,
            prior: None,
            baseline,
        }
        .collect(cache, view, other, model, &mut checked, issues);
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
        if baseline && prior.is_none() {
            continue;
        }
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
            baseline,
        }
        .collect(cache, view, other, &placed.source, &mut checked, issues)?;
    }
    Ok(())
}
