//! How the parameters a placed part sets for itself read in a review: by their name in the part,
//! with the unit its readers take them in, as the dialog of the placement shows them.

use crate::states;
use assembly_module::assembly::Instance;
use assembly_module::AssemblyModule;
use modeling_module::expression::{is_literal, Expression, Parameter, ParameterOverrides, Units};
use modeling_module::number_text::value_in;
use modeling_module::persistent_data::PersistentData;
use modeling_module::ModelingModule;
use project::{DataId, ModuleRegistry, ProjectView};
use serde::de::DeserializeOwned;
use serde_json::Value;
use uuid::Uuid;

texts::area!(words, "merge");

fn read<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

/// A placed part with the parameters of the part it places.
struct Placed<'v> {
    view: &'v ProjectView,
    instance: &'v Instance,
    part: &'v PersistentData,
    outer: Vec<Parameter>,
    /// Those of the assembly.
    units: Units,
}

impl<'v> Placed<'v> {
    fn of(view: &'v ProjectView, data: DataId, target: &Value) -> Option<Self> {
        let assembly = view.open_data_by_id::<AssemblyModule>(data)?.persistent;
        let instance = assembly.instance(read(target.get("instance")?)?)?;
        let part = view.open_data_by_id::<ModelingModule>(instance.source)?;
        Some(Self {
            view,
            instance,
            part: part.persistent,
            outer: model_cache::outer_parameters(view, instance.source),
            units: assembly.units(),
        })
    }

    fn own(&self, id: Uuid) -> Option<&'v Parameter> {
        self.part.parameters().iter().find(|own| own.id == id)
    }

    /// The parameter `id` as it reads where the placement sets `table`.
    fn text(&self, table: &ParameterOverrides, id: Uuid) -> Option<String> {
        let part = self.part.overridden(table);
        let parameter = part.parameters().iter().find(|set| set.id == id)?;
        let reads = part.parameter_reads(&self.outer, None).shown_in(self.units);
        let value = value_in(parameter, reads.scope(), reads.unit(parameter), self.units);
        let typed = &parameter.expression.text;
        Some(match value {
            Some(value) if is_literal(typed) => value,
            Some(value) => format!("{typed} = {value}"),
            None => typed.clone(),
        })
    }
}

fn parameter_of(target: &Value) -> Option<Uuid> {
    read(target.get("of")?)
}

/// The label of the field `target`, `None` for one that is no parameter of a placed part.
pub fn label(view: &ProjectView, data: DataId, target: &Value) -> Option<String> {
    let id = parameter_of(target)?;
    let placed = Placed::of(view, data, target)?;
    Some(placed.own(id)?.name.clone())
}

/// `value` of any field `target` as the review shows it.
pub fn text(
    view: &ProjectView,
    reg: &ModuleRegistry,
    data: DataId,
    target: &Value,
    value: &Value,
) -> Option<String> {
    set_text(view, data, target, value).or_else(|| view.value_text(reg, data, target, value))
}

/// `value` of the field `target`, `None` for one that is no parameter of a placed part.
fn set_text(view: &ProjectView, data: DataId, target: &Value, value: &Value) -> Option<String> {
    let id = parameter_of(target)?;
    let placed = Placed::of(view, data, target)?;
    let mut table = placed.instance.overrides.clone();
    table.remove(&id);
    if let Some(set) = read::<Option<Expression>>(value.get("set")?)? {
        table.insert(id, set);
        return placed.text(&table, id);
    }
    let part = states::data_name(&[placed.view], placed.instance.source);
    Some(words::merge_parameter_own(placed.text(&table, id)?, part))
}
