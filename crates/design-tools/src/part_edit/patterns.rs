//! Copy a whole body or the material changed by one earlier feature.
use super::{
    create_feature, id, problem, solids, step, wire, Axis, BuiltModel, Edit, Error,
    ModelingOperation, PersistentData, Step, Target, Tx, WorldAxis,
};
use design_commands::valid_distance_mm;
use modeling_module::{
    body::BodyId,
    expression::{Parameter, Values},
    inputs::ProjectInputs,
    number::Input,
    operation::{
        pattern::{Pattern, PatternSource},
        sketch::SketchEntity,
        sketch_solve::{apply_solution_from, solve_typed},
    },
    persistent_data::WalkCache,
    profile::{build_profile, too_busy_for_regions},
    session_data::{Rollback, ShownSession},
    topo::name::{NameTag, TopoName},
};
use occara::shape::Shape;
use sketch_solver::SolveStatus;
use std::collections::{BTreeMap, BTreeSet};
use texts::untranslated;
use uuid::Uuid;

// The count of one pattern alone cannot bound the work of copying earlier
// patterns, or a feature that drilled many holes at once.
const MAX_COPIES: u64 = 256;
const MAX_NAME_BYTES: usize = 16 * 1024 * 1024;
// Bound the timeline scanned by the walk and the number of prefix builds.
const MAX_PREFIX_STEPS: usize = 256;
const MAX_PREFIX_PATTERNS: usize = 32;
// Match sketch inspection's Part-wide limit on work in the solver.
const MAX_PROFILE_WORK: usize = 1024;

// Keep only the inputs that exceed the command limits. Unrelated edits
// must preserve a desktop pattern even if it uses an unsupported extent.
#[derive(Default, PartialEq)]
struct InvalidExtent {
    first: Option<(u32, f64)>,
    second: Option<(u32, f64)>,
    sweep: Option<f64>,
}

impl InvalidExtent {
    fn of(pattern: &Pattern) -> Self {
        let row = |count: u32, spacing: f64| {
            let span = spacing * f64::from(count.saturating_sub(1));
            (!valid_distance_mm(spacing) || !valid_distance_mm(span)).then_some((count, spacing))
        };
        match pattern {
            Pattern::Linear {
                count,
                spacing,
                second,
                ..
            } => Self {
                first: row(*count, *spacing),
                second: second.as_ref().and_then(|r| row(r.count, r.spacing)),
                sweep: None,
            },
            Pattern::Circular { angle, .. } => Self {
                sweep: (!(0.001_f64.to_radians()..=std::f64::consts::TAU).contains(angle))
                    .then_some(*angle),
                ..Self::default()
            },
            Pattern::Mirror { .. } => Self::default(),
        }
    }
}

struct Demand {
    instances: u64,
    ready: bool,
    invalid_extent: InvalidExtent,
}

impl Demand {
    const fn grows_from(&self, prior: &Self) -> bool {
        self.instances > prior.instances || (self.ready && !prior.ready)
    }

    fn excessive(&self) -> bool {
        self.instances > u64::from(wire::MAX_PATTERN_COUNT)
            || self.invalid_extent != InvalidExtent::default()
    }
}

#[derive(Default)]
struct Budget {
    copies: u64,
    patterns: BTreeMap<Uuid, Demand>,
}

// A copied body may be joined back into its original. Repeating that
// doubles the material each time even with one copy per pattern. Track
// the weight by creator, the key the command uses to identify one body.
fn body_weight(held: &BTreeMap<Uuid, u64>, ids: &[BodyId]) -> u64 {
    ids.iter().fold(0_u64, |sum, id| {
        sum.saturating_add(held.get(&id.step).copied().unwrap_or(1))
    })
}

// A feature pattern copies everything between the snapshots just before
// its first and just after its last source. Store each span once to count
// even nested copies in a single pass through the steps.
fn feature_span<T: Ord + Copy>(spans: &BTreeMap<Uuid, (T, T)>, steps: &[Uuid]) -> Option<(T, T)> {
    steps
        .iter()
        .filter_map(|source| spans.get(source).copied())
        .reduce(|(low, high), (start, end)| (low.min(start), high.max(end)))
}

// Only examine profiles that a feature pattern can actually repeat. Walk
// the union of the source ranges once, even for nested desktop patterns.
fn copied_sketches(part: &PersistentData) -> BTreeMap<Uuid, u64> {
    let steps = part.steps();
    let mut sketches = BTreeMap::new();
    if !steps.iter().any(|s| {
        !s.suppressed
            && matches!(&s.operation, ModelingOperation::Pattern(p) if !p.source_steps().is_empty())
    }) {
        return sketches;
    }
    let mut positions = BTreeMap::new();
    let mut ranges = Vec::new();
    for (index, step) in steps.iter().enumerate().filter(|(_, s)| !s.suppressed) {
        if let ModelingOperation::Pattern(pattern) = &step.operation {
            if let Some(range) = feature_span(&positions, pattern.source_steps()) {
                ranges.push(range);
            }
        }
        positions.insert(step.id, (index, index + 1));
    }
    ranges.sort_unstable();
    let mut visited = 0;
    for (start, end) in ranges {
        if end <= visited {
            continue;
        }
        for step in &steps[start.max(visited)..end] {
            if let ModelingOperation::Extrude(e) = &step.operation {
                if !step.suppressed && e.faces.is_empty() {
                    // A missing sketch cannot establish a safe upper bound.
                    sketches.insert(e.sketch_id, MAX_COPIES + 1);
                }
            }
        }
        visited = end;
    }
    sketches
}

// Bound the same nested curves and expressions as sketch inspection
// before resolving or solving anything. A projected edge or font would
// require model or project inputs. A formula changing a sketch pattern can
// materialize many more curves while resolving. Fail closed on those.
fn region_count(
    part: &PersistentData,
    step: &Step,
    host: &[Parameter],
    remaining: &mut usize,
) -> Option<u64> {
    let ModelingOperation::Sketch(stored) = &step.operation else {
        return None;
    };
    let cost = crate::health::sketch_cost(step, stored, None)?;
    *remaining = remaining.checked_sub(cost.max(1))?;
    if stored.has_projections()
        || stored
            .entities
            .iter()
            .any(|(_, e)| matches!(e, SketchEntity::Text(_)))
        || step
            .live_expressions()
            .any(|(input, _)| matches!(input, Input::SketchPattern { .. }))
    {
        return None;
    }
    let (resolved, error) = part.resolved(step, host);
    let (ModelingOperation::Sketch(sketch), None) = (&resolved.operation, error) else {
        return None;
    };
    crate::sketch_edit::image::check_solver_input(sketch).ok()?;
    // The walk places derived geometry before solving typed dimensions.
    let mut placed = sketch.with_projections(sketch);
    let placed_cost = crate::health::sketch_cost(step, stored, Some(&placed))?;
    *remaining = remaining.checked_sub(placed_cost.saturating_sub(cost))?;
    if step.solves_in_walk() && !placed.constraints.is_empty() {
        let solved = solve_typed(&placed);
        if solved.status != SolveStatus::Converged {
            return None;
        }
        apply_solution_from(&mut placed, &solved, sketch);
    }
    crate::sketch_edit::image::check_solver_input(&placed).ok()?;
    if too_busy_for_regions(&placed) {
        return None;
    }
    // A pick can follow a whole family or split into several regions.
    // Charge all regions before adjacent ones are merged.
    let profile = build_profile(step.id, &placed);
    (!profile.too_large && !profile.regions.is_empty()).then_some(profile.regions.len() as u64)
}

// A source can be idle even with all of its picks intact. Check formula
// errors along the dependency chain. Inspect sketch values without writing
// them back, since changing a sketch pattern can generate many curves.
fn source_inputs(part: &PersistentData, step: &Step, host: &[Parameter]) -> bool {
    if step.expressions.is_empty() || matches!(step.operation, ModelingOperation::Pattern(_)) {
        return true;
    }
    let ModelingOperation::Sketch(sketch) = &step.operation else {
        return part.resolved(step, host).1.is_none();
    };
    let parameters = part.parameters().scoped(host);
    let values = Values::new(&parameters);
    let mut kinds = BTreeMap::new();
    step.live_expressions().all(|(input, expression)| {
        let Ok(value) = expression.evaluate_with(input.unit(&step.operation), &values) else {
            return false;
        };
        match *input {
            Input::Dimension(_) | Input::TextHeight(_) => value > 0.,
            Input::SketchOffset => true,
            Input::Number(number) => number.accepts(value),
            Input::SketchPattern {
                pattern,
                value: field,
            } => {
                let Some(source) = sketch.pattern(pattern) else {
                    return false;
                };
                let kind = kinds.entry(pattern).or_insert_with(|| source.kind.clone());
                field.set(kind, value);
                field.accepts(value) && kind.fits()
            }
        }
    })
}

impl Budget {
    fn of(part: &PersistentData, host: &[Parameter], count_regions: bool) -> Result<Self, Error> {
        let mut budget = Self::default();
        let mut profiles = if count_regions {
            copied_sketches(part)
        } else {
            BTreeMap::new()
        };
        let mut available = BTreeSet::new();
        let mut remaining = MAX_PROFILE_WORK;
        let mut held = BTreeMap::new();
        let mut spans = BTreeMap::new();
        let mut total = 0_u64;
        for s in part.steps().iter().filter(|s| !s.suppressed) {
            // A present pattern can still be idle because an earlier source,
            // or an input to that source, is missing or suppressed.
            let mut ready = s
                .operation
                .referenced_steps()
                .into_iter()
                .all(|id| id.is_nil() || available.contains(&id))
                && source_inputs(part, s, host);
            let weight = match &s.operation {
                ModelingOperation::Pattern(_) => {
                    let (resolved, error) = part.resolved(s, host);
                    let ModelingOperation::Pattern(pattern) = &resolved.operation else {
                        return Err(Error::Invalid);
                    };
                    ready &= error.is_none();
                    let instances = pattern.instances();
                    let sources = match pattern.source() {
                        PatternSource::Bodies {
                            bodies: ids,
                            new_body,
                        } => {
                            let weight = body_weight(&held, ids);
                            held.insert(s.id, weight);
                            if !new_body {
                                for id in ids {
                                    let body = held.entry(id.step).or_insert(1);
                                    *body = body.saturating_mul(instances);
                                }
                            }
                            weight
                        }
                        PatternSource::Features(steps) => feature_span(&spans, steps)
                            .map_or(0, |(start, end): (u64, u64)| end.saturating_sub(start)),
                    };
                    // A failed formula leaves its stored number in place.
                    // Fixing it activates the step, even with that same count.
                    budget.patterns.insert(
                        s.id,
                        Demand {
                            instances,
                            ready,
                            invalid_extent: InvalidExtent::of(pattern),
                        },
                    );
                    let copies = instances.saturating_sub(1).saturating_mul(sources.max(1));
                    budget.copies = budget.copies.saturating_add(copies);
                    copies
                }
                ModelingOperation::Combine(combine) => {
                    let tools = body_weight(&held, &combine.tools);
                    if let Some(target) = &combine.target {
                        let body = held.entry(target.step).or_insert(1);
                        *body = body.saturating_add(tools);
                    }
                    tools
                }
                ModelingOperation::Hole(hole) => hole
                    .points
                    .as_ref()
                    .map_or(hole.centers.len(), |points| points.points.len())
                    as u64,
                ModelingOperation::Sketch(_) => {
                    if let Some(weight) = profiles.get_mut(&s.id) {
                        if let Some(regions) = region_count(part, s, host, &mut remaining) {
                            *weight = regions;
                        }
                    }
                    1
                }
                ModelingOperation::Extrude(e) if e.faces.is_empty() => {
                    profiles.get(&e.sketch_id).copied().unwrap_or(1)
                }
                ModelingOperation::Extrude(e) => e.faces.len() as u64,
                _ => 1,
            };
            if ready {
                available.insert(s.id);
            }
            let end = total.saturating_add(weight.max(1));
            if spans.insert(s.id, (total, end)).is_some() {
                return Err(Error::Invalid);
            }
            total = end;
        }
        Ok(budget)
    }
}

// Copies keep their source names as parents. Bound the nested data too,
// including material repeatedly copied and joined back into one body.
fn check_names(model: &BuiltModel, instances: u64) -> Result<(), Error> {
    let count = usize::try_from(instances).map_err(|_| Error::TooLarge)?;
    let mut left = MAX_NAME_BYTES.checked_div(count).ok_or(Error::Invalid)?;
    for (name, live) in model.names.named() {
        let bytes = size_of::<TopoName>().saturating_add(name.heap_size());
        left = left
            .checked_sub(bytes.saturating_mul(live.len()))
            .ok_or(Error::TooLarge)?;
    }
    Ok(())
}

struct Host<'a>(&'a [Parameter]);

impl ProjectInputs for Host<'_> {
    fn outer_parameters(&self, _: &[String]) -> Vec<Parameter> {
        self.0.to_vec()
    }
}

// Without the matching build of a placement, stop before each pattern up to
// the last growing one. Check each source before the walk may multiply it.
// A shared cache reuses the already checked leading steps.
fn check_prefixes(
    part: &PersistentData,
    host: &[Parameter],
    budget: &Budget,
    last: Uuid,
) -> Result<(), Error> {
    if part.steps().len() > MAX_PREFIX_STEPS {
        return Err(Error::TooLarge);
    }
    let inputs = Host(host);
    let cache = WalkCache::default();
    let mut previous = Rollback::Start;
    let mut remaining = MAX_PREFIX_PATTERNS;
    for step in part.steps().iter().filter(|s| !s.suppressed) {
        if let Some(demand) = budget.patterns.get(&step.id) {
            remaining = remaining.checked_sub(1).ok_or(Error::TooLarge)?;
            if demand.excessive() || !demand.ready {
                return Err(Error::TooLarge);
            }
            let session = ShownSession {
                draft: None,
                rollback: previous,
                hidden_parts: &BTreeSet::new(),
                handle_drag: false,
            };
            let prefix = part.build_shown_cached(session, &inputs, &cache.walk());
            whole(&prefix)?;
            check_names(&prefix, demand.instances)?;
            if step.id == last {
                return Ok(());
            }
        }
        previous = Rollback::After(step.id);
    }
    Err(Error::Invalid)
}

/// Check the active, resolved pattern counts and extents before rebuilding a changed Part.
/// An unrelated edit may leave an existing large desktop pattern in place.
///
/// # Errors
/// Rejects ambiguous steps, unsafe copy counts, extents and topology growth,
/// or an incomplete source when a pattern grows.
pub fn check_budget(before: &PersistentData, after: &PersistentData) -> Result<(), Error> {
    check_budget_with_host(before, after, &[])
}

/// Like [`check_budget`], resolving an inline Part's expressions in its host's scope.
///
/// # Errors
/// Rejects unsafe copy counts, extents and topology growth, or an incomplete source.
pub fn check_budget_with_host(
    before: &PersistentData,
    after: &PersistentData,
    host: &[Parameter],
) -> Result<(), Error> {
    check(before, after, host, None)
}

pub(super) fn check_model_budget(
    before: &PersistentData,
    after: &PersistentData,
    model: &BuiltModel,
) -> Result<(), Error> {
    check(before, after, &[], Some(model))
}

fn check(
    before: &PersistentData,
    after: &PersistentData,
    host: &[Parameter],
    model: Option<&BuiltModel>,
) -> Result<(), Error> {
    if !after
        .steps()
        .iter()
        .any(|s| !s.suppressed && matches!(s.operation, ModelingOperation::Pattern(_)))
    {
        return Ok(());
    }
    let next = Budget::of(after, host, true)?;
    // Only the aggregate limit needs a second profile count.
    let over = next.copies > MAX_COPIES;
    let old = Budget::of(before, host, over)?;
    if over && next.copies > old.copies {
        return Err(Error::TooLarge);
    }
    let mut last = None;
    let mut largest = 0;
    let mut reactivated = false;
    for step in after.steps() {
        let Some(demand) = next.patterns.get(&step.id) else {
            continue;
        };
        let prior = old.patterns.get(&step.id);
        let grows = prior.is_none_or(|p| demand.grows_from(p));
        if (demand.excessive() || over)
            && (grows
                || (demand.invalid_extent != InvalidExtent::default()
                    && prior.is_some_and(|p| demand.invalid_extent != p.invalid_extent)))
        {
            return Err(Error::TooLarge);
        }
        // Creation checks the current model in the planner. A placement
        // can have a much larger source, so check its own prefix as well.
        if grows
            && (model.is_none()
                || prior.is_some()
                || before.steps().iter().any(|s| s.id == step.id))
        {
            largest = largest.max(demand.instances);
            last = Some(step.id);
            reactivated |= prior.is_none_or(|p| !p.ready);
        }
    }
    let Some(last) = last else { return Ok(()) };
    if let Some(model) = model {
        check_names(model, largest)?;
        if !reactivated && whole(model).is_ok() {
            return Ok(());
        }
    }
    check_prefixes(after, host, &next, last)
}

const fn whole(model: &BuiltModel) -> Result<(), Error> {
    if !model.errors.is_empty()
        || !model.lost_picks.is_empty()
        || !model.occurrences.is_empty()
        || model.preview.is_some()
        || model.unpreviewed_bodies.is_some()
    {
        return Err(Error::Failed);
    }
    Ok(())
}

/// Check the build immediately after appending the pattern, before any
/// subsequent step can consume the copies. The count includes the original.
///
/// # Errors
/// Rejects incomplete builds, partial results and copies that did nothing.
pub fn check_result(model: &BuiltModel, id: Uuid, count: u32) -> Result<(), Error> {
    whole(model)?;
    if id.is_nil() || !(2..=wire::MAX_PATTERN_COUNT).contains(&count) {
        return Err(Error::Invalid);
    }
    if model.bodies.is_empty() || model.shape.is_null() || !model.shape.is_valid() {
        return Err(Error::Failed);
    }
    let incomplete = || {
        problem(untranslated(
            "Some copies made no change or did not fit. Check the pattern source and positions.",
        ))
    };
    if model.warnings.iter().any(|w| w.step == id) || model.notes.iter().any(|n| n.step == id) {
        return Err(incomplete());
    }
    // A copy swallowed by existing material need not raise a warning.
    let mut missing: BTreeSet<_> = (1..count).collect();
    for face in model.shape.faces() {
        let Some(name) = model
            .names
            .name_of(&Shape::from_face(&face))
            .map(TopoName::whole)
        else {
            continue;
        };
        if name.step != id {
            continue;
        }
        if let NameTag::PatternInstance { index } = name.tag {
            if !(1..count).contains(&index) {
                return Err(incomplete());
            }
            missing.remove(&index);
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(incomplete())
    }
}

fn source(
    part: &PersistentData,
    model: &BuiltModel,
    choice: wire::PatternSource,
    target: &Target,
) -> Result<PatternSource, Error> {
    match choice {
        wire::PatternSource::Body => Ok(PatternSource::Bodies {
            bodies: vec![solids::body(part, model, target)?],
            new_body: true,
        }),
        wire::PatternSource::Feature => {
            let s = step(part, id(target)?)?;
            if !matches!(
                s.operation,
                ModelingOperation::Extrude(_) | ModelingOperation::Hole(_)
            ) {
                return Err(Error::Invalid);
            }
            // A Design row supplies a face of the step. A consumed step
            // remains in the history but can no longer supply that pick.
            if s.suppressed || model.face_of_step(s.id).is_none() {
                return Err(Error::Stale);
            }
            if model.warnings.iter().any(|w| w.step == s.id) {
                return Err(Error::Failed);
            }
            Ok(PatternSource::Features(vec![s.id]))
        }
    }
}

const fn axis(direction: wire::Axis) -> Axis {
    Axis::world(match direction {
        wire::Axis::X => WorldAxis::X,
        wire::Axis::Y => WorldAxis::Y,
        wire::Axis::Z => WorldAxis::Z,
    })
}

pub(super) fn create(
    part: &PersistentData,
    model: &BuiltModel,
    edit: &Edit,
    seed: Uuid,
) -> Result<Vec<Tx>, Error> {
    whole(model)?;
    check_names(
        model,
        u64::from(edit.pattern_count().ok_or(Error::Invalid)?),
    )?;
    let pick = |choice, target| source(part, model, choice, target);
    let (name, pattern) = match edit {
        Edit::LinearPattern {
            name,
            source,
            step,
            axis: direction,
            count,
            spacing_mm,
        } => (
            name,
            Pattern::Linear {
                source: pick(*source, step)?,
                direction: axis(*direction),
                count: *count,
                spacing: *spacing_mm,
                second: None,
            },
        ),
        Edit::CircularPattern {
            name,
            source,
            step,
            axis: around,
            count,
            angle_deg,
        } => (
            name,
            Pattern::Circular {
                source: pick(*source, step)?,
                axis: axis(*around),
                count: *count,
                angle: angle_deg.to_radians(),
            },
        ),
        Edit::Mirror {
            name,
            source,
            step,
            plane,
        } => (
            name,
            Pattern::Mirror {
                source: pick(*source, step)?,
                plane: crate::sketch_edit::base(*plane),
            },
        ),
        _ => return Err(Error::Invalid),
    };
    create_feature(part, seed, name, ModelingOperation::Pattern(pattern))
}
