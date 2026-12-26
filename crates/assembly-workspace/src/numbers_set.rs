//! The numbers a change of an assembly set, for its line in History.

use assembly_module::number::{Number, Numbered};
use assembly_module::AssemblyModule;
use modeling_module::expression::{Parameter, Units, Values};
use project::{DataId, ProjectView};
use uuid::Uuid;
use workspace::NumbersSet;
use workspace_kit::documents::formulas;
use workspace_kit::numbers_set::{listed, number_set, parameter_set, Table};

/// Most numbers of a moved part that read as typed ones: a drag changes them all.
const TYPED: usize = 2;

/// The numbers that differ in the assembly `data` between the views `before` and `after` a change.
pub fn numbers_set(before: &ProjectView, after: &ProjectView, data: DataId) -> Option<NumbersSet> {
    let was = before.open_data_by_id::<AssemblyModule>(data)?.persistent;
    let is = after.open_data_by_id::<AssemblyModule>(data)?.persistent;
    let (own_was, own_is): (&[Parameter], &[Parameter]) = (was.parameters(), is.parameters());
    let parameter = parameter_set(
        is.units(),
        Table {
            own: own_was,
            reads: &formulas(before, was, None).reads(was.units()),
        },
        Table {
            own: own_is,
            reads: &formulas(after, is, None).reads(is.units()),
        },
    );
    if parameter.is_some() {
        return parameter;
    }
    let same =
        was.joints().len() == is.joints().len() && was.instances().len() == is.instances().len();
    if !same {
        return None;
    }
    let joints = changed(was.joints(), is.joints(), |joint| joint.id);
    let numbers = if joints.is_empty() {
        let moved = changed(was.instances(), is.instances(), |instance| instance.id);
        let numbers = one_changed(is.units(), &moved, &Number::PLACEMENT, own_was, own_is);
        if numbers.len() > TYPED {
            return None;
        }
        numbers
    } else {
        one_changed(is.units(), &joints, &Number::JOINT, own_was, own_is)
    };
    listed(&numbers).map(NumbersSet::Of)
}

/// The items of `after` that differ from the one with their id in `before`, which comes first.
fn changed<'a, T: PartialEq>(
    before: &'a [T],
    after: &'a [T],
    id: impl Fn(&T) -> Uuid,
) -> Vec<(&'a T, &'a T)> {
    after
        .iter()
        .filter_map(|item| {
            let old = before.iter().find(|old| id(old) == id(item))?;
            (old != item).then_some((old, item))
        })
        .collect()
}

/// The `numbers` that differ in the one item that changed, none where several did.
fn one_changed<T: Numbered>(
    units: Units,
    items: &[(&T, &T)],
    numbers: &[Number],
    before: &[Parameter],
    after: &[Parameter],
) -> Vec<String> {
    let [(old, new)] = items else {
        return Vec::new();
    };
    let (old, _) = old.resolved(&Values::new(before));
    let (new, _) = new.resolved(&Values::new(after));
    numbers
        .iter()
        .filter_map(|number| {
            number_set(
                units,
                number.unit(),
                new.label(*number),
                old.value(*number),
                new.value(*number)?,
            )
        })
        .collect()
}
