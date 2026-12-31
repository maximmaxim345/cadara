//! Reconstruct derived body identities and solver writes on the same intermediate
//! model. A step ID alone does not identify a piece or a sketch correction.
#[path = "steps.rs"]
mod steps;
use super::super::PlacedSource;
use super::{
    AssemblyModule, Change, Error, GeometryKey, ModelCache, ModelingModule, Operation, Part,
    PartEdit, ProjectView, Uuid,
};
use design_tools::{
    assembly_edit::{check_inline_budget, inline_part},
    part_edit::{needs_check, needs_placement_check},
};
use desktop_mcp::policy::{
    part_edit::{
        moves, Mode, SweepProfile, MAX_COMBINED, MAX_PATTERN_COUNT, MAX_PICKS, MAX_SOLID_INPUTS,
    },
    sketch_edit::{Target, MAX_TEXT_BYTES},
    valid_distance_mm,
};
use modeling_module::{
    expression::ParameterOverrides,
    number::Number,
    operation::{
        extrude::{ExtrudeExtent, ExtrudeMode, RegionSelection},
        pattern::{Axis, AxisRef, Pattern, PatternSource},
        revolve::RevolveExtent,
        scale::ScaleCenter,
        sketch::{SketchChange as S, SketchEntity},
        sweep::{Sweep, SweepOrientation},
        ModelingChange, ModelingOperation as Feature,
    },
    persistent_data::{Create, PersistentData},
    tool::datum,
};
use module::DataSection;
use project::DataId;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(in super::super) fn needs_budget(part: &PersistentData) -> bool {
    part.steps().iter().any(|s| !s.suppressed && needs_check(s))
}

// Evaluate the actual proposed writes before rebuilding. A parameter or a
// sketch edit can multiply the regions swept or copied by a placement even
// if the unmodified Part remains within bounds.
pub(super) fn check_budget(
    view: &ProjectView,
    primary: DataId,
    group: &[Change],
) -> Result<(), Error> {
    let before = view
        .open_data_by_id::<ModelingModule>(primary)
        .ok_or(Error::Denied)?
        .persistent;
    let introduces = |tx: &Part| match tx {
        Part::Create(c) => needs_placement_check(&c.operation),
        Part::Edit {
            change: ModelingChange::Sketch(S::AddEntity { entity, .. }),
            ..
        } => matches!(entity, SketchEntity::Spline { .. }),
        _ => false,
    };
    if !before.steps().iter().any(needs_check)
        && !group
            .iter()
            .filter_map(Change::transaction::<ModelingModule>)
            .any(|(_, tx)| introduces(tx))
    {
        return Ok(());
    }
    let mut after = before.clone();
    for change in group {
        let (_, tx) = change
            .transaction::<ModelingModule>()
            .ok_or(Error::Denied)?;
        after.apply(tx.clone());
    }
    design_tools::part_edit::check_placed_budget(view, primary, before, &after)?;
    Ok(())
}

// Undo can combine a source parameter from the old state with an override
// entered later, or an old override with a later source value. Neither state
// alone tells us how many copies this particular placement would need.
fn check_restored_placement(
    (before, current, restored): (&ProjectView, &ProjectView, &ProjectView),
    item: PlacedSource,
    previous: &ParameterOverrides,
    values: &ParameterOverrides,
    checked: &mut BTreeSet<(DataId, Option<Uuid>, Option<Uuid>)>,
) -> Result<(), Error> {
    let source = item.source;
    let Some(next) = restored.open_data_by_id::<ModelingModule>(source) else {
        return Ok(());
    };
    let next = next.persistent;
    if !needs_budget(next) {
        return Ok(());
    }
    let live = current
        .open_data_by_id::<ModelingModule>(source)
        .ok_or(Error::Stale)?
        .persistent;
    if previous == values && (values.is_empty() || live == next) {
        return Ok(());
    }
    let host = model_cache::outer_parameters(restored, source);
    // An exact restoration may bring back a large desktop pattern that was
    // already present. A newly combined set of parameters has to fit.
    if before
        .open_data_by_id::<ModelingModule>(source)
        .is_some_and(|p| p.persistent == next)
        && item.overrides(before) == Some(values)
        && model_cache::outer_parameters(before, source) == host
    {
        return Ok(());
    }
    let key = (
        source,
        model_cache::override_id(current, source, previous),
        model_cache::override_id(restored, source, values),
    );
    if checked.insert(key) {
        design_tools::part_edit::check_budget_with_host(
            &live.overridden(previous),
            &next.overridden(values),
            &host,
        )?;
    }
    Ok(())
}

pub(in super::super) fn check_restored_budget(
    before: &ProjectView,
    current: &ProjectView,
    restored: &ProjectView,
    pending: &[(PlacedSource, ParameterOverrides)],
) -> Result<(), Error> {
    // Undo or Redo can restore an override or its entire placement.
    // Compare each reachable table on the same source before and after
    // compensation, once per distinct effective pair.
    let views = (before, current, restored);
    let mut checked = BTreeSet::new();
    for (item, values) in pending {
        check_restored_placement(views, *item, values, values, &mut checked)?;
    }
    let empty = ParameterOverrides::default();
    for data in restored.outdated_since(current) {
        if let Some(part) = restored.open_data_by_id::<ModelingModule>(data) {
            // A later dependent can be new since the original batch. Its
            // own parameter table is unchanged by undoing the source.
            if current
                .open_data_by_id::<ModelingModule>(data)
                .is_some_and(|p| p.persistent == part.persistent)
            {
                continue;
            }
            let original = before
                .open_data_by_id::<ModelingModule>(data)
                .ok_or(Error::Stale)?;
            if original.persistent != part.persistent {
                design_tools::part_edit::check_budget_with_host(
                    original.persistent,
                    part.persistent,
                    &model_cache::outer_parameters(restored, data),
                )?;
            }
        } else if let Some(assembly) = restored.open_data_by_id::<AssemblyModule>(data) {
            let live = current.open_data_by_id::<AssemblyModule>(data);
            let live = live.ok_or(Error::Stale)?.persistent;
            if live.parameters() != assembly.persistent.parameters() {
                check_inline_budget(live, assembly.persistent, |part| {
                    let [old, _] = inline_part(current, part, &[])?;
                    let [new, _] = inline_part(restored, part, &[])?;
                    Some([old, new])
                })?;
            }
            for item in assembly.persistent.instances() {
                let placed = PlacedSource {
                    assembly: data,
                    instance: item.id,
                    source: item.source,
                };
                check_restored_placement(
                    views,
                    placed,
                    placed.overrides(current).unwrap_or(&empty),
                    &item.overrides,
                    &mut checked,
                )?;
            }
        }
    }
    Ok(())
}

const fn world(axis: &Axis) -> bool {
    matches!(axis.reference, AxisRef::World(_)) && !axis.flip && !axis.oriented
}

fn pattern(c: &Create, pattern: &Pattern) -> bool {
    let id = c.id;
    let source = match pattern.source() {
        PatternSource::Bodies {
            bodies,
            new_body: true,
        } if bodies.len() == 1 => bodies[0].step,
        PatternSource::Features(steps) if steps.len() == 1 => steps[0],
        _ => return false,
    };
    if source.is_nil() || source == id {
        return false;
    }
    match pattern {
        Pattern::Mirror { plane, .. } => steps::plane(c, Some(plane)),
        Pattern::Linear {
            direction,
            count,
            spacing,
            second,
            ..
        } => {
            second.is_none()
                && world(direction)
                && (2..=MAX_PATTERN_COUNT).contains(count)
                && valid_distance_mm(*spacing)
                && valid_distance_mm(*spacing * f64::from(*count - 1))
        }
        Pattern::Circular {
            axis, count, angle, ..
        } => {
            // A new picked axis starts without Flip.
            *axis == Axis::picked(axis.reference.clone())
                && steps::axis(c, Some(axis))
                && (2..=MAX_PATTERN_COUNT).contains(count)
                && (0.001_f64.to_radians()..=std::f64::consts::TAU).contains(angle)
        }
    }
}

fn distinct(step: Uuid, mut inputs: impl Iterator<Item = Uuid>) -> bool {
    let mut ids = BTreeSet::from([step, Uuid::nil()]);
    inputs.all(|id| ids.insert(id))
}

fn sweep(c: &Create, sweep: &Sweep) -> bool {
    if sweep.path.len() > MAX_SOLID_INPUTS || c.name.len() > MAX_TEXT_BYTES {
        return false;
    }
    let profile = match sweep.round {
        Some(round) if sweep.profile_sketch.is_nil() => SweepProfile::Round {
            diameter_mm: round.diameter,
            wall_mm: round.wall,
        },
        Some(_) => return false,
        None => SweepProfile::Sketch {
            sketch: Target::Id(sweep.profile_sketch),
        },
    };
    let command = PartEdit::Sweep {
        name: c.name.clone(),
        mode: match sweep.mode {
            ExtrudeMode::Add => Mode::Add,
            ExtrudeMode::Subtract => Mode::Subtract,
            ExtrudeMode::NewBody => Mode::NewBody,
        },
        path_sketch: Target::Id(sweep.path_sketch),
        path: sweep.path.iter().copied().map(Target::Id).collect(),
        profile,
    };
    command.valid()
        && !sweep.chain
        && sweep.start_on_profile
        && sweep.orientation == SweepOrientation::Perpendicular
        && sweep.twist.to_bits() == 0
        && sweep.taper.to_bits() == 0
        && sweep.guide.is_none()
        && sweep.part.is_none()
        && sweep.along.is_empty()
        && matches!(sweep.regions, RegionSelection::All)
        && !sweep.path.contains(&c.id)
        && sweep.path_sketch != c.id
        && sweep.profile_sketch != c.id
}

fn named(c: &Create) -> bool {
    c.name.len() <= MAX_TEXT_BYTES
        && !c.name.trim().is_empty()
        && !c.name.chars().any(char::is_control)
        && desktop_mcp::policy::text(&c.name) == c.name
}

// Region references are checked against the sketch as it stood at this
// point in History by permissions::profiles, after earlier writes replay.
fn profile(c: &Create) -> bool {
    if !named(c) {
        return false;
    }
    let source = |sketch: Uuid, regions: &RegionSelection| {
        !sketch.is_nil()
            && sketch != c.id
            && match regions {
                RegionSelection::All => true,
                RegionSelection::Regions(picks) => (1..=MAX_PICKS).contains(&picks.len()),
            }
    };
    let turn = |angle: f64| (0.001_f64.to_radians()..=std::f64::consts::TAU).contains(&angle.abs());
    match &c.operation {
        Feature::Extrude(e) => {
            source(e.sketch_id, &e.regions)
                && e.picked_mode.is_some()
                && e.owns_faces == (e.mode() == ExtrudeMode::NewBody)
                && e.faces.is_empty()
                && e.faces_oriented
                && e.ends_on_plane
                && match &e.extent {
                    ExtrudeExtent::Blind { depth } => {
                        valid_distance_mm(depth.abs())
                            && Number::Taper.accepts(e.taper.to_degrees())
                    }
                    ExtrudeExtent::Symmetric { depth } => {
                        valid_distance_mm(*depth) && e.taper == 0.
                    }
                    ExtrudeExtent::ThroughAll
                    | ExtrudeExtent::UpToNext
                    | ExtrudeExtent::UpToNextBackward
                    | ExtrudeExtent::UpToFace(_) => e.taper == 0.,
                    ExtrudeExtent::UpToDatum(step) => e.taper == 0. && steps::other(c, *step),
                    ExtrudeExtent::TwoSides { .. } => false,
                }
        }
        Feature::Revolve(r) => {
            source(r.sketch_id, &r.regions)
                && steps::axis(c, r.axis.as_ref())
                && r.axis
                    .as_ref()
                    .is_some_and(|axis| *axis == Axis::picked(axis.reference.clone()))
                && r.owns_faces == (r.mode == ExtrudeMode::NewBody)
                && match r.extent {
                    RevolveExtent::OneSide | RevolveExtent::Symmetric => true,
                    RevolveExtent::TwoSides { second_angle } => turn(second_angle),
                }
                && turn(r.angle)
        }
        _ => false,
    }
}

// History holds transactions without the original request. Recognize only the
// subset of these features that an assistant can append.
pub(super) fn solid(c: &Create) -> bool {
    if c.id.is_nil()
        || !c.joins_touching
        || c.before.is_some()
        || c.folder.is_some()
        || c.part_number == Some(0)
        || c.part_number.is_some()
            != matches!(
                c.operation,
                Feature::Extrude(_)
                    | Feature::Revolve(_)
                    | Feature::Loft(_)
                    | Feature::Pattern(_)
                    | Feature::Sweep(_)
                    | Feature::Thicken(_)
                    | Feature::Split(_)
                    | Feature::Coil(_)
                    | Feature::Gear(_)
                    | Feature::Lid(_)
                    | Feature::ContourFlange(_)
            )
    {
        return false;
    }
    match &c.operation {
        Feature::Extrude(_) | Feature::Revolve(_) => profile(c),
        Feature::Pattern(p) => pattern(c, p),
        Feature::Sweep(s) => sweep(c, s),
        Feature::Loft(l) => {
            (2..=MAX_SOLID_INPUTS).contains(&l.sections.len())
                && distinct(c.id, l.sections.iter().copied())
                && l.owns_faces == (l.mode == ExtrudeMode::NewBody)
                && l.points.is_empty()
                && l.centerline.curves.is_empty()
                && !l.closed
                && l.start.is_free()
                && l.end.is_free()
                && l.makes_planes
                && l.follows_turns
        }
        Feature::Combine(b) => {
            // A tool step names one body, or all copies of a pattern.
            let steps: BTreeSet<_> = b.tools.iter().map(|id| id.step).collect();
            let mut tools = b.tools.iter().enumerate();
            b.target
                .as_ref()
                .is_some_and(|target| !b.tools.contains(target))
                && (1..=MAX_SOLID_INPUTS).contains(&steps.len())
                && b.tools.len() <= MAX_COMBINED
                && tools.all(|(index, tool)| !b.tools[..index].contains(tool))
                && distinct(c.id, steps.into_iter())
                && b.target
                    .as_ref()
                    .is_some_and(|t| t.step != c.id && !t.step.is_nil())
                && b.gap.to_bits() == 0
        }
        Feature::Move(m) => {
            m.body
                .as_ref()
                .is_some_and(|id| !id.step.is_nil() && id.step != c.id)
                && m.align.is_none()
                // The exact pivot is derived from the selected body's bounds
                // by the plan below. History has no model for that step.
                && m.pivot.iter().all(|n| n.is_finite())
                && moves(&m.placement.translation, &m.placement.rotation_deg)
        }
        Feature::Scale(s) => {
            (1..=MAX_SOLID_INPUTS).contains(&s.bodies.len())
                && distinct(c.id, s.bodies.iter().map(|id| id.step))
                && matches!(s.center, ScaleCenter::Bodies | ScaleCenter::Origin)
                && (0.001..=1000.).contains(&s.factor)
                && s.factor.to_bits() != 1f64.to_bits()
        }
        Feature::Datum(d) => datum::missing(d).is_none(),
        _ => steps::added(c),
    }
}

/// Beyond the declared writes: that these are the values, picks and solved
/// positions the planner gets from the same model, in the same order.
pub(super) fn matches(
    view: &ProjectView,
    cache: &ModelCache,
    primary: DataId,
    op: &Operation,
    seed: Uuid,
    group: &[Change],
    keys: &BTreeMap<Uuid, GeometryKey>,
) -> bool {
    let Some(part) = view.open_data_by_id::<ModelingModule>(primary) else {
        return false;
    };
    let view = Arc::new(view.clone());
    let expected = match op {
        // Recreate even the omitted selection. No other command may turn
        // All into a subset or substitute a different valid pick or probe.
        // Even editing a single number of a pattern writes back its entire
        // definition, including the source, axis and optional second row.
        Operation::PartEdit { document, edit, .. } => {
            design_tools::part_edit::plan_in(&view, cache, *document, edit, seed, keys)
        }
        Operation::SketchEdit { document, edit, .. } if !edit.selections().is_empty() => {
            design_tools::sketch_edit::plan_selected(&view, cache, *document, edit, seed, keys)
        }
        Operation::SketchEdit { edit, .. } => {
            let Ok(model) = cache.built(&view, primary) else {
                return false;
            };
            design_tools::sketch_edit::plan(part.persistent, &model, edit, seed)
        }
        _ => return false,
    };
    expected.is_ok_and(|(writes, id, _)| {
        super::super::aliases::output_id(op, seed) == Some(id)
            && group
                .iter()
                .map(Change::transaction::<ModelingModule>)
                .eq(writes.iter().map(|tx| Some((primary, tx))))
    })
}
