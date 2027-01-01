//! A Cut consumes every tool, even if only one still removes material.
//! Compare the tools at the affected steps, before later features use the result.
use super::{
    pattern_changes::{active, effective, shared, Inputs},
    solids::check_cutter,
    BuiltModel, ModelingOperation, PersistentData, Step,
};
use assembly_module::{assembly::Instance, AssemblyModule};
use model_cache::{ModelCache, Trials};
use modeling_module::{
    body::BodyId,
    operation::combine::CombineMode,
    session_data::{BeforeDraft, Rollback, ShownDraft, ShownSession, Splice},
    ModelingModule,
};
use project::{DataId, ProjectView};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub struct MissingCutter {
    pub instance: Option<Uuid>,
    pub source: DataId,
    pub step: Uuid,
    pub tool: BodyId,
}

fn consumes(step: &Step) -> bool {
    matches!(&step.operation, ModelingOperation::Combine(c)
        if c.mode == CombineMode::Cut && !c.keep_tools && !c.tools.is_empty())
}

// A gap grows each cutter before subtracting it. Ask the native preview
// what this tool alone removes, using the same growth and tolerance rules.
fn grown_cutter_hits(
    part: &PersistentData,
    step: &Step,
    tool: &BodyId,
    inputs: &Inputs<'_>,
    trials: &Trials,
) -> bool {
    let mut single = step.clone();
    let ModelingOperation::Combine(cut) = &mut single.operation else {
        return false;
    };
    cut.tools = vec![tool.clone()];
    // Otherwise the general preview difference can count the consumed
    // cutter itself as removed material even when it missed the target.
    cut.keep_tools = true;
    let session = ShownSession {
        draft: Some(ShownDraft {
            step: &single,
            splice: Splice::Replace,
            preview: true,
        }),
        rollback: Rollback::End,
        hidden_parts: &BTreeSet::new(),
        handle_drag: false,
    };
    let shown = part.build_shown_cached(session, inputs, &trials.walk());
    shown.preview.is_some_and(|p| !p.removed.is_empty())
}

fn missing(
    cache: &ModelCache,
    view: &ProjectView,
    other: &ProjectView,
    data: DataId,
    model: &BuiltModel,
    instance: Option<&Instance>,
    counterpart: Option<&Instance>,
) -> Vec<(Uuid, BodyId)> {
    let Some(source) = view.open_data_by_id::<ModelingModule>(data) else {
        return Vec::new();
    };
    if !active(source.persistent).any(consumes) {
        return Vec::new();
    }
    let inputs = Inputs {
        view,
        outer: model_cache::outer_parameters(view, data),
        model,
    };
    let part = effective(source.persistent, instance);
    let common = other
        .open_data_by_id::<ModelingModule>(data)
        .map_or(0, |old| {
            shared(
                &part,
                &inputs.outer,
                &effective(old.persistent, counterpart),
                &model_cache::outer_parameters(other, data),
            )
        });
    let trials = cache.trials(data);
    let mut misses = Vec::new();
    for step in active(&part).skip(common).filter(|s| consumes(s)) {
        // The build already reports an outright failure of this step.
        if model.errors.iter().any(|e| e.step == step.id) {
            continue;
        }
        let (resolved, _) = part.resolved(step, &inputs.outer);
        let ModelingOperation::Combine(cut) = &resolved.operation else {
            continue;
        };
        let before = (cut.growth() == 0.).then(|| {
            part.build_before_draft(
                BeforeDraft {
                    step: step.id,
                    splice: Splice::Replace,
                    hidden_parts: &BTreeSet::new(),
                },
                &inputs,
                Some(&trials.walk()),
            )
        });
        for id in &cut.tools {
            let hits = before.as_ref().map_or_else(
                || grown_cutter_hits(&part, step, id, &inputs, &trials),
                |boundary| {
                    let pick = |body| boundary.picked_body(body, &step.piece_marks);
                    cut.target
                        .as_ref()
                        .and_then(pick)
                        .zip(pick(id))
                        .is_some_and(|(target, tool)| {
                            target.id != tool.id && check_cutter(target, tool).is_ok()
                        })
                },
            );
            if !hits {
                misses.push((step.id, id.clone()));
            }
        }
    }
    misses
}

pub fn missing_cutters(
    cache: &ModelCache,
    view: &ProjectView,
    other: &ProjectView,
    data: DataId,
    built: &BuiltModel,
) -> Vec<MissingCutter> {
    let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) else {
        return missing(cache, view, other, data, built, None, None)
            .into_iter()
            .map(|(step, tool)| MissingCutter {
                instance: None,
                source: data,
                step,
                tool,
            })
            .collect();
    };
    let previous = other.open_data_by_id::<AssemblyModule>(data);
    let mut checked = BTreeMap::new();
    let mut issues = Vec::new();
    for placed in built.occurrences.iter().filter(|o| o.copy.is_none()) {
        let Some(item) = assembly.persistent.instance(placed.id) else {
            continue;
        };
        let source = item.source;
        let prior = previous
            .as_ref()
            .and_then(|a| a.persistent.instance(item.id))
            .filter(|i| i.source == source);
        // Plain placements share their source's comparison. An override reset
        // or a changed host parameter can affect only one placement.
        if item.overrides.is_empty()
            && prior.is_none_or(|i| i.overrides.is_empty())
            && assembly_module::host_of(view, source).is_none()
        {
            continue;
        }
        let key = (
            source,
            model_cache::override_id(view, source, &item.overrides),
            prior.and_then(|i| model_cache::override_id(other, source, &i.overrides)),
        );
        let lost = checked.entry(key).or_insert_with(|| {
            missing(
                cache,
                view,
                other,
                source,
                &placed.source,
                Some(item),
                prior,
            )
        });
        issues.extend(lost.iter().map(|(step, tool)| MissingCutter {
            instance: Some(item.id),
            source,
            step: *step,
            tool: tool.clone(),
        }));
    }
    issues
}
