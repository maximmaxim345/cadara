//! A successful boolean can swallow a copy without a build diagnostic.
//! Compare the missing positions of each pattern, including placed values.
use super::{problem, BuiltModel, Error, ModelingOperation, PersistentData, Step};
use assembly_module::{
    assembly::{Instance, InstanceTarget},
    AssemblyModule,
};
use modeling_module::{
    body::BodyId,
    expression::Parameter,
    inputs::{Halt, ProjectInputs, WalkedStep},
    operation::{
        extrude::RegionSelection,
        pattern::{Pattern, PatternSource, MAX_COUNT},
    },
    persistent_data::WalkCache,
    profile::{build_profile, RegionLookup},
    session_data::{BeforeDraft, Rollback, ShownSession, Splice},
    step_error::WalkError,
    topo::name::{CurveFragmentKey, NameTag, TopoName},
    ModelingModule,
};
use occara::shape::Shape;
use project::{Attachment, AttachmentId, DataId, ProjectView};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

// The position and its source outline or index in the list of bodies, faces or centers.
type Position = (u32, Option<CurveFragmentKey>, Option<u32>);

pub struct MissingCopy {
    pub instance: Option<Uuid>,
    pub source: DataId,
    pub step: Uuid,
    pub index: Position,
}

pub(super) fn active(part: &PersistentData) -> impl DoubleEndedIterator<Item = &Step> {
    part.steps().iter().filter(|s| !s.suppressed)
}

type Faces<'a> = BTreeMap<Uuid, Vec<(u32, &'a TopoName)>>;

fn copies(model: &BuiltModel) -> Faces<'_> {
    let mut faces = Faces::new();
    for face in model.shape.faces() {
        let Some(name) = model.names.name_of(&Shape::from_face(&face)) else {
            continue;
        };
        let name = name.whole();
        let NameTag::PatternInstance { index } = name.tag else {
            continue;
        };
        faces.entry(name.step).or_default().push((index, name));
    }
    faces
}

// Adjacent picks are fused into one extrusion. Give each connected profile
// one stable representative, independent of how many side faces survived.
pub(super) fn outlines<'a>(
    boundaries: impl Iterator<Item = &'a [CurveFragmentKey]>,
) -> BTreeMap<CurveFragmentKey, CurveFragmentKey> {
    let mut edges = BTreeMap::<_, Vec<CurveFragmentKey>>::new();
    for boundary in boundaries {
        if let Some((&first, rest)) = boundary.split_first() {
            edges.entry(first).or_default().extend_from_slice(rest);
            for &key in rest {
                edges.entry(key).or_default().push(first);
            }
        }
    }
    let mut groups = BTreeMap::new();
    while let Some(&first) = edges.keys().next() {
        let mut pending = vec![first];
        while let Some(key) = pending.pop() {
            if let Some(neighbors) = edges.remove(&key) {
                groups.insert(key, first);
                pending.extend(neighbors);
            }
        }
    }
    groups
}

#[derive(Default)]
struct Regions<'a> {
    curves: BTreeMap<CurveFragmentKey, CurveFragmentKey>,
    named: BTreeMap<&'a TopoName, u32>,
    required: BTreeSet<(Option<CurveFragmentKey>, Option<u32>)>,
}

impl<'a> Regions<'a> {
    fn bodies(model: &'a BuiltModel, bodies: &[BodyId]) -> Self {
        let mut regions = Self::default();
        let mut picked = BTreeSet::new();
        for (index, id) in (0..).zip(bodies) {
            let Some(body) = model.body(id) else { continue };
            // The walk copies an old and a current ID for the same body only once.
            if !picked.insert(&body.id) {
                continue;
            }
            regions.required.insert((None, Some(index)));
            for face in body.shape.faces() {
                if let Some(name) = model.names.name_of(&Shape::from_face(&face)) {
                    regions.named.insert(name, index);
                }
            }
        }
        regions
    }

    fn of(part: &'a PersistentData, source: Uuid, model: &BuiltModel) -> Self {
        let Some(step) = active(part).find(|s| s.id == source) else {
            return Self::default();
        };
        match &step.operation {
            ModelingOperation::Extrude(e) if e.faces.is_empty() => {
                // Use the walked sketch, including solved and projected curves.
                let Some((id, sketch)) = model.sketches.iter().find(|(id, _)| *id == e.sketch_id)
                else {
                    return Self::default();
                };
                let profile = build_profile(*id, sketch);
                if profile.regions.len() < 2 {
                    return Self::default();
                }
                let selected: Vec<_> = match &e.regions {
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
                let required = curves.values().map(|&curve| (Some(curve), None)).collect();
                Self {
                    curves,
                    required,
                    ..Self::default()
                }
            }
            ModelingOperation::Extrude(e) if e.faces.len() > 1 => {
                let mut regions = Self::default();
                for (index, face) in (0..).zip(&e.faces) {
                    let slot = regions.named.entry(&face.name).or_insert(index);
                    regions.required.insert((None, Some(*slot)));
                }
                regions
            }
            ModelingOperation::Hole(hole) => {
                let count = hole
                    .points
                    .as_ref()
                    .map_or(hole.centers.len(), |p| p.points.len());
                Self {
                    required: (0..)
                        .take(count)
                        .map(|center| (None, Some(center)))
                        .collect(),
                    ..Self::default()
                }
            }
            _ => Self::default(),
        }
    }

    // A pick may now resolve to pieces of the saved face. Prefer the
    // closest named piece so independently picked pieces stay distinct.
    fn picked_face(&self, face: &TopoName) -> Option<u32> {
        std::iter::successors(Some(face), |name| name.before_split())
            .find_map(|name| self.named.get(name))
            .or_else(|| self.named.get(face.whole()))
            .copied()
    }

    fn absent(&self, pattern: &Pattern, id: Uuid, faces: &Faces<'_>) -> Vec<Position> {
        let visible = faces.get(&id).into_iter().flatten();
        if self.required.len() < 2 {
            let seen: BTreeSet<_> = visible.map(|&(index, _)| index).collect();
            return positions(pattern)
                .filter(|index| !seen.contains(index))
                .map(|index| (index, None, None))
                .collect();
        }
        let mut seen = BTreeSet::new();
        for &(index, name) in visible {
            let Some(parent) = name.parents.first() else {
                continue;
            };
            if matches!(pattern.source(), PatternSource::Bodies { .. }) {
                if let Some(&slot) = self.named.get(parent) {
                    seen.insert((index, None, Some(slot)));
                }
                continue;
            }
            let parent = parent.whole();
            if pattern.source_steps() != [parent.step] {
                continue;
            }
            match &parent.tag {
                NameTag::FaceExtrudeCap { .. } | NameTag::FaceExtrudeSide { .. } => {
                    if let Some(slot) = parent
                        .parents
                        .first()
                        .and_then(|face| self.picked_face(face))
                    {
                        seen.insert((index, None, Some(slot)));
                    }
                }
                NameTag::ExtrudeSide { boundary } => {
                    if let Some(&curve) = self.curves.get(boundary) {
                        seen.insert((index, Some(curve), None));
                    }
                }
                NameTag::ExtrudeCap { region, .. } => {
                    if let Some(&curve) = region.boundary.iter().find_map(|k| self.curves.get(k)) {
                        seen.insert((index, Some(curve), None));
                    }
                }
                NameTag::HoleWall { center, .. } | NameTag::HoleFloor { center, .. } => {
                    seen.insert((index, None, Some(*center)));
                }
                _ => {}
            }
        }
        positions(pattern)
            .flat_map(|index| {
                self.required
                    .iter()
                    .map(move |&(curve, item)| (index, curve, item))
            })
            .filter(|position| !seen.contains(position))
            // Even a desktop pattern with many regions must not allocate the
            // full product. The report rejects more than 256 diagnostics.
            .take(MAX_COUNT as usize)
            .collect()
    }
}

/// Check each independent source region after [`crate::part_edit::check_result`] has
/// verified the positions in the build just after pattern creation.
///
/// # Errors
/// Rejects a missing pattern or a copy that left out a source region.
pub fn check_source_regions(
    part: &PersistentData,
    model: &BuiltModel,
    id: Uuid,
) -> Result<(), Error> {
    let step = super::step(part, id)?;
    let ModelingOperation::Pattern(pattern) = &step.operation else {
        return Err(Error::Invalid);
    };
    if step.suppressed || !(2..=u64::from(MAX_COUNT)).contains(&pattern.instances()) {
        return Err(Error::Invalid);
    }
    let regions = match pattern.source() {
        PatternSource::Features(steps) if steps.len() == 1 => Regions::of(part, steps[0], model),
        PatternSource::Bodies {
            bodies,
            new_body: true,
        } if bodies.len() > 1 => Regions::bodies(model, bodies),
        _ => return Ok(()),
    };
    if regions.required.len() > 1 && !regions.absent(pattern, id, &copies(model)).is_empty() {
        return Err(problem(untranslated(
            "A pattern copy left out part of the source. Check the pattern source and positions.",
        )));
    }
    Ok(())
}

// In the walk's topology names the row occupies the upper 16 bits so
// changing the column count leaves every other row's names in place.
fn positions(pattern: &Pattern) -> impl Iterator<Item = u32> {
    let columns = pattern.count().unwrap_or(2);
    let rows = pattern.second().map_or(1, |r| r.count);
    (0..rows)
        .flat_map(move |row| (0..columns).map(move |column| (row << 16) | column))
        .skip(1)
}

// A boundary replay must read the same attachments and inline parameters,
// and leave out the same stopped steps as the build it checks.
pub(super) struct Inputs<'a> {
    pub(super) view: &'a ProjectView,
    pub(super) outer: Vec<Parameter>,
    pub(super) model: &'a BuiltModel,
}

impl ProjectInputs for Inputs<'_> {
    fn attachment(&self, id: AttachmentId) -> Option<Arc<Attachment>> {
        self.view.attachment(id).cloned()
    }

    fn outer_parameters(&self, _: &[String]) -> Vec<Parameter> {
        self.outer.clone()
    }

    fn halted(&self, step: WalkedStep) -> Option<Halt> {
        self.model.errors.iter().find_map(|e| match e.error {
            WalkError::Halted(halt) if e.step == step.step => Some(halt),
            _ => None,
        })
    }
}

pub(super) fn effective<'a>(
    part: &'a PersistentData,
    instance: Option<&Instance>,
) -> Cow<'a, PersistentData> {
    match instance {
        Some(i) if !i.overrides.is_empty() => Cow::Owned(part.overridden(&i.overrides)),
        _ => Cow::Borrowed(part),
    }
}

// Ignore the common prefix even if a later operation consumes its faces.
// A changed parameter only affects the walk from its first changed use.
pub(super) fn shared(
    part: &PersistentData,
    outer: &[Parameter],
    other: &PersistentData,
    other_outer: &[Parameter],
) -> usize {
    let same_values = part.parameters() == other.parameters() && outer == other_outer;
    active(part)
        .zip(active(other))
        .take_while(|(a, b)| {
            a == b
                && (same_values
                    || a.expressions.is_empty()
                    || part.resolved(a, outer) == other.resolved(b, other_outer))
        })
        .count()
}

fn missing(
    view: &ProjectView,
    other: &ProjectView,
    data: DataId,
    model: &BuiltModel,
    instance: Option<&Instance>,
    counterpart: Option<&Instance>,
) -> Vec<(Uuid, Position)> {
    let Some(source) = view.open_data_by_id::<ModelingModule>(data) else {
        return Vec::new();
    };
    let is_pattern = |s: &Step| matches!(s.operation, ModelingOperation::Pattern(_));
    if !active(source.persistent).any(is_pattern) {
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
    let mut patterns = active(&part)
        .skip(common)
        .filter(|s| is_pattern(s))
        .peekable();
    if patterns.peek().is_none() {
        return Vec::new();
    }
    let visible = copies(model);
    let final_step = active(&part).next_back().map(|s| s.id);
    let whole = instance.is_none_or(|i| matches!(i.target, InstanceTarget::Whole));
    let cache = WalkCache::default();
    let mut features = BTreeMap::new();
    let single = Regions::default();
    let mut lost = Vec::new();
    for step in patterns {
        // Ordinary build errors are compared separately, with the original reason.
        if model.errors.iter().any(|e| e.step == step.id) {
            continue;
        }
        let (resolved, _) = part.resolved(step, &inputs.outer);
        let ModelingOperation::Pattern(pattern) = &resolved.operation else {
            continue;
        };
        if !(2..=u64::from(MAX_COUNT)).contains(&pattern.instances()) {
            continue;
        }
        let before;
        let body_regions;
        let regions = match pattern.source() {
            PatternSource::Bodies { bodies, new_body } if bodies.len() > 1 => {
                // A separate copy leaves the originals untouched. A fuse or a
                // later edit may have changed them, so use the pre-pattern model.
                let originals = if *new_body && whole && final_step == Some(step.id) {
                    model
                } else {
                    before = part.build_before_draft(
                        BeforeDraft {
                            step: step.id,
                            splice: Splice::Replace,
                            hidden_parts: &BTreeSet::new(),
                        },
                        &inputs,
                        Some(&cache.walk()),
                    );
                    &before
                };
                body_regions = Regions::bodies(originals, bodies);
                &body_regions
            }
            // Several changed patterns can repeat the same feature. Decompose
            // its solved sketch just once for this build.
            PatternSource::Features(steps) if steps.len() == 1 => features
                .entry(steps[0])
                .or_insert_with(|| Regions::of(&part, steps[0], model)),
            _ => &single,
        };
        let mut absent = regions.absent(pattern, step.id, &visible);
        // A live face proves its region existed. A later feature or placing
        // one body can hide it. Replay only ambiguous boundaries in timeline
        // order so even several such patterns share a single walk.
        if !absent.is_empty() && (!whole || final_step != Some(step.id)) {
            let session = ShownSession {
                draft: None,
                rollback: Rollback::After(step.id),
                hidden_parts: &BTreeSet::new(),
                handle_drag: false,
            };
            let boundary = part.build_shown_cached(session, &inputs, &cache.walk());
            absent = regions.absent(pattern, step.id, &copies(&boundary));
        }
        lost.extend(absent.into_iter().map(|index| (step.id, index)));
    }
    lost
}

pub fn missing_copies(
    view: &ProjectView,
    other: &ProjectView,
    data: DataId,
    built: &BuiltModel,
) -> Vec<MissingCopy> {
    let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) else {
        return missing(view, other, data, built, None, None)
            .into_iter()
            .map(|(step, index)| MissingCopy {
                instance: None,
                source: data,
                step,
                index,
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
        // must still compare the newly placed values with the old ones.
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
        let lost = checked
            .entry(key)
            .or_insert_with(|| missing(view, other, source, &placed.source, Some(item), prior));
        issues.extend(lost.iter().map(|&(step, index)| MissingCopy {
            instance: Some(item.id),
            source,
            step,
            index,
        }));
    }
    issues
}
