//! A combined tool can leave one profile unused without a build warning.
//! Check the disconnected areas at the step that combined them with the stock.

use super::{
    pattern_changes::{active, effective, outlines, selected, shared, Inputs},
    problem, profiles,
    sweep::Inputs as SketchInputs,
    wire, BuiltModel, Error, ModelingOperation, PersistentData, Sketch, Step,
};
use crate::health::{busy_crossings, busy_sketch, busy_sketches};
use assembly_module::assembly::Instance;
use model_cache::{ModelCache, Trials};
use modeling_module::{
    expression::Parameter,
    operation::extrude::{ExtrudeMode, RegionSelection, ADDS_NOTHING, REMOVES_NOTHING},
    profile::{build_profile, too_busy_for_regions, Profile, ProfileRegion, RegionRef},
    session_data::{BeforeDraft, Rollback, ShownDraft, ShownSession, Splice},
    step_error::{ProfileError, WalkError},
    topo::name::{CurveFragmentKey, NameTag},
    ModelingModule,
};
use occara::shape::Shape;
use project::{DataId, ProjectView};
use serde_json::{json, Value};
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};
use texts::untranslated;
use uuid::Uuid;

type Groups = BTreeMap<CurveFragmentKey, Vec<RegionRef>>;
type Faces = BTreeMap<Uuid, BTreeSet<CurveFragmentKey>>;

pub(super) struct Section<'a> {
    sketch: Uuid,
    regions: &'a RegionSelection,
    mode: ExtrudeMode,
}

impl<'a> Section<'a> {
    pub(super) fn picked(operation: &'a ModelingOperation) -> Option<Self> {
        let (sketch, regions, mode) = match operation {
            ModelingOperation::Extrude(e) if e.faces.is_empty() => {
                (e.sketch_id, &e.regions, e.mode())
            }
            ModelingOperation::Revolve(r) => (r.sketch_id, &r.regions, r.mode),
            _ => return None,
        };
        matches!(regions, RegionSelection::Regions(picks) if !picks.is_empty()).then_some(Self {
            sketch,
            regions,
            mode,
        })
    }

    fn of(operation: &'a ModelingOperation) -> Option<Self> {
        match operation {
            ModelingOperation::Sweep(s) if s.round.is_none() && s.mode == ExtrudeMode::Subtract => {
                Some(Self {
                    sketch: s.profile_sketch,
                    regions: &s.regions,
                    mode: s.mode,
                })
            }
            _ => Self::picked(operation),
        }
    }
}

// Bound each new or changed section in the effective parameter scope.
// A batch may still be drawing the sketch. Check its picks only after
// the last edit, when all the curves that close it are present.
pub(super) fn check_budget(
    before: &PersistentData,
    after: &PersistentData,
    host: &[Parameter],
) -> Result<(), Error> {
    let picked = |step: &Step| Some((step.id, Section::picked(&step.operation)?.sketch));
    let mut current = active(after).filter_map(picked).peekable();
    if current.peek().is_none() {
        return Ok(());
    }
    let previous: BTreeMap<_, _> = active(before).filter_map(picked).collect();
    let mut sketches = BTreeMap::<Uuid, bool>::new();
    for (feature, sketch) in current {
        *sketches.entry(sketch).or_default() |= previous.get(&feature) != Some(&sketch);
    }
    let old = SketchInputs::new(before, host)?;
    let mut next = SketchInputs::new(after, host)?;
    for (id, added) in sketches {
        if added || next.changed(&old, id) {
            match next.sketch(id) {
                // A missing or suppressed sketch has no geometry to build.
                Err(Error::Stale) if !added => continue,
                sketch => bounded_profile(id, sketch?)?,
            };
        }
    }
    Ok(())
}

fn bounded_profile(id: Uuid, sketch: &Sketch) -> Result<Profile, Error> {
    if too_busy_for_regions(sketch) {
        return Err(busy_crossings(id));
    }
    let profile = build_profile(id, sketch);
    if profile.too_large {
        return Err(Error::TooLarge);
    }
    Ok(profile)
}

// Adjacent regions are swept as one. A remaining side or cap of a cut
// proves it intersected the stock, even after later operations.
fn unseen(selected: Vec<&ProfileRegion>, visible: Option<&BTreeSet<CurveFragmentKey>>) -> Groups {
    if selected.len() < 2 {
        return Groups::new();
    }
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
    // A single missed group already has the walk's no-change warning.
    if groups.len() < 2 {
        return Groups::new();
    }
    for key in visible.into_iter().flatten() {
        if let Some(group) = curves.get(key) {
            groups.remove(group);
        }
    }
    groups
}

fn cut_faces(model: &BuiltModel) -> Faces {
    let mut faces = Faces::new();
    for face in model.shape.faces() {
        let Some(name) = model.names.name_of(&Shape::from_face(&face)) else {
            continue;
        };
        let name = name.whole();
        match &name.tag {
            NameTag::SweepSide { profile, .. } | NameTag::ExtrudeSide { boundary: profile } => {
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

// Absence alone is ambiguous. A later step can erase a face or a cutter
// can completely remove one body. Preview the group alone against the
// original stock, sharing the unchanged prefix across previews.
fn changes_stock(
    part: &PersistentData,
    step: &Step,
    picks: Vec<RegionRef>,
    inputs: &Inputs<'_>,
    trials: &Trials,
) -> bool {
    let mut single = step.clone();
    let regions = match &mut single.operation {
        ModelingOperation::Sweep(s) => &mut s.regions,
        ModelingOperation::Extrude(e) => &mut e.regions,
        ModelingOperation::Revolve(r) => &mut r.regions,
        _ => return false,
    };
    *regions = RegionSelection::Regions(picks);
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
        &trials.walk(),
    );
    // The preview can contain the cutter even when it misses every
    // body. The walk tests actual overlap before applying the cut.
    !shown.errors.iter().any(|e| e.step == step.id)
        && !shown.warnings.iter().any(|w| {
            w.step == step.id
                && (w.message.starts_with(REMOVES_NOTHING) || w.message.starts_with(ADDS_NOTHING))
        })
}

struct Checks<'a> {
    inputs: Inputs<'a>,
    trials: Trials,
    faces: Option<Faces>,
    profiles: BTreeMap<Uuid, Profile>,
    remaining: usize,
}

impl<'a> Checks<'a> {
    fn new(trials: Trials, view: &'a ProjectView, data: DataId, model: &'a BuiltModel) -> Self {
        Self {
            inputs: Inputs::of(view, data, model),
            trials,
            faces: None,
            profiles: BTreeMap::new(),
            remaining: profiles::MAX_PROFILE_WORK,
        }
    }

    // Filling a closed void can erase every face of the tool. Only in
    // this case compare the actual volumes on either side of the step.
    fn gained_material(&self, part: &PersistentData, id: Uuid) -> bool {
        let before = part.build_before_draft(
            BeforeDraft {
                step: id,
                splice: Splice::Replace,
                hidden_parts: &BTreeSet::new(),
            },
            &self.inputs,
            Some(&self.trials.walk()),
        );
        let after = &self.inputs.model.shape;
        after.is_closed_solid()
            && before
                .shape
                .measures()
                .zip(after.measures())
                .is_some_and(|(a, b)| {
                    a.volume.is_finite() && b.volume.is_finite() && b.volume > a.volume
                })
    }

    fn misses(
        &mut self,
        part: &PersistentData,
        step: &Step,
        section: &Section<'_>,
    ) -> Result<Vec<Value>, Error> {
        let model = self.inputs.model;
        let id = section.sketch;
        let Some((_, sketch)) = model.sketches.iter().find(|(key, _)| *key == id) else {
            return Err(Error::Stale);
        };
        let exact = !matches!(step.operation, ModelingOperation::Sweep(_));
        let temporary;
        let profile = if exact {
            match self.profiles.entry(id) {
                Entry::Occupied(slot) => slot.into_mut(),
                Entry::Vacant(slot) => {
                    let source = super::step(part, id)?;
                    let ModelingOperation::Sketch(stored) = &source.operation else {
                        return Err(Error::Invalid);
                    };
                    let cost = crate::health::sketch_cost(source, stored, Some(sketch))
                        .ok_or_else(|| busy_sketch(source))?;
                    self.remaining = self
                        .remaining
                        .checked_sub(cost.max(1))
                        .ok_or_else(|| busy_sketches(profiles::MAX_PROFILE_WORK))?;
                    slot.insert(bounded_profile(id, sketch)?)
                }
            }
        } else {
            // Sweep uses its own profile budget.
            temporary = build_profile(id, sketch);
            &temporary
        };
        let mut missed = Vec::new();
        let mut members = BTreeSet::new();
        let areas = selected(
            profile,
            sketch,
            section.regions,
            exact.then_some(&mut members),
            |pick, now| {
                if exact {
                    let keys: Vec<_> = now.iter().map(|r| &r.key).collect();
                    missed.push(json!([pick.key, keys]));
                }
            },
        );
        missed.extend(members.into_iter().map(|boundary| json!(boundary)));
        if section.mode == ExtrudeMode::NewBody || areas.len() < 2 {
            return Ok(missed);
        }
        // An Add can retain a face flush with the stock without adding
        // material. Check each group independently even if it has a name.
        // An unpinned depth can change sign under a formula.
        let signed = matches!(&step.operation, ModelingOperation::Extrude(e)
            if e.picked_mode.is_none() && !step.expressions.is_empty());
        let visible = if section.mode == ExtrudeMode::Subtract && !signed {
            self.faces
                .get_or_insert_with(|| cut_faces(model))
                .get(&step.id)
        } else {
            None
        };
        for (key, group) in unseen(areas, visible) {
            if exact {
                self.remaining = self
                    .remaining
                    .checked_sub(1)
                    .ok_or_else(|| busy_sketches(profiles::MAX_PROFILE_WORK))?;
            }
            if !changes_stock(part, step, group, &self.inputs, &self.trials) {
                missed.push(json!(key));
            }
        }
        Ok(missed)
    }
}

pub fn missing_regions(
    cache: &ModelCache,
    view: &ProjectView,
    other: &ProjectView,
    data: DataId,
    model: &BuiltModel,
    (instance, counterpart): (Option<&Instance>, Option<&Instance>),
    baseline: bool,
) -> Result<Vec<(Uuid, Value)>, Error> {
    let Some(source) = view.open_data_by_id::<ModelingModule>(data) else {
        return Ok(Vec::new());
    };
    if !active(source.persistent).any(|s| Section::of(&s.operation).is_some()) {
        return Ok(Vec::new());
    }
    let mut checks = Checks::new(cache.trials(data), view, data, model);
    let part = effective(source.persistent, instance);
    let other_source = other.open_data_by_id::<ModelingModule>(data);
    // A deleted or suppressed feature can no longer introduce a missed cut.
    // Rebuilding its old oversized profile would block that very repair.
    let retained = baseline.then(|| {
        other_source
            .as_ref()
            .into_iter()
            .flat_map(|source| active(source.persistent))
            .filter(|s| Section::of(&s.operation).is_some())
            .map(|s| s.id)
            .collect::<BTreeSet<_>>()
    });
    let common = other_source.map_or(0, |old| {
        shared(
            &part,
            &checks.inputs.outer,
            &effective(old.persistent, counterpart),
            &model_cache::outer_parameters(other, data),
        )
    });
    let mut misses = Vec::new();
    for step in active(&part).skip(common) {
        let Some(section) = Section::of(&step.operation) else {
            continue;
        };
        if retained.as_ref().is_some_and(|ids| !ids.contains(&step.id)) {
            continue;
        }
        // The walk applies surviving picks even after it reports a missing
        // region. A pre-existing loss must not hide a second missed cut.
        if model.errors.iter().any(|e| {
            e.step == step.id
                && !matches!(
                    e.error,
                    WalkError::Profile(
                        ProfileError::MissingRegion(_) | ProfileError::MissingText(_)
                    )
                )
        }) {
            continue;
        }
        for detail in checks.misses(&part, step, &section)? {
            misses.push((step.id, detail));
        }
    }
    Ok(misses)
}

/// Check a newly appended Extrude or Revolve with selected sketch regions.
///
/// # Errors
/// Rejects an incomplete build, a changed selection or a region that made no change.
pub fn check_profile_result(
    view: &ProjectView,
    data: DataId,
    model: &BuiltModel,
    id: Uuid,
) -> Result<(), Error> {
    super::whole(model)?;
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .ok_or(Error::Stale)?
        .persistent;
    let step = super::step(part, id)?;
    let section = Section::picked(&step.operation).ok_or(Error::Invalid)?;
    if step.suppressed
        || id.is_nil()
        || matches!(&step.operation, ModelingOperation::Revolve(r) if r.axis.is_none())
        || !matches!(section.regions, RegionSelection::Regions(p) if p.len() <= wire::MAX_PICKS)
    {
        return Err(Error::Invalid);
    }
    if model.bodies.is_empty() || model.shape.is_null() || !model.shape.is_valid() {
        return Err(Error::Failed);
    }
    let mut checks = Checks::new(Trials::current(), view, data, model);
    if model.warnings.iter().any(|w| w.step == id)
        || !checks.misses(part, step, &section)?.is_empty()
    {
        return Err(problem(untranslated(
            "Check that each selected profile makes a solid and changes the Part.",
        )));
    }
    // A cut may consume a whole body and leave no new face to name.
    let solid = model.body_of_steps(&[id]).map_or_else(
        || match section.mode {
            ExtrudeMode::Subtract => true,
            ExtrudeMode::Add => checks.gained_material(part, id),
            ExtrudeMode::NewBody => false,
        },
        Shape::is_closed_solid,
    );
    solid.then_some(()).ok_or(Error::Failed)
}
