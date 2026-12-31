//! The parts list of an assembly on a sheet: its rows, and which part of a view has which number.

use assembly_module::names::source_name;
use assembly_module::AssemblyModule;
use drawing_module::{Part, PartsTable};
use model_cache::{PartQuantity, ViewParts};
use model_io::parts_table::Row;
use modeling_module::number_text::value_in;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use std::collections::HashMap;
use uuid::Uuid;

texts::area!(words, "drawing");
texts::area!(parts_words, "parts");

/// What the list of an assembly counts, as a drawing numbers it.
#[must_use]
pub fn counted(quantities: &[PartQuantity]) -> Vec<Part> {
    let part = |row: &PartQuantity| Part {
        source: row.source,
        overrides: row.overrides.clone(),
    };
    quantities.iter().map(part).collect()
}

/// The rows of `table` for the `quantities` of `assembly`, which built to `model`, in the order of
/// their numbers.
#[must_use]
pub fn rows(
    view: &ProjectView,
    assembly: DataId,
    model: &BuiltModel,
    table: &PartsTable,
    quantities: &[PartQuantity],
) -> Vec<Row> {
    let parts = counted(quantities);
    let numbers = table.numbers_of(&parts);
    let mut materials: HashMap<Part, String> = HashMap::new();
    let mut known = Placed::new(view, assembly);
    for leaf in model.leaves() {
        let path: Vec<_> = leaf.path.iter().map(|placed| placed.id).collect();
        if let Some(part) = known.part(model, &path) {
            let placed = leaf.occurrence();
            (materials.entry(part)).or_insert_with(|| material(view, placed.data, &placed.source));
        }
    }
    let mut rows: Vec<Row> = (parts.iter().zip(quantities).zip(numbers))
        .map(|((part, row), number)| Row {
            number,
            quantity: row.quantity,
            name: name(view, part),
            material: materials.remove(part).unwrap_or_default(),
        })
        .collect();
    rows.sort_by_key(|row| row.number);
    rows
}

/// The number of the part each solid is of in the lines of `shown`, what a view shows of
/// `assembly`, as [`view_lines::Source::solid`] counts them.
#[must_use]
pub fn numbers_on_view(
    view: &ProjectView,
    assembly: DataId,
    model: &BuiltModel,
    shown: &ViewParts,
    table: &PartsTable,
    quantities: &[PartQuantity],
) -> Vec<Option<u32>> {
    let parts = counted(quantities);
    let numbers: HashMap<_, _> = parts.iter().zip(table.numbers_of(&parts)).collect();
    let mut known = Placed::new(view, assembly);
    let paths = shown.paths(model).into_iter();
    paths
        .map(|path| numbers.get(&known.part(model, &path)?).copied())
        .collect()
}

/// The parts that instances of an assembly and of those in it place.
struct Placed<'a> {
    view: &'a ProjectView,
    assembly: DataId,
    /// By the assembly that places them.
    known: HashMap<(DataId, Uuid), Option<Part>>,
}

impl<'a> Placed<'a> {
    fn new(view: &'a ProjectView, assembly: DataId) -> Self {
        Self {
            view,
            assembly,
            known: HashMap::new(),
        }
    }

    /// The part at the end of `path`, the instances from one of `model` down to its own.
    fn part(&mut self, model: &BuiltModel, path: &[Uuid]) -> Option<Part> {
        let leaf = model.placed_at(path)?;
        let placed = leaf.occurrence();
        let holder =
            (leaf.path.len().checked_sub(2)).map_or(self.assembly, |above| leaf.path[above].data);
        let id = placed.copy.map_or(placed.id, |copy| copy.instance);
        let view = self.view;
        let part = || {
            let holder = view.open_data_by_id::<AssemblyModule>(holder)?.persistent;
            let instance = holder.instances().iter().find(|own| own.id == id)?;
            let part = view.open_data_by_id::<ModelingModule>(placed.data)?;
            Some(Part {
                source: placed.data,
                overrides: part.persistent.effective_overrides(&instance.overrides),
            })
        };
        self.known.entry((holder, id)).or_insert_with(part).clone()
    }
}

/// The names of the materials of the bodies of a part, each once.
fn material(view: &ProjectView, part: DataId, model: &BuiltModel) -> String {
    let mut names: Vec<String> = Vec::new();
    for body in materials::of_bodies(view, part, model) {
        let material = body.and_then(|body| body.material.clone());
        if let Some(material) = material.filter(|material| !names.contains(&material.name)) {
            names.push(material.name.clone());
        }
    }
    names.join(", ")
}

/// The name of `part`, with the parameters that make it another one than its document shows.
fn name(view: &ProjectView, part: &Part) -> String {
    let name = source_name(view, part.source);
    let settings = || {
        let design = view.open_data_by_id::<ModelingModule>(part.source)?;
        let own = design.persistent.overridden(&part.overrides);
        let outer = model_cache::outer_parameters(view, part.source);
        let reads = own.parameter_reads(&outer, None);
        let changed = own.parameters().iter();
        let settings: Vec<String> = changed
            .filter(|parameter| part.overrides.contains_key(&parameter.id))
            .map(|parameter| {
                let with_unit = reads.with_unit(parameter);
                let unit = reads.unit(parameter);
                let value = value_in(&with_unit, reads.scope(), unit, reads.units());
                let value = value.unwrap_or_else(|| parameter.expression.text.clone());
                parts_words::parts_setting(&parameter.name, &value)
            })
            .collect();
        (!settings.is_empty()).then(|| settings.join(", "))
    };
    match settings() {
        Some(settings) => words::drawing_list_variant(&name, &settings),
        None => name,
    }
}
