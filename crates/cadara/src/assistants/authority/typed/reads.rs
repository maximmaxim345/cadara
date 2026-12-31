//! What the formulas of a project read. A formula holds names, and a name finds the parameter of
//! its own data first, then the one of the Assembly around it. So a parameter that comes, goes or
//! changes its name can give a formula nobody touched another meaning.
use super::{AssemblyModule, DataId, ModelingModule, ProjectView, Uuid};
use assembly_module::{host_parameters, number::Number};
use modeling_module::{
    expression::{names, replace_names, Expression, Parameter, Units},
    number::Input,
};
use std::{borrow::Cow, collections::HashMap};

/// Where a formula stands in its data.
#[derive(PartialEq, Eq, Hash)]
enum Place {
    Parameter(Uuid),
    /// Also one kept from a deleted dimension.
    Step(Uuid, Input),
    /// A number of a placement, a joint or a pattern.
    Item(Uuid, Number),
    /// What a placement sets for a parameter of the part.
    Override(Uuid, Uuid),
}

/// What a formula reads.
#[derive(PartialEq, Eq)]
struct Meaning {
    /// Its text without the names of parameters.
    shape: String,
    /// The parameters in the order the text names them, or a name none has.
    reads: Vec<Result<(DataId, Uuid), String>>,
    units: Units,
    /// Whether a sketch only keeps it of a deleted dimension, so nothing is built with it.
    kept: bool,
}

impl Meaning {
    /// Whether `self`, kept of a deleted dimension, finds no parameter `now` does not find in the
    /// same place. A name it no longer finds shows once the dimension comes back.
    fn finds_nothing_new(&self, now: &Self) -> bool {
        let mut reads = self.reads.iter().zip(&now.reads);
        self.kept
            && self.units == now.units
            && self.shape == now.shape
            && reads.all(|(found, now)| found.is_err() || found == now)
    }

    /// Whether `self` stands for the same as `other`.
    fn same(&self, other: &Self) -> bool {
        (&self.shape, &self.reads, self.units) == (&other.shape, &other.reads, other.units)
    }
}

type Meanings = HashMap<(DataId, Place), Meaning>;

/// The parameters a formula can name: those of the data it stands in, then those around it.
struct Scope(Vec<(DataId, Vec<Parameter>)>);

impl Scope {
    fn of(view: &ProjectView, data: DataId) -> Self {
        let part = view.open_data_by_id::<ModelingModule>(data);
        let part = part.map(|part| part.persistent.parameters().iter().cloned().collect());
        let assembly = || {
            let assembly = view.open_data_by_id::<AssemblyModule>(data)?;
            Some(assembly.persistent.parameters().iter().cloned().collect())
        };
        let own = part.or_else(assembly).map(|own| (data, own));
        let around = host_parameters(view, data);
        let around = around.map(|(host, table)| (host, table.iter().cloned().collect()));
        Self(own.into_iter().chain(around).collect())
    }

    fn meaning(&self, formula: &Expression) -> Meaning {
        let find = |name: &str| {
            let mut tables = self.0.iter();
            let found = tables.find_map(|(data, table)| {
                let parameter = table.iter().find(|p| p.name == name)?;
                Some((*data, parameter.id))
            });
            found.ok_or_else(|| name.to_owned())
        };
        // Each name once, so the shape says which of them stands where.
        let names = names(&formula.text);
        let place = |name: &str| names.iter().position(|n| n == name);
        let shape = |name: &str| Some(Cow::Owned(format!("{{{}}}", place(name)?)));
        Meaning {
            shape: replace_names(&formula.text, shape),
            reads: names.iter().map(|name| find(name)).collect(),
            units: formula.units,
            kept: false,
        }
    }
}

fn meanings(view: &ProjectView) -> Meanings {
    let mut meanings = Meanings::new();
    for part in view.open_data_by_type::<ModelingModule>() {
        let scope = Scope::of(view, part.id);
        let parameters = part.persistent.parameters().iter();
        let parameters = parameters.map(|p| (Place::Parameter(p.id), &p.expression));
        let steps = part.persistent.steps().iter().flat_map(|step| {
            let formulas = step.expressions.iter();
            formulas.map(|(input, formula)| {
                let kept = !input.is_in(&step.operation);
                (Place::Step(step.id, *input), formula, kept)
            })
        });
        let parameters = parameters.map(|(place, formula)| (place, formula, false));
        for (place, formula, kept) in parameters.chain(steps) {
            let meaning = Meaning {
                kept,
                ..scope.meaning(formula)
            };
            meanings.insert((part.id, place), meaning);
        }
    }
    for assembly in view.open_data_by_type::<AssemblyModule>() {
        let (id, assembly) = (assembly.id, assembly.persistent);
        let scope = Scope::of(view, id);
        let instances = assembly.instances().iter();
        let instances = instances.map(|item| (item.id, &item.expressions));
        let joints = assembly.joints().iter();
        let joints = joints.map(|item| (item.id, &item.expressions));
        let patterns = assembly.patterns().iter();
        let patterns = patterns.map(|item| (item.id, &item.expressions));
        let numbers = instances.chain(joints).chain(patterns);
        let numbers = numbers.flat_map(|(item, formulas)| {
            let formulas = formulas.iter();
            formulas.map(move |(number, formula)| (Place::Item(item, *number), formula))
        });
        let parameters = assembly.parameters().iter();
        let parameters = parameters.map(|p| (Place::Parameter(p.id), &p.expression));
        for (place, formula) in parameters.chain(numbers) {
            meanings.insert((id, place), scope.meaning(formula));
        }
        for item in assembly.instances() {
            if item.overrides.is_empty() {
                continue;
            }
            let scope = Scope::of(view, item.source);
            for (parameter, formula) in &item.overrides {
                let place = Place::Override(item.id, *parameter);
                meanings.insert((id, place), scope.meaning(formula));
            }
        }
    }
    meanings
}

/// Whether every formula in `restored` reads what it reads in `current`, or again what it read
/// `before` the edit that is taken back. One that a sketch keeps of a deleted dimension may also
/// lose what it reads. This compares the parameters and not their values, which can be the same by
/// chance and part with the next change.
pub(super) fn kept(before: &ProjectView, current: &ProjectView, restored: &ProjectView) -> bool {
    let (before, current) = (meanings(before), meanings(current));
    meanings(restored).iter().all(|(place, now)| {
        let mut others = [&current, &before].into_iter().filter_map(|m| m.get(place));
        others.any(|other| now.same(other) || now.finds_nothing_new(other))
    })
}
