//! Numeric pattern and sweep edits and a single parameter override can replace
//! larger objects. Check each against its immediate predecessor, including
//! earlier transactions in the same batch.
use super::{
    explosions, profiles, Assembly as A, AssemblyModule, Change, ModelingModule, Part, ProjectView,
};
use assembly_module::assembly::{Assembly, Instance, InstanceChange};
use assembly_module::pattern::InstancePatternChange;
use assembly_module::tool::parameters::value_inside;
use design_tools::assembly_edit::{check_inline_budget, inline_part};
use modeling_module::{
    expression::{replace_name, Expression, Parameter, ParameterOverrides, Units},
    number::{Input, Number},
    operation::{
        sketch::SketchChange, sweep::SweepChange, ModelingChange, ModelingOperation, Operation,
    },
    parameters::Parameters,
    persistent_data::{PersistentData, Step},
};
use module::DataSection;
use project::{BranchId, DataId, LogEntry, Project};
use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use texts::untranslated;
use uuid::Uuid;

/// How many writes of a batch History checks at most.
const MOST_CHECKS: usize = desktop_mcp::policy::MAX_OPERATIONS;

const fn numeric_edit(tx: &Part) -> Option<(Uuid, &ModelingChange)> {
    match tx {
        Part::Edit {
            step_id,
            change: change @ (ModelingChange::Pattern(_) | ModelingChange::Sweep(_)),
        } => Some((*step_id, change)),
        _ => None,
    }
}

/// The table a change of the parameters of `item` leaves. One that names a parameter it does not
/// change is no write of a planner.
pub(in super::super) fn next_overrides(
    item: &Instance,
    change: &InstanceChange,
) -> Option<ParameterOverrides> {
    let next = change.overrides(item.overrides.clone())?;
    if let InstanceChange::ChangeOverrides(changed) = change {
        let idle = |(id, value): (&Uuid, &Option<_>)| item.overrides.get(id) == value.as_ref();
        if changed.iter().any(idle) {
            return None;
        }
    }
    Some(next)
}

/// The placement whose parameters `tx` changes, with the change.
const fn override_edit(tx: &A) -> Option<(Uuid, &InstanceChange)> {
    match tx {
        A::EditInstance {
            id,
            change: change @ (InstanceChange::SetOverrides(_) | InstanceChange::ChangeOverrides(_)),
        } => Some((*id, change)),
        _ => None,
    }
}

const fn number_expression(tx: &Part) -> Option<(Uuid, Number)> {
    match tx {
        Part::SetExpression {
            step_id,
            input: Input::Number(field),
            ..
        } => Some((*step_id, *field)),
        _ => None,
    }
}

fn checked_expression(part: &PersistentData, id: Uuid, field: Number) -> bool {
    // Counts and spacings are exclusive to patterns. A missing target is
    // invalid too. Other fields, e.g. Diameter, occur on several features.
    matches!(
        field,
        Number::Count | Number::Spacing | Number::SecondCount | Number::SecondSpacing
    ) || part.steps().iter().any(|s| {
        s.id == id
            && matches!(
                s.operation,
                ModelingOperation::Pattern(_) | ModelingOperation::Sweep(_)
            )
    })
}

pub(super) fn valid_formula(formula: &Expression) -> bool {
    let text = &formula.text;
    formula.units == Units::default()
        && text.len() <= desktop_mcp::policy::sketch_edit::MAX_TEXT_BYTES
        && !text.trim().is_empty()
        && !text.chars().any(char::is_control)
        && desktop_mcp::policy::text(text) == *text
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
    if id.is_nil() || step.suppressed || expression.as_ref().is_some_and(|e| !valid_formula(e)) {
        return None;
    }
    if !Number::of(&step.operation).contains(&field) {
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

fn one_number(step: &Step, edit: &ModelingChange) -> Option<Number> {
    if step.id.is_nil()
        || step.suppressed
        || !matches!(
            (&step.operation, edit),
            (ModelingOperation::Pattern(_), ModelingChange::Pattern(_))
                | (
                    ModelingOperation::Sweep(_),
                    ModelingChange::Sweep(
                        SweepChange::SetTaper(_)
                            | SweepChange::SetTwist(_)
                            | SweepChange::SetPart(Some(_))
                            | SweepChange::SetRound(Some(_))
                    )
                )
        )
    {
        return None;
    }
    let mut previous = step.operation.clone();
    let mut proposed = previous.clone();
    proposed.apply_change(edit.clone());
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

fn numeric_update(
    part: &PersistentData,
    tx: &Part,
    id: Uuid,
    edit: &ModelingChange,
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
    let suffix = following.filter(|tx| number_expression(tx) == Some((id, field)));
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
fn placed_budget(
    view: &ProjectView,
    assemblies: &BTreeMap<DataId, Assembly>,
    source: DataId,
    before: &PersistentData,
    after: &PersistentData,
) -> Option<()> {
    if !super::needs_budget(after) {
        return Some(());
    }
    design_tools::part_edit::check_budget(before, after, view).ok()?;
    for data in view.open_data_by_type::<AssemblyModule>() {
        let current = assemblies.get(&data.id).unwrap_or(data.persistent);
        for item in current.instances() {
            if item.source == source && !item.overrides.is_empty() {
                design_tools::part_edit::check_budget(
                    &before.overridden(&item.overrides),
                    &after.overridden(&item.overrides),
                    view,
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
    if super::assembly::drops_unused(part, old, next, id) {
        return !item.id.is_nil();
    }
    let mut matching = part.parameters().iter().filter(|p| p.id == id);
    let (Some(source), None) = (matching.next(), matching.next()) else {
        return false;
    };
    let outer = model_cache::outer_parameters(view, item.source);
    !item.id.is_nil()
        && super::assembly::override_effect(
            part,
            &part.overridden(old),
            (&outer, view),
            source,
            next,
        )
}

/// Whether `data` is a part modeled in the Assembly `host`, in its document.
pub(in super::super) fn is_inline(view: &ProjectView, host: DataId, data: DataId) -> bool {
    view.owner_of(data).is_some()
        && view.owner_of(data) == view.owner_of(host)
        && view
            .open_data_by_id::<AssemblyModule>(host)
            .is_some_and(|a| a.persistent.parts().iter().any(|part| part.data == data))
}

/// What the last edit of a parameter in an Assembly wrote for the readers in its parts.
enum Followed {
    Value,
    Name {
        from: String,
        to: String,
    },
    Literal {
        name: String,
        value: String,
        /// The parameters of the Assembly before.
        outer: Parameters,
    },
}

impl Followed {
    fn of(tx: &A, parameters: &Parameters) -> Option<Self> {
        Some(match tx {
            A::SetParameter(_) => Self::Value,
            A::RenameParameter { from, to } => Self::Name {
                from: from.clone(),
                to: to.clone(),
            },
            A::DeleteParameter {
                name,
                value: Some(value),
            } => Self::Literal {
                name: name.clone(),
                value: value.clone(),
                outer: parameters.clone(),
            },
            _ => return None,
        })
    }

    /// Whether `next` holds `item`'s overrides with the parameter replaced, and nothing else.
    fn rewrites(&self, part: &PersistentData, item: &Instance, next: &ParameterOverrides) -> bool {
        let (from, to) = match self {
            Self::Value => return false,
            Self::Name { from, to } => (from, Some(Cow::Borrowed(to))),
            Self::Literal { name, outer, .. } => {
                let own = part.overridden(&item.overrides);
                let value = value_inside(outer, own.parameters(), name);
                (name, value.map(Cow::Owned))
            }
        };
        let Some(to) = to else {
            return false;
        };
        let mut expected = item.overrides.clone();
        for value in expected.values_mut() {
            value.text = replace_name(&value.text, from, &to);
        }
        expected != item.overrides
            && expected == *next
            && part.parameters().iter().all(|p| p.name != *from)
    }

    /// Whether `next` holds one of the `parameters` with the value of the deleted one in its
    /// place, and nothing else.
    fn leaves(&self, parameters: &[Parameter], next: &Parameter) -> bool {
        let Self::Literal { name, value, .. } = self else {
            return false;
        };
        let old = parameters.iter().find(|p| p.id == next.id);
        old.is_some_and(|old| {
            old.name == next.name
                && old.expression.replaced(name, value).as_ref() == Some(&next.expression)
        })
    }

    /// What this edit writes into a part reading the parameter.
    fn texts(&self, part: &PersistentData) -> VecDeque<Part> {
        match self {
            Self::Value => VecDeque::new(),
            Self::Name { from, to } => part.outer_replaced(from, to).into(),
            Self::Literal { name, outer, .. } => {
                let value = value_inside(outer, part.parameters(), name);
                let texts = value.map(|value| part.outer_replaced(name, &value));
                texts.unwrap_or_default().into()
            }
        }
    }
}

/// An edit of a parameter and the texts it still has to write into each part it reached.
struct Following {
    edit: Followed,
    texts: BTreeMap<DataId, VecDeque<Part>>,
}

impl Following {
    /// Applies a write into a part modeled in the Assembly. The one way into it is an edit of a
    /// parameter it reads, written with it: the texts in their order, then the sketches that
    /// settle their copies.
    fn follow_inside(
        &mut self,
        view: &ProjectView,
        parts: &mut BTreeMap<DataId, PersistentData>,
        change: &Change,
    ) -> Option<()> {
        let (id, tx) = change.transaction::<ModelingModule>()?;
        let initial = view.open_data_by_id::<ModelingModule>(id)?.persistent;
        let part = parts.entry(id).or_insert_with(|| initial.clone());
        let edit = &self.edit;
        let texts = self.texts.entry(id).or_insert_with(|| edit.texts(part));
        let settles = matches!(
            tx,
            Part::Edit {
                change: ModelingChange::Sketch(SketchChange::SettleCopies),
                ..
            }
        );
        if texts.front().map_or(!settles, |text| text != tx) {
            return None;
        }
        texts.pop_front();
        part.apply(tx.clone());
        Some(())
    }
}

/// Copies of a pattern keep the inputs of the placement they copy once they are placements of
/// their own, which the pattern leaves them to in the `rest` of the changes.
fn known_inputs(assembly: &Assembly, new: &Instance, data: DataId, rest: &[Change]) -> bool {
    let mut placed = assembly.instances().iter();
    placed.any(|i| i.source == new.source && i.overrides == new.overrides)
        && rest.iter().any(|change| {
            let left = change.transaction::<AssemblyModule>();
            let left = left.filter(|(id, _)| *id == data);
            left.is_some_and(|(_, tx)| match tx {
                A::EditPattern {
                    id,
                    change: InstancePatternChange::SetSkipped(_, true),
                }
                | A::RemovePattern(id) => assembly.pattern(*id).is_some(),
                _ => false,
            })
        })
}

/// Whether `tx` gives a parameter the text that the deletion `following` leaves it with.
fn leaves_value(following: Option<&Following>, assembly: &Assembly, tx: &A) -> bool {
    let (Some(following), A::SetParameter(next)) = (following, tx) else {
        return false;
    };
    following.edit.leaves(assembly.parameters(), next)
}

/// Checks the `parts` modeled in `assembly` at the value `tx` gives a parameter.
fn value_budget(
    view: &ProjectView,
    assembly: &Assembly,
    parts: &BTreeMap<DataId, PersistentData>,
    tx: &A,
) -> Option<()> {
    let mut next = assembly.clone();
    next.apply(tx.clone());
    let current = |data| {
        let part = parts.get(&data).cloned();
        part.map(|part| [part.clone(), part])
            .or_else(|| inline_part(view, data, &[]))
    };
    check_inline_budget(assembly, &next, view, current).ok()
}

/// Takes one of the checks `left` for a batch, or leaves `None` there when all are used.
fn take_check(left: &mut Option<usize>) -> Option<()> {
    *left = left.and_then(|left| left.checked_sub(1));
    left.map(|_| ())
}

fn replacements(view: &ProjectView, changes: &[Change], left: &mut Option<usize>) -> Option<()> {
    let primary = |data| {
        view.owner_of(data)
            .and_then(|owner| view.open_document(owner))
            .is_some_and(|doc| doc.primary() == data)
    };
    let mut parts = BTreeMap::<DataId, PersistentData>::new();
    let mut assemblies = BTreeMap::<DataId, Assembly>::new();
    let mut followed = BTreeMap::<DataId, Following>::new();
    let mut iter = changes.iter().enumerate().peekable();
    while let Some((index, change)) = iter.next() {
        let Change::Transaction { id, .. } = change else {
            return None;
        };
        if !primary(*id) {
            let mut hosts = followed.iter_mut();
            let host = hosts.find(|(host, _)| primary(**host) && is_inline(view, **host, *id));
            host?.1.follow_inside(view, &mut parts, change)?;
            continue;
        }
        if let Some((data, tx)) = change.transaction::<ModelingModule>() {
            let initial = view.open_data_by_id::<ModelingModule>(data)?.persistent;
            let part = parts.entry(data).or_insert_with(|| initial.clone());
            if let Some((step, edit)) = numeric_edit(tx) {
                take_check(left)?;
                let following = iter
                    .peek()
                    .and_then(|(_, c)| c.transaction::<ModelingModule>())
                    .and_then(|(target, tx)| (target == data).then_some(tx));
                let (next, paired) = numeric_update(part, tx, step, edit, following)?;
                if paired {
                    iter.next();
                }
                placed_budget(view, &assemblies, data, part, &next)?;
                *part = next;
            } else if let Some((id, field)) =
                number_expression(tx).filter(|&(id, field)| checked_expression(part, id, field))
            {
                take_check(left)?;
                let mut next = part.clone();
                apply_expression(&mut next, id, field, tx)?;
                placed_budget(view, &assemblies, data, part, &next)?;
                *part = next;
            } else if profiles::checks(tx, &changes[index..]) || profiles::reshapes(part, tx) {
                take_check(left)?;
                let count = profiles::check(initial, part, data, tx, &changes[index..])?;
                let mut next = part.clone();
                profiles::apply(&mut next, tx)?;
                for _ in 1..count {
                    let (target, write) = iter.next()?.1.transaction::<ModelingModule>()?;
                    if target != data {
                        return None;
                    }
                    profiles::apply(&mut next, write)?;
                }
                placed_budget(view, &assemblies, data, part, &next)?;
                *part = next;
            } else {
                profiles::apply_single(part, tx)?;
            }
        } else if let Some((data, tx)) = change.transaction::<AssemblyModule>() {
            let initial = view.open_data_by_id::<AssemblyModule>(data)?.persistent;
            let assembly = assemblies.entry(data).or_insert_with(|| initial.clone());
            if let A::AddInstance(new) = tx {
                let rest = &changes[index..];
                if !new.overrides.is_empty() && !known_inputs(assembly, new, data, rest) {
                    return None;
                }
            } else if let Some(edit) = Followed::of(tx, assembly.parameters())
                // The texts a deletion leaves are part of it.
                .filter(|_| !leaves_value(followed.get(&data), assembly, tx))
            {
                take_check(left)?;
                if matches!(edit, Followed::Value) {
                    value_budget(view, assembly, &parts, tx)?;
                }
                let texts = BTreeMap::new();
                followed.insert(data, Following { edit, texts });
            } else if let Some((instance, change)) = override_edit(tx) {
                let item = assembly.instance(instance)?;
                let next = &next_overrides(item, change)?;
                let original = view
                    .open_data_by_id::<ModelingModule>(item.source)?
                    .persistent;
                let part = parts.get(&item.source).unwrap_or(original);
                let rewritten = followed
                    .get(&data)
                    .is_some_and(|following| following.edit.rewrites(part, item, next));
                if !rewritten {
                    take_check(left)?;
                    if !one_override(view, part, item, next) {
                        return None;
                    }
                }
            }
            assembly.apply(tx.clone());
        }
    }
    Some(())
}

fn needs_replay(changes: &[Change]) -> bool {
    changes.iter().enumerate().any(|(i, c)| {
        c.transaction::<ModelingModule>().is_some_and(|(_, tx)| {
            numeric_edit(tx).is_some()
                || matches!(tx, Part::SetExpression { .. })
                || profiles::correction(tx)
                || profiles::checks(tx, &changes[i..])
        }) || c.transaction::<AssemblyModule>().is_some_and(|(_, tx)| {
            override_edit(tx).is_some()
                || Followed::of(tx, &Parameters::default()).is_some()
                || matches!(tx, A::AddInstance(new) if !new.overrides.is_empty())
        })
    })
}

// Before committing, require the same proof History will use once the
// request and its operation boundaries are gone.
pub(in super::super) fn check_replacements(
    view: &ProjectView,
    changes: &[Change],
) -> Result<(), super::Error> {
    let mut left = Some(MOST_CHECKS);
    if !needs_replay(changes) || replacements(view, changes, &mut left).is_some() {
        return Ok(());
    }
    // An operation can write several patterns or polygons.
    if left.is_none() {
        return Err(super::Error::Design(
            untranslated("This batch changes too many patterns, polygons and numbers for History to check. Split it into smaller batches.")
                .into(),
        ));
    }
    Err(super::Error::Denied)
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
    if !needs_replay(changes) {
        return true;
    }
    let Some(heads) = entry.seen() else {
        return false;
    };
    project
        .view_at_history(&modules::registry(), branch, heads, project.user())
        .is_ok_and(|view| replacements(&view, changes, &mut Some(MOST_CHECKS)).is_some())
}
