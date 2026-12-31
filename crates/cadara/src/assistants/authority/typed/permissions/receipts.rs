//! A numeric pattern edit and a single parameter override both replace
//! larger objects in the log. Check each replacement against its immediate
//! predecessor, including earlier transactions in the same batch.
use super::{explosions, Assembly as A, AssemblyModule, Change, ModelingModule, Part, ProjectView};
use assembly_module::assembly::{Assembly, Instance, InstanceChange};
use modeling_module::{
    expression::ParameterOverrides,
    number::{Input, Number},
    operation::{pattern::PatternChange, ModelingChange, ModelingOperation},
    persistent_data::{PersistentData, Step},
};
use module::DataSection;
use project::{BranchId, DataId, LogEntry, Project};
use std::collections::BTreeMap;
use uuid::Uuid;

const fn pattern_edit(tx: &Part) -> Option<(Uuid, &PatternChange)> {
    match tx {
        Part::Edit {
            step_id,
            change: ModelingChange::Pattern(change),
        } => Some((*step_id, change)),
        _ => None,
    }
}

const fn override_edit(tx: &A) -> Option<(Uuid, &ParameterOverrides)> {
    match tx {
        A::EditInstance {
            id,
            change: InstanceChange::SetOverrides(next),
        } => Some((*id, next)),
        _ => None,
    }
}

const fn pattern_expression(tx: &Part) -> Option<(Uuid, Number)> {
    match tx {
        Part::SetExpression {
            step_id,
            input:
                Input::Number(
                    field @ (Number::Count
                    | Number::Spacing
                    | Number::SecondCount
                    | Number::SecondSpacing
                    | Number::Angle),
                ),
            ..
        } => Some((*step_id, *field)),
        _ => None,
    }
}

// The numeric planner writes the evaluated fallback first, omitting that
// write only when the stored number is already the requested value.
fn apply_expression(part: &mut PersistentData, id: Uuid, field: Number, tx: &Part) -> Option<()> {
    let Part::SetExpression {
        expression,
        settled: None,
        ..
    } = tx
    else {
        return None;
    };
    let mut matching = part.steps().iter().filter(|s| s.id == id);
    let (Some(step), None) = (matching.next(), matching.next()) else {
        return None;
    };
    if id.is_nil()
        || step.suppressed
        || expression
            .as_ref()
            .is_some_and(|e| e.units != modeling_module::expression::Units::default())
    {
        return None;
    }
    let value = field.get(&step.operation)?;
    part.apply(tx.clone());
    let resolved = part
        .resolve(part.steps().iter().find(|s| s.id == id)?, &[])
        .ok()?;
    let actual = field.get(&resolved.operation)?;
    (value.is_finite()
        && actual.is_finite()
        && (actual - value).abs() <= 1e-9 * value.abs().max(1.))
    .then_some(())
}

fn one_number(step: &Step, PatternChange::Set(pattern): &PatternChange) -> Option<Number> {
    if step.id.is_nil()
        || step.suppressed
        || !matches!(step.operation, ModelingOperation::Pattern(_))
    {
        return None;
    }
    let mut previous = step.operation.clone();
    let mut proposed = ModelingOperation::Pattern(pattern.clone());
    let field = Number::of(&previous).into_iter().find(|field| {
        field.get(&previous).map(f64::to_bits) != field.get(&proposed).map(f64::to_bits)
    })?;
    if !field.get(&proposed).is_some_and(|value| {
        value.is_finite()
            && field.refusal(&previous, value).is_none()
            && field.unit().size_refusal(value).is_none()
    }) {
        return None;
    }
    // Mask just this field on both sides. Rewriting a stored angle with
    // its value in degrees could otherwise lose a bit on the round trip.
    field.set(&mut previous, 2.);
    field.set(&mut proposed, 2.);
    (previous == proposed).then_some(field)
}

fn pattern_update(
    part: &PersistentData,
    tx: &Part,
    id: Uuid,
    edit: &PatternChange,
    following: Option<&Part>,
) -> Option<(PersistentData, bool)> {
    let mut matching = part.steps().iter().filter(|s| s.id == id);
    let (Some(step), None) = (matching.next(), matching.next()) else {
        return None;
    };
    let field = one_number(step, edit)?;
    let target = Input::Number(field);
    // Replacing a formula writes the numeric fallback first and the new
    // expression (or its explicit removal) immediately after it.
    let suffix = following.filter(|tx| pattern_expression(tx) == Some((id, field)));
    if step.formula(&target).is_some() && suffix.is_none() {
        return None;
    }
    let mut next = part.clone();
    next.apply(tx.clone());
    if let Some(set) = suffix {
        apply_expression(&mut next, id, field, set)?;
    }
    Some((next, suffix.is_some()))
}

// A formula can agree with the source fallback and still grow a placed
// pattern. Check the tables as they stood here, including resets earlier
// in this batch. Part edits only address primary data, never an inline Part.
fn pattern_budget(
    view: &ProjectView,
    assemblies: &BTreeMap<DataId, Assembly>,
    source: DataId,
    before: &PersistentData,
    after: &PersistentData,
) -> Option<()> {
    design_tools::part_edit::check_budget(before, after).ok()?;
    for data in view.open_data_by_type::<AssemblyModule>() {
        let current = assemblies.get(&data.id).unwrap_or(data.persistent);
        for item in current.instances() {
            if item.source == source && !item.overrides.is_empty() {
                design_tools::part_edit::check_budget(
                    &before.overridden(&item.overrides),
                    &after.overridden(&item.overrides),
                )
                .ok()?;
            }
        }
    }
    Some(())
}

fn one_override(
    view: &ProjectView,
    part: &PersistentData,
    item: &Instance,
    next: &ParameterOverrides,
) -> bool {
    let old = &item.overrides;
    let mut changed = next
        .iter()
        .filter_map(|(id, value)| (old.get(id) != Some(value)).then_some(id))
        .chain(old.keys().filter(|id| !next.contains_key(id)));
    let (Some(&id), None) = (changed.next(), changed.next()) else {
        return false;
    };
    let mut matching = part.parameters().iter().filter(|p| p.id == id);
    let (Some(source), None) = (matching.next(), matching.next()) else {
        return false;
    };
    let outer = model_cache::outer_parameters(view, item.source);
    !item.id.is_nil()
        && super::assembly::override_effect(part, &part.overridden(old), &outer, source, next)
}

fn replacements(view: &ProjectView, changes: &[Change]) -> Option<()> {
    let primary = |data| {
        view.owner_of(data)
            .and_then(|owner| view.open_document(owner))
            .is_some_and(|doc| doc.primary() == data)
    };
    let mut parts = BTreeMap::<DataId, PersistentData>::new();
    let mut assemblies = BTreeMap::<DataId, Assembly>::new();
    let mut remaining = desktop_mcp::policy::MAX_OPERATIONS;
    let mut changes = changes.iter().peekable();
    while let Some(change) = changes.next() {
        if let Some((data, tx)) = change.transaction::<ModelingModule>() {
            let initial = view.open_data_by_id::<ModelingModule>(data)?.persistent;
            let part = parts.entry(data).or_insert_with(|| initial.clone());
            if let Some((step, edit)) = pattern_edit(tx) {
                remaining = remaining.checked_sub(1)?;
                if !primary(data) {
                    return None;
                }
                let following = changes
                    .peek()
                    .and_then(|c| c.transaction::<ModelingModule>())
                    .and_then(|(target, tx)| (target == data).then_some(tx));
                let (next, paired) = pattern_update(part, tx, step, edit, following)?;
                if paired {
                    changes.next();
                }
                pattern_budget(view, &assemblies, data, part, &next)?;
                *part = next;
            } else if let Some((id, field)) = pattern_expression(tx).filter(|(id, field)| {
                // Only Angle is shared with other kinds of feature. A count
                // or spacing on a missing or unrelated step must fail closed.
                *field != Number::Angle
                    || part.steps().iter().any(|step| {
                        step.id == *id && matches!(step.operation, ModelingOperation::Pattern(_))
                    })
            }) {
                remaining = remaining.checked_sub(1)?;
                if !primary(data) {
                    return None;
                }
                let mut next = part.clone();
                apply_expression(&mut next, id, field, tx)?;
                pattern_budget(view, &assemblies, data, part, &next)?;
                *part = next;
            } else {
                part.apply(tx.clone());
            }
        } else if let Some((data, tx)) = change.transaction::<AssemblyModule>() {
            let initial = view.open_data_by_id::<AssemblyModule>(data)?.persistent;
            let assembly = assemblies.entry(data).or_insert_with(|| initial.clone());
            if let Some((instance, next)) = override_edit(tx) {
                remaining = remaining.checked_sub(1)?;
                if !primary(data) {
                    return None;
                }
                let item = assembly.instance(instance)?;
                let original = view
                    .open_data_by_id::<ModelingModule>(item.source)?
                    .persistent;
                let part = parts.get(&item.source).unwrap_or(original);
                if !one_override(view, part, item, next) {
                    return None;
                }
            }
            assembly.apply(tx.clone());
        }
    }
    Some(())
}

pub(in super::super::super) fn allowed_steps(
    project: &Project,
    branch: BranchId,
    entry: &LogEntry,
    changes: &[Change],
) -> bool {
    if !explosions::allowed_steps(project, branch, entry, changes) {
        return false;
    }
    if !changes.iter().any(|c| {
        c.transaction::<ModelingModule>()
            .is_some_and(|(_, tx)| pattern_edit(tx).is_some() || pattern_expression(tx).is_some())
            || c.transaction::<AssemblyModule>()
                .is_some_and(|(_, tx)| override_edit(tx).is_some())
    }) {
        return true;
    }
    let Some(heads) = entry.seen() else {
        return false;
    };
    project
        .view_at_history(&modules::registry(), branch, heads, project.user())
        .is_ok_and(|view| replacements(&view, changes).is_some())
}
