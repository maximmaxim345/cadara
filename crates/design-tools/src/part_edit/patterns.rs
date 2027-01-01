//! Copy a whole body or the material changed by one earlier feature.
use super::{
    create_feature, dialog::New, id, problem, profiles, solids, step, whole, whole_part, wire,
    BuiltModel, Edit, Error, ModelingOperation, PersistentData, Step, Target, Tx,
};
use design_commands::{valid_distance_mm, Limit};
use model_cache::Trials;
use modeling_module::{
    body::BodyId,
    expression::{Parameter, Values},
    inputs::{Halt, ProjectInputs, WalkedStep},
    number::Input,
    operation::pattern::{Pattern, PatternSource, WorldAxis},
    profile::{build_profile, too_busy_for_regions},
    session_data::{Rollback, ShownSession},
    tool::pattern,
    topo::name::{NameTag, TopoName},
};
use occara::shape::Shape;
use project::{Attachment, AttachmentId};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

// The count of one pattern alone cannot bound the work of copying earlier
// patterns, or a feature that drilled many holes at once.
const MAX_COPIES: u64 = 256;
const LONGEST_MM: f64 = 1_000_000.;
const MAX_NAME_BYTES: usize = 16 * 1024 * 1024;
// Bound the timeline scanned by the walk and the number of prefix builds.
const MAX_PREFIX_STEPS: usize = 256;
const MAX_PREFIX_PATTERNS: usize = 32;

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

    /// What an [`Self::excessive`] pattern `step` has too much of.
    fn refusal(&self, step: Option<Uuid>) -> Error {
        let most = u64::from(wire::MAX_PATTERN_COUNT);
        if self.instances > most {
            let what = untranslated("Copies in one pattern, the original included");
            return Limit::new(what, most, self.instances).at(step).into();
        }
        let rows = [self.invalid_extent.first, self.invalid_extent.second];
        let span = |(count, spacing): (u32, f64)| spacing * f64::from(count.saturating_sub(1));
        let longest = rows.into_iter().flatten().map(span).fold(0., f64::max);
        if longest > LONGEST_MM {
            let what = untranslated("Millimeters from the first to the last copy of a pattern");
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a whole number of millimeters above the limit"
            )]
            let [most, needs] = [LONGEST_MM, longest.ceil()].map(|mm| mm as u64);
            return Limit::new(what, most, needs).at(step).into();
        }
        problem(untranslated(
            "Patterns need a spacing of 0.001 mm or more and an angle from 0.001 to 360 degrees.",
        ))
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
            if !step.suppressed {
                let id = match &step.operation {
                    ModelingOperation::Extrude(e) if e.faces.is_empty() => e.sketch_id,
                    ModelingOperation::Revolve(r) => r.sketch_id,
                    ModelingOperation::Sweep(s) if s.round.is_none() => s.profile_sketch,
                    _ => continue,
                };
                // A missing sketch cannot establish a safe upper bound.
                sketches.insert(id, MAX_COPIES + 1);
            }
        }
        visited = end;
    }
    sketches
}

fn region_count(
    part: &PersistentData,
    step: &Step,
    host: &[Parameter],
    remaining: &mut usize,
) -> Option<u64> {
    let placed = profiles::resolved(part, step, host, remaining).ok()?;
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
        let mut remaining = profiles::MAX_PROFILE_WORK;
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
                ModelingOperation::Revolve(r) => profiles.get(&r.sketch_id).copied().unwrap_or(1),
                ModelingOperation::Sweep(sweep) if sweep.round.is_none() => {
                    profiles.get(&sweep.profile_sketch).copied().unwrap_or(1)
                }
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

/// The size of the names on the faces, edges and vertices of `model`, and of those on what one
/// copy by `pattern` repeats.
fn name_bytes(part: &PersistentData, model: &BuiltModel, pattern: &Pattern) -> (usize, usize) {
    let bytes = |name: &TopoName| size_of::<TopoName>().saturating_add(name.heap_size());
    let all = |used: &dyn Fn(&TopoName, &Shape) -> bool| {
        model.names.named().fold(0_usize, |sum, (name, live)| {
            let count = live.iter().filter(|live| used(name, &live.shape)).count();
            sum.saturating_add(bytes(name).saturating_mul(count))
        })
    };
    let total = all(&|_, _| true);
    let copied = match pattern.source() {
        PatternSource::Bodies { bodies, .. } => {
            let mut held = BTreeSet::new();
            for id in bodies {
                // Without the body to count, it could be the whole model.
                let Some(body) = model.bodies.iter().find(|body| body.id == *id) else {
                    return (total, total);
                };
                let shape = &body.shape;
                held.extend(shape.faces().map(|f| Shape::from_face(&f).identity_hash()));
                held.extend(shape.edges().map(|e| Shape::from_edge(&e).identity_hash()));
                held.extend(
                    shape
                        .vertices()
                        .map(|v| Shape::from_vertex(&v).identity_hash()),
                );
            }
            all(&|_, shape| held.contains(&shape.identity_hash()))
        }
        PatternSource::Features(sources) => {
            // A copy repeats what changed from the first to the last source.
            let places = part.steps().iter().enumerate();
            let used = places.clone().filter(|(_, s)| sources.contains(&s.id));
            let (Some(first), Some(last)) = (used.clone().next(), used.clone().next_back()) else {
                return (total, total);
            };
            let steps: BTreeSet<Uuid> = places
                .skip(first.0)
                .take(last.0 - first.0 + 1)
                .map(|(_, s)| s.id)
                .collect();
            // The bottom of a boss lies on the stock and keeps its name.
            let stock = model.names.named().map(|(name, _)| bytes(name)).max();
            all(&|name, _| steps.contains(&name.step)).saturating_add(stock.unwrap_or(0))
        }
    };
    (total, copied)
}

/// Copies keep their source names as parents. Bound the nested data too, including material
/// repeatedly copied and joined back into one body. The model keeps its own names once, and only
/// what `pattern` repeats counts once more for each copy.
fn check_names(
    part: &PersistentData,
    model: &BuiltModel,
    pattern: &Pattern,
    instances: u64,
    shown: Option<Uuid>,
) -> Result<(), Error> {
    let copies = usize::try_from(instances.saturating_sub(1)).unwrap_or(usize::MAX);
    let (kept, repeated) = name_bytes(part, model, pattern);
    let needs = repeated.saturating_mul(copies).saturating_add(kept);
    if needs > MAX_NAME_BYTES {
        let what = untranslated("Bytes of face and edge names after a pattern");
        return Err(Limit::new(what, MAX_NAME_BYTES as u64, needs as u64)
            .at(shown)
            .into());
    }
    Ok(())
}

/// What the checked Part reads: the parameters of the Assembly around it and the files of its project.
struct Host<'a> {
    outer: &'a [Parameter],
    files: &'a dyn ProjectInputs,
}

impl ProjectInputs for Host<'_> {
    fn attachment(&self, id: AttachmentId) -> Option<Arc<Attachment>> {
        self.files.attachment(id)
    }

    fn halted(&self, step: WalkedStep) -> Option<Halt> {
        self.files.halted(step)
    }

    fn outer_parameters(&self, _: &[String]) -> Vec<Parameter> {
        self.outer.to_vec()
    }
}

// Without the matching build of a placement, stop before each pattern up to
// the last growing one. Check each source before the walk may multiply it.
// The trials reuse the leading steps already built or checked.
fn check_prefixes(
    part: &PersistentData,
    inputs: &Host<'_>,
    budget: &Budget,
    last: Uuid,
    known: &dyn Fn(Uuid) -> Option<Uuid>,
) -> Result<(), Error> {
    let steps = part.steps().len();
    if steps > MAX_PREFIX_STEPS {
        let what = untranslated("Steps of a Part whose patterns grow");
        return Err(Limit::new(what, MAX_PREFIX_STEPS as u64, steps as u64).into());
    }
    let trials = Trials::current();
    let mut previous = Rollback::Start;
    let mut remaining = MAX_PREFIX_PATTERNS;
    for step in part.steps().iter().filter(|s| !s.suppressed) {
        if let Some(demand) = budget.patterns.get(&step.id) {
            remaining = remaining.checked_sub(1).ok_or_else(|| {
                let what = untranslated("Patterns in one Part up to the one that grows");
                Limit::over(what, MAX_PREFIX_PATTERNS as u64)
            })?;
            if demand.excessive() {
                return Err(demand.refusal(known(step.id)));
            }
            if !demand.ready {
                return Err(problem(untranslated(
                    "An earlier pattern misses an input. Repair it before this one grows.",
                )));
            }
            let session = ShownSession {
                draft: None,
                rollback: previous,
                hidden_parts: &BTreeSet::new(),
                handle_drag: false,
            };
            let prefix = part.build_shown_cached(session, inputs, &trials.walk());
            whole_part(part, &prefix)?;
            if let ModelingOperation::Pattern(pattern) = &step.operation {
                check_names(part, &prefix, pattern, demand.instances, known(step.id))?;
            }
            if step.id == last {
                return Ok(());
            }
        }
        previous = Rollback::After(step.id);
    }
    Err(Error::Invalid)
}

pub(super) fn check_budget(
    before: &PersistentData,
    after: &PersistentData,
    (host, files): (&[Parameter], &dyn ProjectInputs),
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
    // A step this edit adds has no ID its caller could look up.
    let known = |id: Uuid| before.steps().iter().any(|s| s.id == id).then_some(id);
    let crowded = || {
        let what = untranslated("Copies by all patterns of the Part, each source weighted");
        Error::from(Limit::new(what, MAX_COPIES, next.copies))
    };
    if over && next.copies > old.copies {
        return Err(crowded());
    }
    let mut last = None;
    let mut larger = Vec::new();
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
            return Err(if demand.excessive() {
                demand.refusal(known(step.id))
            } else {
                crowded()
            });
        }
        // Creation checks the current model in the planner. A placement
        // can have a much larger source, so check its own prefix as well.
        if grows
            && (model.is_none()
                || prior.is_some()
                || before.steps().iter().any(|s| s.id == step.id))
        {
            if let ModelingOperation::Pattern(pattern) = &step.operation {
                larger.push((step.id, pattern, demand.instances));
            }
            last = Some(step.id);
            reactivated |= prior.is_none_or(|p| !p.ready);
        }
    }
    let Some(last) = last else { return Ok(()) };
    if let Some(model) = model {
        for (id, pattern, instances) in larger {
            check_names(after, model, pattern, instances, known(id))?;
        }
        if !reactivated && whole(model).is_ok() {
            return Ok(());
        }
    }
    let inputs = Host { outer: host, files };
    check_prefixes(after, &inputs, &next, last, &known)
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
        Err(problem(untranslated(
            "Not every copy can be told apart in the finished Part. It missed the body, changed nothing, or its faces merged into others. Check the positions, or copy the whole body with source body.",
        )))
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
            // The kinds the Features field of the dialog has no row for.
            let refused = match s.operation {
                ModelingOperation::Sketch(_) => Some(untranslated(
                    "step is a sketch, which a pattern of features cannot copy. Give the Extrude, Revolve or other step made from it.",
                )),
                ModelingOperation::Datum(_) => Some(untranslated(
                    "step is a datum, which has no material to copy. Give the step that made the shape, and use the datum as the axis or plane.",
                )),
                ModelingOperation::ReferenceImage(_) => Some(untranslated(
                    "step is a reference image, which has no material to copy. Give the step that made the shape.",
                )),
                _ if s.suppressed => Some(untranslated(
                    "step is suppressed. Turn it on with suppress before copying it.",
                )),
                // A Design row supplies a face of the step. A consumed step
                // remains in the history but can no longer supply that pick.
                _ if model.face_of_step(s.id).is_none() => Some(untranslated(
                    "No face of this step is left in the finished Part, so it cannot be picked. Copy the whole body with source body, or give the step whose faces are left.",
                )),
                _ if model.warnings.iter().any(|w| w.step == s.id) => Some(untranslated(
                    "This step has a warning, so its copies would be incomplete too. Read it with inspect issues and fix it first.",
                )),
                _ => None,
            };
            if let Some(refused) = refused {
                return Err(problem(refused));
            }
            Ok(PatternSource::Features(vec![s.id]))
        }
    }
}

pub(super) const fn axis(direction: wire::Axis) -> WorldAxis {
    match direction {
        wire::Axis::X => WorldAxis::X,
        wire::Axis::Y => WorldAxis::Y,
        wire::Axis::Z => WorldAxis::Z,
    }
}

pub(super) fn create(new: New, edit: &Edit) -> Result<Vec<Tx>, Error> {
    let New {
        part,
        model,
        id: seed,
        ..
    } = new;
    whole_part(part, model)?;
    let pick = |choice, target| source(part, model, choice, target);
    let (name, pattern) = match edit {
        Edit::LinearPattern {
            name,
            source,
            step,
            axis: direction,
            count,
            spacing_mm,
        } => {
            let source = pick(*source, step)?;
            let along = axis(*direction);
            (name, pattern::along(source, along, *count, *spacing_mm))
        }
        Edit::CircularPattern {
            name,
            source,
            step,
            axis: world,
            count,
            angle_deg,
            around,
        } => {
            let source = pick(*source, step)?;
            let angle = angle_deg.to_radians();
            let turned = |axis| pattern::around(source, axis, *count, angle);
            let turned = match (world, around) {
                (Some(world), None) => turned(axis(*world)),
                (None, Some(around)) => {
                    let input = pattern::PatternInput::Axis;
                    let reference = new.axis(around)?;
                    let reference = reference.ok_or_else(|| problem(input.hint()))?;
                    let mut turned = turned(WorldAxis::Z);
                    pattern::take_axis(&mut turned, input, reference, model);
                    turned
                }
                _ => return Err(Error::Invalid),
            };
            (name, turned)
        }
        Edit::Mirror {
            name,
            source,
            step,
            plane,
            across,
        } => {
            let source = pick(*source, step)?;
            let plane = match (plane, across) {
                (Some(plane), None) => Some(crate::sketch_edit::base(*plane)),
                (None, Some(across)) => new.plane(across)?,
                _ => return Err(Error::Invalid),
            };
            let plane = plane.ok_or_else(|| problem(pattern::PatternInput::Plane.hint()))?;
            let mut mirrored = pattern::mirrored(source);
            pattern::take_plane(&mut mirrored, plane);
            (name, mirrored)
        }
        _ => return Err(Error::Invalid),
    };
    check_names(part, model, &pattern, pattern.instances(), None)?;
    create_feature(part, seed, name, ModelingOperation::Pattern(pattern))
}
