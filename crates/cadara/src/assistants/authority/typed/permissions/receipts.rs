//! Numeric pattern and sweep edits and a single parameter override can replace
//! larger objects. Check each against its immediate predecessor, including
//! earlier transactions in the same batch.
use super::{
    explosions, profiles, Assembly as A, AssemblyModule, Change, ModelingModule, NewPart, Part,
    ProjectView,
};
use assembly_module::assembly::{Assembly, Instance, InstanceChange};
use assembly_module::pattern::InstancePatternChange;
use assembly_module::tool::parameters::{part_reads, value_inside, written_into};
use design_tools::{
    assembly_edit::{check_inline_budget, inline_part},
    part_edit::check_budget_with_host,
    BranchLibrary, LibraryWrite,
};
use materials::LibraryChange;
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
use std::collections::{btree_map::Entry, BTreeMap, VecDeque};
use texts::untranslated;
use uuid::Uuid;

/// How many writes of a batch History checks at most.
const MOST_CHECKS: usize = desktop_mcp::policy::MAX_OPERATIONS;

/// A Part with the parameters of the Assembly around it, none for a Part of its own document.
pub(super) type Scoped<'a> = (&'a PersistentData, &'a [Parameter]);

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
fn apply_expression(
    (part, outer): (&mut PersistentData, &[Parameter]),
    id: Uuid,
    field: Number,
    tx: &Part,
) -> Option<()> {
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
        .resolve(part.steps().iter().find(|s| s.id == id)?, outer)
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
    (part, outer): Scoped<'_>,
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
        apply_expression((&mut next, outer), id, field, set)?;
    }
    Some((next, suffix.is_some()))
}

// A formula can agree with the source fallback and still grow a placed
// pattern. Check the tables as they stood here, including resets earlier
// in this batch, with the parameters around a part modeled in an Assembly.
fn placed_budget(
    view: &ProjectView,
    assemblies: &BTreeMap<DataId, Assembly>,
    source: DataId,
    (before, outer): Scoped<'_>,
    after: &PersistentData,
) -> Option<()> {
    if !super::needs_budget(after) {
        return Some(());
    }
    check_budget_with_host(before, after, outer, view).ok()?;
    for data in view.open_data_by_type::<AssemblyModule>() {
        let current = assemblies.get(&data.id).unwrap_or(data.persistent);
        for item in current.instances() {
            if item.source == source && !item.overrides.is_empty() {
                check_budget_with_host(
                    &before.overridden(&item.overrides),
                    &after.overridden(&item.overrides),
                    outer,
                    view,
                )
                .ok()?;
            }
        }
    }
    Some(())
}

fn one_override(
    outside: (&[Parameter], &ProjectView),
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
    !item.id.is_nil()
        && super::assembly::override_effect(part, &part.overridden(old), outside, source, next)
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

    /// What this edit writes into `part`, `None` when the tool refuses it for the part.
    fn texts(&self, part: &PersistentData) -> Option<VecDeque<Part>> {
        let texts = match self {
            Self::Value => return Some(VecDeque::new()),
            Self::Name { from, to } => written_into(part, from, to),
            Self::Literal { name, outer, .. } => value_inside(outer, part.parameters(), name)
                .map_or_else(
                    // Without a value the formulas reading it would be left without one.
                    || (!part_reads(part, name, None)).then(Vec::new),
                    |value| written_into(part, name, &value),
                ),
        };
        texts.map(Into::into)
    }
}

/// An edit of a parameter and the texts it still has to write into each part it reached.
struct Following {
    edit: Followed,
    texts: BTreeMap<DataId, VecDeque<Part>>,
}

impl Following {
    /// Applies a write into a part modeled in the Assembly that an edit of a parameter the part
    /// reads comes with: the texts in their order, then the sketches that settle their copies.
    /// Says whether `change` is one of them, `None` for one in the place of a text.
    fn follow_inside(
        &mut self,
        view: &ProjectView,
        parts: &mut BTreeMap<DataId, PersistentData>,
        change: &Change,
    ) -> Option<bool> {
        let (id, tx) = change.transaction::<ModelingModule>()?;
        let part = match parts.entry(id) {
            Entry::Occupied(part) => part.into_mut(),
            Entry::Vacant(part) => {
                let stored = view.open_data_by_id::<ModelingModule>(id)?;
                part.insert(stored.persistent.clone())
            }
        };
        let texts = match self.texts.entry(id) {
            Entry::Occupied(texts) => texts.into_mut(),
            Entry::Vacant(texts) => texts.insert(self.edit.texts(part)?),
        };
        let settles = matches!(
            tx,
            Part::Edit {
                change: ModelingChange::Sketch(SketchChange::SettleCopies),
                ..
            }
        );
        match texts.front() {
            Some(text) if text != tx => return None,
            None if !settles => return Some(false),
            _ => {}
        }
        texts.pop_front();
        part.apply(tx.clone());
        Some(true)
    }

    /// Whether each part modeled in `assembly` has all the texts of the edit.
    fn finished(
        &self,
        view: &ProjectView,
        parts: &BTreeMap<DataId, PersistentData>,
        assembly: &Assembly,
    ) -> bool {
        assembly.parts().iter().all(|inline| {
            if let Some(left) = self.texts.get(&inline.data) {
                return left.is_empty();
            }
            let stored = || {
                Some(
                    view.open_data_by_id::<ModelingModule>(inline.data)?
                        .persistent,
                )
            };
            let part = parts.get(&inline.data).or_else(stored);
            let texts = |part| self.edit.texts(part).is_some_and(|texts| texts.is_empty());
            part.is_none_or(texts)
        })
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

/// Checks the inputs `next` of a placement in `assembly` of `part`, or of the part the view stores.
fn overridden(
    view: &ProjectView,
    assembly: &Assembly,
    part: Option<&PersistentData>,
    item: &Instance,
    next: &ParameterOverrides,
    following: Option<&Following>,
    left: &mut Option<usize>,
) -> Option<()> {
    let stored = || {
        Some(
            view.open_data_by_id::<ModelingModule>(item.source)?
                .persistent,
        )
    };
    let part = part.or_else(stored)?;
    if following.is_some_and(|following| following.edit.rewrites(part, item, next)) {
        return Some(());
    }
    take_check(left)?;
    // The batch can have made the part, or changed the parameters around it.
    let inline = assembly.parts().iter().any(|part| part.data == item.source);
    let outer = if inline {
        assembly.parameters().as_outer()
    } else {
        model_cache::outer_parameters(view, item.source)
    };
    one_override((&outer, view), part, item, next).then_some(())
}

/// What a write into a part modeled in an Assembly is.
enum Inside {
    /// One that an edit of a parameter of the Assembly comes with.
    Follows,
    /// One of a command on the part, which its formulas read these parameters around it with.
    Models(Vec<Parameter>),
}

/// What the writes of a batch made of the data up to one of them.
#[derive(Default)]
struct Replay {
    parts: BTreeMap<DataId, PersistentData>,
    assemblies: BTreeMap<DataId, Assembly>,
    /// The parts the batch made, each with the Assembly around it. The view has none of them.
    created: BTreeMap<DataId, DataId>,
    /// The last edit of a parameter per Assembly.
    followed: BTreeMap<DataId, Following>,
}

impl Replay {
    /// Puts in the empty part that `changes` begin with. It has to be new and belong to the
    /// document whose own data is the Assembly that lists it.
    fn create(&mut self, view: &ProjectView, changes: &[Change]) -> Option<()> {
        let NewPart { id, host, owner } = NewPart::first_of(changes)?;
        let primary = view.open_document(owner)?.primary();
        let new = view.module_of(id).is_none() && self.created.insert(id, host).is_none();
        (new && primary == host && view.owner_of(host) == Some(owner)).then_some(())?;
        self.parts.insert(id, PersistentData::default());
        Some(())
    }

    /// Reads a write into a part modeled in the Assembly of its document, which the view before
    /// the batch has to list. A command writes the Assembly or models in one part of it, so a
    /// write that is of neither kind passes as none: a wrong text of a parameter edit, or a step
    /// modeled before that edit has written all its texts.
    fn inside(&mut self, view: &ProjectView, change: &Change) -> Option<Inside> {
        let (id, _) = change.transaction::<ModelingModule>()?;
        let (host, stored) = match self.created.get(&id) {
            Some(host) => {
                let stored = view.open_data_by_id::<AssemblyModule>(*host)?;
                (*host, stored.persistent)
            }
            None => assembly_module::host_of(view, id)?,
        };
        if let Some(following) = self.followed.get_mut(&host) {
            if following.follow_inside(view, &mut self.parts, change)? {
                return Some(Inside::Follows);
            }
            let last = self.followed.remove(&host)?;
            if !self.finished(view, host, &last) {
                return None;
            }
        }
        let assembly = self.assemblies.get(&host).unwrap_or(stored);
        Some(Inside::Models(assembly.parameters().as_outer()))
    }

    /// Checks the write `tx` into the Assembly `data`, which `rest` begins with, and applies it.
    fn around(
        &mut self,
        view: &ProjectView,
        (data, tx): (DataId, &A),
        rest: &[Change],
        left: &mut Option<usize>,
    ) -> Option<()> {
        let initial = view.open_data_by_id::<AssemblyModule>(data)?.persistent;
        let assembly = self
            .assemblies
            .entry(data)
            .or_insert_with(|| initial.clone());
        if let A::AddInstance(new) = tx {
            if !new.overrides.is_empty() && !known_inputs(assembly, new, data, rest) {
                return None;
            }
        } else if let Some(edit) = Followed::of(tx, assembly.parameters())
            // The texts a deletion leaves are part of it.
            .filter(|_| !leaves_value(self.followed.get(&data), assembly, tx))
        {
            take_check(left)?;
            if matches!(edit, Followed::Value) {
                value_budget(view, assembly, &self.parts, tx)?;
            }
            let texts = BTreeMap::new();
            let last = self.followed.insert(data, Following { edit, texts });
            if last.is_some_and(|last| !last.finished(view, &self.parts, assembly)) {
                return None;
            }
        } else if let Some((instance, change)) = override_edit(tx) {
            let item = assembly.instance(instance)?;
            let next = &next_overrides(item, change)?;
            let part = self.parts.get(&item.source);
            let following = self.followed.get(&data);
            overridden(view, assembly, part, item, next, following, left)?;
        }
        assembly.apply(tx.clone());
        Some(())
    }

    /// Whether the last edit of a parameter in the Assembly `host` has written all its texts.
    fn finished(&self, view: &ProjectView, host: DataId, last: &Following) -> bool {
        let assembly = self.assemblies.get(&host);
        assembly.is_some_and(|assembly| last.finished(view, &self.parts, assembly))
    }
}

fn replacements(
    view: &ProjectView,
    library: BranchLibrary,
    changes: &[Change],
    left: &mut Option<usize>,
) -> Option<()> {
    let primary = |data| {
        view.owner_of(data)
            .and_then(|owner| view.open_document(owner))
            .is_some_and(|doc| doc.primary() == data)
    };
    let mut replay = Replay::default();
    let empty = PersistentData::default();
    let mut iter = changes.iter().enumerate().peekable();
    while let Some((index, change)) = iter.next() {
        // A material replaces no larger object, nor does taking it off a body.
        if library.write(change).is_some() || clears_deleted(library, changes, index) {
            continue;
        }
        if matches!(change, Change::CreateData { .. }) {
            replay.create(view, &changes[index..])?;
            continue;
        }
        let Change::Transaction { id, .. } = change else {
            return None;
        };
        let outer = if primary(*id) {
            Vec::new()
        } else {
            match replay.inside(view, change)? {
                Inside::Follows => continue,
                Inside::Models(outer) => outer,
            }
        };
        if let Some((data, tx)) = change.transaction::<ModelingModule>() {
            let initial = if replay.created.contains_key(&data) {
                &empty
            } else {
                view.open_data_by_id::<ModelingModule>(data)?.persistent
            };
            let part = replay.parts.entry(data).or_insert_with(|| initial.clone());
            let outer = &outer[..];
            if let Some((step, edit)) = numeric_edit(tx) {
                take_check(left)?;
                let following = iter
                    .peek()
                    .and_then(|(_, c)| c.transaction::<ModelingModule>())
                    .and_then(|(target, tx)| (target == data).then_some(tx));
                let (next, paired) = numeric_update((part, outer), tx, step, edit, following)?;
                if paired {
                    iter.next();
                }
                placed_budget(view, &replay.assemblies, data, (part, outer), &next)?;
                *part = next;
            } else if let Some((id, field)) =
                number_expression(tx).filter(|&(id, field)| checked_expression(part, id, field))
            {
                take_check(left)?;
                let mut next = part.clone();
                apply_expression((&mut next, outer), id, field, tx)?;
                placed_budget(view, &replay.assemblies, data, (part, outer), &next)?;
                *part = next;
            } else if profiles::checks(tx, &changes[index..])
                || profiles::reshapes((part, outer), tx)
            {
                take_check(left)?;
                let count = profiles::check(initial, (part, outer), data, tx, &changes[index..])?;
                let mut next = part.clone();
                profiles::apply((&mut next, outer), tx)?;
                for _ in 1..count {
                    let (target, write) = iter.next()?.1.transaction::<ModelingModule>()?;
                    if target != data {
                        return None;
                    }
                    profiles::apply((&mut next, outer), write)?;
                }
                placed_budget(view, &replay.assemblies, data, (part, outer), &next)?;
                *part = next;
            } else {
                profiles::apply_single((part, outer), tx)?;
            }
        } else if let Some((data, tx)) = change.transaction::<AssemblyModule>() {
            replay.around(view, (data, tx), &changes[index..], left)?;
        }
    }
    let mut last = replay.followed.iter();
    last.all(|(host, last)| replay.finished(view, *host, last))
        .then_some(())
}

/// Whether `edits` write nothing but the materials of bodies in `data`.
pub(in super::super) fn only_materials(data: DataId, edits: &[Change]) -> bool {
    let own = edits
        .iter()
        .filter_map(Change::transaction::<ModelingModule>);
    own.filter(|(id, _)| *id == data)
        .all(|(_, tx)| matches!(tx, Part::SetBodyMaterial(_)))
}

/// Whether the change at `index` takes a deleted material off a body, also of a part modeled in an
/// Assembly the batch does not write.
fn clears_deleted(library: BranchLibrary, changes: &[Change], index: usize) -> bool {
    let write = changes[index].transaction::<ModelingModule>();
    write.is_some_and(|(_, tx)| matches!(tx, Part::SetBodyMaterial(set) if set.material.is_none()))
        && changes[..index].iter().any(|change| {
            let write = library.write(change);
            matches!(write, Some(LibraryWrite::Change(LibraryChange::Delete(_))))
        })
}

fn needs_replay(changes: &[Change]) -> bool {
    changes.iter().enumerate().any(|(i, c)| {
        matches!(c, Change::CreateData { .. })
            || c.transaction::<ModelingModule>().is_some_and(|(_, tx)| {
                numeric_edit(tx).is_some()
                    || matches!(tx, Part::SetExpression { .. })
                    || profiles::correction(tx)
                    || profiles::checks(tx, &changes[i..])
            })
            || c.transaction::<AssemblyModule>().is_some_and(|(_, tx)| {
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
    library: BranchLibrary,
    changes: &[Change],
) -> Result<(), super::Error> {
    let mut left = Some(MOST_CHECKS);
    if !needs_replay(changes) || replacements(view, library, changes, &mut left).is_some() {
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
        .is_ok_and(|view| {
            let library = BranchLibrary::of(project);
            replacements(&view, library, changes, &mut Some(MOST_CHECKS)).is_some()
        })
}
