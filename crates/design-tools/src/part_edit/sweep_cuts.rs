//! A combined cutter can leave one hole uncut without a build warning.
//! Check the disconnected areas of a sketch Sweep at the step that cut them.

use super::{
    pattern_changes::{active, effective, outlines, shared, Inputs},
    BuiltModel, ModelingOperation, PersistentData, Step,
};
use assembly_module::assembly::Instance;
use modeling_module::{
    operation::{
        extrude::{ExtrudeMode, RegionSelection, REMOVES_NOTHING},
        sweep::Sweep,
    },
    persistent_data::WalkCache,
    profile::{build_profile, RegionLookup, RegionRef},
    session_data::{Rollback, ShownDraft, ShownSession, Splice},
    topo::name::{CurveFragmentKey, NameTag},
    ModelingModule,
};
use occara::shape::Shape;
use project::{DataId, ProjectView};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

type Groups = BTreeMap<CurveFragmentKey, Vec<RegionRef>>;

fn section(step: &Step) -> Option<&Sweep> {
    match &step.operation {
        ModelingOperation::Sweep(sweep)
            if sweep.mode == ExtrudeMode::Subtract && sweep.round.is_none() =>
        {
            Some(sweep)
        }
        _ => None,
    }
}

// Adjacent regions are swept as one. A remaining side or cap of that
// region proves it intersected the stock, even after later operations.
fn unseen(sweep: &Sweep, model: &BuiltModel, visible: &BTreeSet<CurveFragmentKey>) -> Groups {
    let Some((id, sketch)) = model
        .sketches
        .iter()
        .find(|(id, _)| *id == sweep.profile_sketch)
    else {
        return Groups::new();
    };
    let profile = build_profile(*id, sketch);
    if profile.regions.len() < 2 {
        return Groups::new();
    }
    let selected: Vec<_> = match &sweep.regions {
        RegionSelection::All => profile.regions.iter().collect(),
        RegionSelection::Regions(picks) => {
            let mut lookup = RegionLookup::new(&profile, sketch);
            picks
                .iter()
                .filter_map(|pick| lookup.pick(pick))
                .flat_map(|found| found.regions)
                .collect()
        }
    };
    let curves = outlines(selected.iter().map(|area| area.key.boundary.as_slice()));
    let mut groups = Groups::new();
    for area in selected {
        if let Some(key) = area.key.boundary.first().and_then(|k| curves.get(k)) {
            groups
                .entry(*key)
                .or_default()
                .push(RegionRef::new(area.key.clone(), area.probe));
        }
    }
    // A single missed group already has the walk's no-cut warning.
    if groups.len() < 2 {
        return Groups::new();
    }
    for key in visible {
        if let Some(group) = curves.get(key) {
            groups.remove(group);
        }
    }
    groups
}

fn cut_faces(model: &BuiltModel) -> BTreeMap<Uuid, BTreeSet<CurveFragmentKey>> {
    let mut faces = BTreeMap::<_, BTreeSet<_>>::new();
    for face in model.shape.faces() {
        let Some(name) = model.names.name_of(&Shape::from_face(&face)) else {
            continue;
        };
        let name = name.whole();
        match &name.tag {
            NameTag::SweepSide { profile, .. } => {
                faces.entry(name.step).or_default().insert(*profile);
            }
            NameTag::ExtrudeCap { region, .. } => {
                faces.entry(name.step).or_default().extend(&region.boundary);
            }
            _ => {}
        }
    }
    faces
}

// Absence alone is ambiguous: a later step can erase a face or a cutter
// can completely remove one body. Preview the group alone against the
// original stock, sharing the unchanged prefix across previews.
fn cuts(
    part: &PersistentData,
    step: &Step,
    picks: Vec<RegionRef>,
    inputs: &Inputs<'_>,
    cache: &WalkCache,
) -> bool {
    let mut single = step.clone();
    let ModelingOperation::Sweep(sweep) = &mut single.operation else {
        return false;
    };
    sweep.regions = RegionSelection::Regions(picks);
    let shown = part.build_shown_cached(
        ShownSession {
            draft: Some(ShownDraft {
                step: &single,
                splice: Splice::Replace,
                preview: true,
            }),
            rollback: Rollback::End,
            hidden_parts: &BTreeSet::new(),
            handle_drag: false,
        },
        inputs,
        &cache.walk(),
    );
    // The preview can contain the cutter even when it misses every
    // body. The walk tests actual overlap before applying the cut.
    !shown.errors.iter().any(|e| e.step == step.id)
        && !shown
            .warnings
            .iter()
            .any(|w| w.step == step.id && w.message.starts_with(REMOVES_NOTHING))
}

pub fn missing_sweep_regions(
    view: &ProjectView,
    other: &ProjectView,
    data: DataId,
    model: &BuiltModel,
    instance: Option<&Instance>,
    counterpart: Option<&Instance>,
) -> Vec<(Uuid, CurveFragmentKey)> {
    let Some(source) = view.open_data_by_id::<ModelingModule>(data) else {
        return Vec::new();
    };
    if !active(source.persistent).any(|s| section(s).is_some()) {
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
    let cache = WalkCache::default();
    let mut misses = Vec::new();
    let mut faces = None;
    for step in active(&part).skip(common) {
        let Some(sweep) = section(step) else {
            continue;
        };
        if model.errors.iter().any(|e| e.step == step.id) {
            continue;
        }
        let seen = faces.get_or_insert_with(|| cut_faces(model));
        for (key, group) in unseen(sweep, model, seen.entry(step.id).or_default()) {
            if !cuts(&part, step, group, &inputs, &cache) {
                misses.push((step.id, key));
            }
        }
    }
    misses
}
