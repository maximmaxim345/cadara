//! A later pick can consume a face or stock from the batch even when
//! the feature being edited and its sketch are both independent.
use super::{
    changed_values, parameters, profile_inputs, profile_sketch, same_geometry, Error,
    PersistentData, Step, Uuid, P,
};
use modeling_module::expression::names;
use modeling_module::operation::{
    extrude::{ExtrudeExtent, ExtrudeMode, RegionSelection},
    ModelingChange, ModelingOperation as Feature, Operation,
};
use std::collections::{BTreeMap, BTreeSet};

type Index<'a> = BTreeMap<Uuid, (usize, &'a Step)>;

fn index(part: &PersistentData) -> Index<'_> {
    let mut steps = BTreeMap::new();
    for (position, step) in part.steps().iter().enumerate() {
        steps.entry(step.id).or_insert((position, step));
    }
    steps
}

// Through all and To next measure the existing body even for a
// separate solid. A blind New body can be built without it.
const fn reaches_body(extent: &ExtrudeExtent) -> bool {
    matches!(
        extent,
        ExtrudeExtent::ThroughAll | ExtrudeExtent::UpToNext | ExtrudeExtent::UpToNextBackward
    )
}

// A mode, face selection and region list can each be restored by a
// different Undo stack. Keep every observed choice of those fields,
// including the original ones, without enumerating their combinations.
#[derive(Default)]
struct Profiles {
    sketches: BTreeSet<Uuid>,
    regions: BTreeSet<Uuid>,
    stock: BTreeSet<Uuid>,
    reach: BTreeSet<Uuid>,
}

impl Profiles {
    fn include(&mut self, id: Uuid, op: &Feature) {
        let (sketch, regions, mode) = match op {
            Feature::Extrude(e) => {
                if reaches_body(&e.extent) {
                    self.reach.insert(id);
                    self.stock.insert(id);
                }
                (e.faces.is_empty(), &e.regions, e.mode())
            }
            Feature::Revolve(r) => (true, &r.regions, r.mode),
            _ => return,
        };
        if sketch {
            self.sketches.insert(id);
        }
        if matches!(regions, RegionSelection::Regions(items) if !items.is_empty()) {
            self.regions.insert(id);
        }
        if mode != ExtrudeMode::NewBody {
            self.stock.insert(id);
        }
    }

    fn affected(&self) -> impl Iterator<Item = &Uuid> {
        self.reach
            .iter()
            .chain(self.sketches.intersection(&self.regions))
    }
}

fn bodies(part: &PersistentData, before: Option<Uuid>) -> impl Iterator<Item = Uuid> + '_ {
    part.steps()
        .iter()
        .take_while(move |s| Some(s.id) != before)
        .filter(|s| {
            !s.suppressed
                && !matches!(
                    s.operation,
                    Feature::Sketch(_) | Feature::Datum(_) | Feature::ReferenceImage(_)
                )
        })
        .map(|s| s.id)
}

// A successful combined cut can hide a second region that misses.
// Check both the material before the last dependent feature and the
// sketches and datums the selected profiles or the material read.
fn check_inputs(
    old: &PersistentData,
    written: &PersistentData,
    current: &Index<'_>,
    cuts: BTreeSet<Option<Uuid>>,
    mut needed: Vec<Uuid>,
) -> Result<BTreeSet<Uuid>, Error> {
    if let Some(before) = cuts.into_iter().max_by_key(|id| {
        id.and_then(|id| current.get(&id))
            .map_or(usize::MAX, |&(position, _)| position)
    }) {
        let start = needed.len();
        needed.extend(bodies(written, before));
        if !bodies(old, before).eq(needed[start..].iter().copied()) {
            return Err(Error::Stale);
        }
    }
    let mut inputs = BTreeSet::new();
    if needed.is_empty() {
        return Ok(inputs);
    }
    let previous = index(old);
    let values = changed_values(old, written);
    while let Some(id) = needed.pop() {
        if !inputs.insert(id) {
            continue;
        }
        let left = previous.get(&id).map(|&(_, step)| step);
        let right = current.get(&id).map(|&(_, step)| step);
        if !same_geometry(left, right, values.as_ref()) {
            return Err(Error::Stale);
        }
        if let Some(step) = right {
            needed.extend(step.operation.referenced_steps());
        }
    }
    Ok(inputs)
}

// A shorter cut can be a new depth, a formula on the feature, a
// changed parameter of an existing formula, or a move of its sketch.
// Only follow formulas that actually read a later parameter.
fn adjusted(part: &PersistentData, later: &[&P]) -> BTreeSet<Uuid> {
    let mut steps = BTreeSet::new();
    let mut pending = Vec::new();
    for tx in later {
        match tx {
            P::SetParameter(p) => pending.push(p.name.as_str()),
            P::SetExpression { step_id, .. }
            | P::ReplaceReferences { step_id, .. }
            | P::Suppress {
                step_id,
                suppressed: false,
            }
            | P::Edit {
                step_id,
                change: ModelingChange::Sketch(_) | ModelingChange::Datum(_),
            } => {
                steps.insert(*step_id);
            }
            _ => {}
        }
    }
    if !pending.is_empty() {
        let mut readers = BTreeMap::<String, Vec<&str>>::new();
        for p in part.parameters().iter() {
            for name in names(&p.expression.text) {
                readers.entry(name).or_default().push(&p.name);
            }
        }
        let affected = parameters::dependents(&readers, pending);
        for step in part.steps() {
            if step
                .live_expressions()
                .flat_map(|(_, e)| names(&e.text))
                .any(|name| affected.contains(name.as_str()))
            {
                steps.insert(step.id);
            }
        }
    }
    // A changed datum can move a sketch through any number of
    // intermediate planes. Follow users once, even for cyclic references.
    if !steps.is_empty() {
        let mut users = BTreeMap::<Uuid, Vec<Uuid>>::new();
        for step in part.steps() {
            for source in step.operation.referenced_steps() {
                users.entry(source).or_default().push(step.id);
            }
        }
        let mut pending = steps.iter().copied().collect::<Vec<_>>();
        while let Some(id) = pending.pop() {
            if let Some(readers) = users.get(&id) {
                pending.extend(readers.iter().copied().filter(|&user| steps.insert(user)));
            }
        }
    }
    steps
}

pub(super) fn check(
    old: &PersistentData,
    written: &PersistentData,
    later: &[&P],
    added: &BTreeSet<Uuid>,
) -> Result<(), Error> {
    let touched = adjusted(written, later);
    if touched.is_empty()
        && !later.iter().any(|tx| {
            matches!(
                tx,
                P::Create(_) | P::Edit { .. } | P::ReplaceReferences { .. }
            )
        })
    {
        return Ok(());
    }
    let current = index(written);
    let created = later
        .iter()
        .filter_map(|tx| match tx {
            P::Create(c) => Some((c.id, c)),
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();
    let mut changed = BTreeMap::new();
    let mut profiles = Profiles::default();
    // A profile created by this batch vanishes with it. An independent
    // change to an older parameter does not need the vanished feature.
    for id in touched.difference(added) {
        if let Some((_, step)) = current.get(id) {
            profiles.include(*id, &step.operation);
        }
    }
    for tx in later {
        match tx {
            P::Create(c) => profiles.include(c.id, &c.operation),
            P::ReplaceReferences { replacements, .. }
                if replacements
                    .iter()
                    .any(|(_, to)| added.contains(&to.name.step)) =>
            {
                return Err(Error::Stale);
            }
            P::Edit { step_id, change } => {
                let profile = matches!(
                    change,
                    ModelingChange::Extrude(_) | ModelingChange::Revolve(_)
                );
                if added.is_empty() && !profile {
                    continue;
                }
                // Follow field edits on both older steps and later creates.
                // Use the model's list of owners for every desktop tool.
                let Some(source) = created
                    .get(step_id)
                    .map(|c| &c.operation)
                    .or_else(|| current.get(step_id).map(|(_, step)| &step.operation))
                else {
                    continue;
                };
                let operation = changed.entry(*step_id).or_insert_with(|| {
                    profiles.include(*step_id, source);
                    source.clone()
                });
                operation.apply_change(change.clone());
                if !added.is_empty()
                    && operation
                        .referenced_steps()
                        .iter()
                        .any(|owner| added.contains(owner))
                {
                    return Err(Error::Stale);
                }
                profiles.include(*step_id, operation);
            }
            _ => {}
        }
    }
    let mut profiles_used = Vec::new();
    let mut cuts = BTreeSet::new();
    for &id in profiles.affected() {
        profiles_used.push(id);
        if profiles.stock.contains(&id) {
            cuts.insert(created.get(&id).map_or(Some(id), |c| c.before));
        }
    }
    let needs_stock = !cuts.is_empty();
    let sketch = |id| {
        current
            .get(&id)
            .and_then(|(_, step)| profile_sketch(&step.operation))
    };
    profiles_used.extend(later.iter().flat_map(|tx| profile_inputs(tx, sketch)));
    let inputs = check_inputs(old, written, &current, cuts, profiles_used)?;
    parameters::check_repicks(old, written, later, &inputs, needs_stock)
}
