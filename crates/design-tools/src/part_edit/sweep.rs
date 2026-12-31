//! Sweep the requested sketch curves in order, without extending the path.
use super::{
    create_feature, id, input, mode, pattern_changes::active, problem, profile, profiles, whole,
    wire, BuiltModel, Edit, Error, ModelingOperation, PersistentData, Sketch, Step, Target, Tx,
};
use crate::health::{busy_crossings, busy_sketch, busy_sketches};
use design_commands::Limit;
use modeling_module::{
    expression::{Parameter, Values},
    free_curve::SAME_POINT,
    operation::{
        extrude::{ExtrudeMode, RegionSelection},
        sketch::SketchEntity,
        sweep::{PathCurve, RoundProfile, Sweep},
    },
    profile::{build_profile, too_busy_for_regions},
    tool::sweep,
};
use std::collections::{BTreeMap, BTreeSet};
use texts::untranslated;
use uuid::Uuid;

// Return traversal order for curves the command supports. A native path
// outside that vocabulary has no command equivalent. A broken join fails
// even on a native path.
fn command_path(sketch: &Sketch, path: &[Uuid]) -> Result<Option<Vec<Uuid>>, Error> {
    if path.len() > wire::MAX_SOLID_INPUTS {
        return Ok(None);
    }
    if path.is_empty() || path.iter().copied().collect::<BTreeSet<_>>().len() != path.len() {
        return Err(Error::Invalid);
    }
    let mut supported = true;
    let point = |id| sketch.point_position(id).ok_or(Error::Stale);
    for id in path {
        // Only stored curves. Sketch::entity also finds axes and spline arms.
        let (_, curve) = sketch
            .entities
            .iter()
            .find(|(i, _)| i == id)
            .ok_or(Error::Stale)?;
        if sketch.construction.contains(id) {
            supported = false;
        }
        let usable = match curve {
            SketchEntity::Line { start, end } => point(*start)?.distance(point(*end)?) > 1e-9,
            SketchEntity::Arc { center, start, end } => {
                let (c, a, b) = (point(*center)?, point(*start)?, point(*end)?);
                a.distance(b) > 1e-9
                    && c.distance(a) > 1e-9
                    && (c.distance(a) - c.distance(b)).abs() <= 1e-6
            }
            SketchEntity::Spline { through, .. } if (3..=16).contains(&through.len()) => {
                let mut seen = Vec::new();
                for fit in through {
                    let p = point(fit.point)?;
                    if seen
                        .iter()
                        .any(|previous| p.distance(*previous) <= SAME_POINT)
                    {
                        return Err(input(untranslated("Two points of a spline in the path lie on each other. Move them apart.")));
                    }
                    seen.push(p);
                }
                true
            }
            _ => {
                supported = false;
                true
            }
        };
        if !usable {
            return Err(input(untranslated(
                "The path has a curve without length. Remove it or give it a size.",
            )));
        }
    }
    let order = sketch.cornered_path(path).map_err(|_| {
        problem(untranslated(
            "List the Sweep curves in order along one path without gaps or branches.",
        ))
    })?;
    Ok(supported.then_some(order))
}

// A closed area elsewhere in a sketch must not hide a dangling curve.
struct Section {
    regions: usize,
    fragments: usize,
    // For every curve with a loose part, how many of its fragments
    // participate in a closed outline.
    loose: BTreeMap<Uuid, usize>,
}

impl Section {
    fn of(id: Uuid, sketch: &Sketch) -> Result<Self, Error> {
        if too_busy_for_regions(sketch) {
            return Err(busy_crossings(id));
        }
        let outline = build_profile(id, sketch);
        if outline.too_large {
            return Err(Error::TooLarge);
        }
        let boundary: BTreeSet<_> = outline
            .regions
            .iter()
            .flat_map(|r| r.key.boundary.iter().copied())
            .collect();
        let mut used = BTreeMap::new();
        for key in &boundary {
            *used.entry(key.entity).or_default() += 1;
        }
        let mut loose: BTreeMap<_, _> = outline
            .fragments
            .iter()
            .filter(|f| !boundary.contains(&f.key))
            .map(|f| {
                let id = f.key.entity;
                (id, used.get(&id).copied().unwrap_or_default())
            })
            .collect();
        for (id, _) in &sketch.entities {
            if !sketch.construction.contains(id) && !used.contains_key(id) {
                loose.insert(*id, 0);
            }
        }
        Ok(Self {
            regions: outline.regions.len(),
            fragments: outline.fragments.len(),
            loose,
        })
    }

    fn closed(&self, previous: Option<&Self>) -> Result<(), Error> {
        if self.regions > 0 && self.loose.is_empty() {
            return Ok(());
        }
        // A line can have loose ends and still contribute its middle to an
        // outline. Its old tails do not excuse the loss of that middle.
        if previous.is_some_and(|old| {
            (self.regions > 0 || old.regions == 0)
                && self
                    .loose
                    .iter()
                    .all(|(id, count)| old.loose.get(id).is_some_and(|prior| count >= prior))
        }) {
            return Ok(());
        }
        Err(problem(untranslated(
            "Use a separate Sweep profile sketch with closed curves. Mark helper lines as construction.",
        )))
    }
}

pub(super) fn create(
    part: &PersistentData,
    model: &BuiltModel,
    edit: &Edit,
    seed: Uuid,
) -> Result<Vec<Tx>, Error> {
    whole(model)?;
    let Edit::Sweep {
        name,
        mode: choice,
        path_sketch,
        path,
        profile,
    } = edit
    else {
        return Err(Error::Invalid);
    };
    let mode = mode(*choice);
    if mode == ExtrudeMode::Subtract && model.bodies.is_empty() {
        return Err(input(untranslated(
            "There is no body to cut yet. Use mode add or new_body.",
        )));
    }
    // Check both sketches once in check_budget, which runs for the planner,
    // a receipt and each placement with that placement's own parameters.
    let path_sketch = id(path_sketch)?;
    let path = path.iter().map(id).collect::<Result<Vec<_>, _>>()?;
    if path.contains(&seed) {
        return Err(Error::Invalid);
    }
    let mut sweep = Sweep {
        chain: false,
        mode,
        ..Sweep::default()
    };
    match profile {
        wire::SweepProfile::Round {
            diameter_mm,
            wall_mm,
        } => {
            let round = RoundProfile {
                diameter: *diameter_mm,
                wall: *wall_mm,
            };
            sweep::set_round(&mut sweep, true, round);
        }
        wire::SweepProfile::Sketch { sketch } => {
            sweep::take_regions(&mut sweep, id(sketch)?, RegionSelection::All);
        }
    }
    let curve = |curve| PathCurve::Sketch {
        sketch: path_sketch,
        curve,
    };
    sweep.set_path_curves(path.into_iter().map(curve).collect());
    create_feature(part, seed, name, ModelingOperation::Sweep(sweep))
}

/// Verify a just appended Sweep before a later step can hide a failed or empty result.
///
/// # Errors
/// Rejects a partial build, a sweep shifted off its requested path, and invalid or missing solids.
pub fn check_sweep_result(model: &BuiltModel, id: Uuid) -> Result<(), Error> {
    whole(model)?;
    if id.is_nil() || model.shape.is_null() || !model.shape.is_valid() {
        return Err(Error::Failed);
    }
    if model.warnings.iter().any(|issue| issue.step == id)
        || !model
            .body_of_steps(&[id])
            .is_some_and(occara::shape::Shape::is_closed_solid)
    {
        return Err(problem(untranslated(
            "Check that the Sweep makes a solid along the requested path and changes the Part.",
        )));
    }
    Ok(())
}

fn check_round(part: &PersistentData, step: &Step, host: &[Parameter]) -> Result<(), Error> {
    let (resolved, error) = part.resolved(step, host);
    let ModelingOperation::Sweep(Sweep {
        round: Some(round), ..
    }) = &resolved.operation
    else {
        return Err(Error::Invalid);
    };
    if error.is_some() || !wire::valid_round(round.diameter, round.wall) {
        return Err(input(untranslated("The round profile does not work with its sizes. The diameter is above 0, and a wall is thinner than half of it.")));
    }
    Ok(())
}

// Resolve each input sketch at most once in its own parameter scope. A
// number of Sweeps can share a path or the same section.
pub(super) struct Inputs<'a> {
    part: &'a PersistentData,
    host: &'a [Parameter],
    steps: BTreeMap<Uuid, &'a Step>,
    sketches: BTreeMap<Uuid, Sketch>,
    walked: Option<BTreeMap<Uuid, &'a Sketch>>,
    remaining: usize,
}

impl<'a> Inputs<'a> {
    pub(super) fn new(part: &'a PersistentData, host: &'a [Parameter]) -> Result<Self, Error> {
        let mut steps = BTreeMap::new();
        for step in active(part) {
            if steps.insert(step.id, step).is_some() {
                return Err(Error::Invalid);
            }
        }
        Ok(Self {
            part,
            host,
            steps,
            sketches: BTreeMap::new(),
            walked: None,
            remaining: profiles::MAX_PROFILE_WORK,
        })
    }

    // At the batch boundary the walk has resolved projections, including
    // edges of earlier features whose dimensions changed independently of
    // the profile sketch. Its placement already accounts for overrides.
    fn walked(part: &'a PersistentData, model: &'a BuiltModel) -> Result<Self, Error> {
        let mut inputs = Self::new(part, &[])?;
        let mut sketches = BTreeMap::new();
        for (id, sketch) in &model.sketches {
            if sketches.insert(*id, sketch).is_some() {
                return Err(Error::Invalid);
            }
        }
        inputs.walked = Some(sketches);
        Ok(inputs)
    }

    // Compare the values read by the step, without writing back any
    // dimension or expanding a formula-driven sketch pattern.
    pub(super) fn changed(&self, before: &Self, id: Uuid) -> bool {
        if let (Some(next), Some(old)) = (&self.walked, &before.walked) {
            return next.get(&id) != old.get(&id);
        }
        let (Some(next), Some(old)) = (self.steps.get(&id), before.steps.get(&id)) else {
            return true;
        };
        if next.operation != old.operation
            || next.merged != old.merged
            || next.solves_in_walk() != old.solves_in_walk()
        {
            return true;
        }
        if next.expressions == old.expressions
            && (next.expressions.is_empty()
                || (self.part.parameters() == before.part.parameters() && self.host == before.host))
        {
            return false;
        }
        let previous = before.part.parameters().scoped(before.host);
        let current = self.part.parameters().scoped(self.host);
        let previous = Values::new(&previous);
        let current = Values::new(&current);
        let mut inputs = next.live_expressions();
        for (old_input, old_value) in old.live_expressions() {
            let Some((input, value)) = inputs.next() else {
                return true;
            };
            if input != old_input {
                return true;
            }
            let unit = old_input.unit(&old.operation);
            if value.evaluate_with(unit, &current) != old_value.evaluate_with(unit, &previous) {
                return true;
            }
        }
        inputs.next().is_some()
    }

    pub(super) fn sketch(&mut self, id: Uuid) -> Result<&Sketch, Error> {
        let entry = self.sketches.entry(id);
        Ok(match entry {
            std::collections::btree_map::Entry::Occupied(s) => s.into_mut(),
            std::collections::btree_map::Entry::Vacant(s) => {
                let step = self.steps.get(&id).ok_or(Error::Stale)?;
                s.insert(profiles::resolved(
                    self.part,
                    step,
                    self.host,
                    &mut self.remaining,
                )?)
            }
        })
    }

    fn section(&mut self, id: Uuid) -> Result<Section, Error> {
        if let Some(walked) = &self.walked {
            let step = self.steps.get(&id).ok_or(Error::Stale)?;
            let ModelingOperation::Sketch(stored) = &step.operation else {
                return Err(Error::Invalid);
            };
            let sketch = walked.get(&id).ok_or(Error::Stale)?;
            let cost = crate::health::sketch_cost(step, stored, Some(sketch))
                .ok_or_else(|| busy_sketch(step))?;
            self.remaining = self
                .remaining
                .checked_sub(cost.max(1))
                .ok_or_else(|| busy_sketches(profiles::MAX_PROFILE_WORK))?;
            return Section::of(id, sketch);
        }
        Section::of(id, self.sketch(id)?)
    }

    // The chain flag controls desktop picking only. Preserve an existing
    // native path, such as a circle, when it still uses the same curves.
    fn check_route(&mut self, before: &mut Self, step: Uuid, sweep: &Sweep) -> Result<(), Error> {
        if !sweep.along.is_empty() {
            return Ok(());
        }
        let id = sweep.path_sketch;
        let same = before.steps.get(&step).is_some_and(|s| {
            matches!(&s.operation, ModelingOperation::Sweep(old)
                if old.along.is_empty() && old.path_sketch == id && old.path == sweep.path)
        });
        if same && !self.changed(before, id) {
            return Ok(());
        }
        // Desktop picks can be unordered. Preserve their original traversal
        // without silently reordering a new command or accepting a new gap.
        let order = command_path(self.sketch(id)?, &sweep.path)?;
        if order.as_deref() == Some(sweep.path.as_slice())
            || (same && order == command_path(before.sketch(id)?, &sweep.path)?)
        {
            return Ok(());
        }
        Err(input(untranslated("path has to name the curves of the path sketch from one end to the other, each touching the next.")))
    }

    fn check_shown(&mut self, id: Uuid, model: &BuiltModel) -> Result<(), Error> {
        let (_, shown) = profile(self.part, model, &Target::Id(id))?;
        if shown != self.sketch(id)? {
            return Err(Error::Stale);
        }
        if model.warnings.iter().any(|issue| issue.step == id) {
            return Err(Error::Failed);
        }
        Ok(())
    }
}

// Sum path lengths per section before measuring its boundaries. A sweep
// added in a separate command still shares the Part's full allowance.
#[derive(Default)]
struct Demand {
    round: usize,
    curves: BTreeMap<Uuid, usize>,
    whole: BTreeSet<Uuid>,
}

impl Demand {
    fn of(part: &PersistentData) -> Self {
        let mut demand = Self::default();
        for step in active(part) {
            let ModelingOperation::Sweep(sweep) = &step.operation else {
                continue;
            };
            let curves = sweep.path_len();
            if curves == 0 {
                continue;
            }
            if let Some(round) = sweep.round {
                // A tube also sweeps the circular boundary of its bore.
                let edges = if round.wall.is_some() { 2 } else { 1 };
                demand.round = demand.round.saturating_add(curves.saturating_mul(edges));
                continue;
            }
            match &sweep.regions {
                RegionSelection::All => {
                    demand.whole.insert(sweep.profile_sketch);
                }
                RegionSelection::Regions(picks) if picks.is_empty() => continue,
                // As with patterns, a saved pick can split into several regions.
                // Bound it by the full sketch without requiring all its curves to close.
                RegionSelection::Regions(_) => {}
            }
            let total = demand.curves.entry(sweep.profile_sketch).or_default();
            *total = total.saturating_add(curves);
        }
        demand
    }
}

const MAX_SIDES: usize = 1024;

// Cancel unchanged contributions first. Only growth needs a count of the
// rest of the Part, including when a path alone gained a curve.
fn check_sides(
    before: &mut Inputs<'_>,
    after: &mut Inputs<'_>,
    created: &BTreeSet<Uuid>,
) -> Result<(), Error> {
    let mut old = Demand::of(before.part);
    let current = Demand::of(after.part);
    let mut unchanged = Vec::new();
    let mut next = current.round;
    let mut prior = old.round;
    for (id, count) in current.curves {
        let previous = old.curves.remove(&id).unwrap_or_default();
        let changed = after.changed(before, id);
        let whole = current.whole.contains(&id);
        let finished = after.walked.is_some() && whole;
        let new = created.contains(&id) || (finished && !old.whole.contains(&id));
        if !changed && count == previous && !new {
            unchanged.push((id, count));
            continue;
        }
        let shape = after.section(id)?;
        // Path-only changes use exactly the same outline on both sides.
        // An unavailable old outline cannot justify an increase.
        let previous_shape;
        let original = match (previous, changed) {
            (0, _) => None,
            (_, false) => Some(&shape),
            (_, true) => {
                previous_shape = before.section(id).ok();
                previous_shape.as_ref()
            }
        };
        if new {
            shape.closed(None)?;
        } else if finished {
            shape.closed(original)?;
        }
        if whole
            && shape.regions > wire::MAX_SOLID_INPUTS
            && (new || original.is_none_or(|s| s.regions < shape.regions))
        {
            let what = untranslated("Closed regions of the profile of one Sweep");
            let regions = shape.regions as u64;
            return Err(Limit::new(what, wire::MAX_SOLID_INPUTS as u64, regions)
                .at(Some(id))
                .into());
        }
        let fragments = original.map_or(0, |s| s.fragments);
        prior = prior.saturating_add(fragments.saturating_mul(previous));
        next = next.saturating_add(shape.fragments.saturating_mul(count));
    }
    if next <= prior {
        return Ok(());
    }
    for (id, count) in old.curves {
        if let Ok(shape) = before.section(id) {
            prior = prior.saturating_add(shape.fragments.saturating_mul(count));
            if next <= prior {
                return Ok(());
            }
        }
    }
    let what =
        untranslated("Side faces of all Sweeps of the Part, one for each profile and path curve");
    let sides = |needs| Error::from(Limit::new(what, MAX_SIDES as u64, needs as u64));
    if next > MAX_SIDES {
        return Err(sides(next));
    }
    for (id, count) in unchanged {
        next = next.saturating_add(after.section(id)?.fragments.saturating_mul(count));
        if next > MAX_SIDES {
            return Err(sides(next));
        }
    }
    Ok(())
}

pub(super) fn check_budget(
    before: &PersistentData,
    after: &PersistentData,
    host: &[Parameter],
    model: Option<&BuiltModel>,
) -> Result<(), Error> {
    if !active(after).any(|s| matches!(s.operation, ModelingOperation::Sweep(_))) {
        return Ok(());
    }
    let mut old = Inputs::new(before, host)?;
    let mut next = Inputs::new(after, host)?;
    let mut created = BTreeSet::new();
    let mut available = BTreeSet::new();
    for step in active(after) {
        available.insert(step.id);
        let ModelingOperation::Sweep(sweep) = &step.operation else {
            continue;
        };
        let appended = !old.steps.contains_key(&step.id)
            && !before.steps().iter().any(|prior| prior.id == step.id);
        if appended {
            let mut input = |id| {
                if !available.contains(&id) {
                    return Err(Error::Stale);
                }
                if let Some(model) = model {
                    next.check_shown(id, model)?;
                }
                Ok(())
            };
            input(sweep.path_sketch)?;
            if sweep.round.is_none() {
                input(sweep.profile_sketch)?;
                if matches!(sweep.regions, RegionSelection::All) {
                    created.insert(sweep.profile_sketch);
                }
            }
        }
        if appended || old.steps.contains_key(&step.id) {
            next.check_route(&mut old, step.id, sweep)?;
        }
        if sweep.round.is_some() && next.changed(&old, step.id) {
            check_round(after, step, host)?;
        }
    }
    check_sides(&mut old, &mut next, &created)
}

// An intermediate operation can draw a line that a subsequent operation
// closes or marks as construction. At the boundary, reject any new loose
// curves while preserving unchanged desktop helpers.
pub(super) fn check_profiles(
    before: &PersistentData,
    after: &PersistentData,
    original: &BuiltModel,
    model: &BuiltModel,
) -> Result<(), Error> {
    let mut old = Inputs::walked(before, original)?;
    let mut next = Inputs::walked(after, model)?;
    check_sides(&mut old, &mut next, &BTreeSet::new())
}
