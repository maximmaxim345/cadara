//! Edits of the parameters of a part, along with the values that instances set for them where the
//! part is made in an assembly.
//!
//! Such a value reads the parameters of the part by name, else those of the assembly, so it follows
//! an edit of the part and the edit returns [`HostWrites`]. A part with its own document has none:
//! the instances of other documents keep what they say.

use crate::assembly::{Assembly, AssemblyTransaction, Instance};
use crate::host_of;
use crate::names::instance_name;
use crate::tool::host::HostWrites;
use modeling_module::expression::{self, Parameter};
use modeling_module::persistent_data::{Fitted, PersistentData, Step};
use modeling_module::tool::parameters::{NameRefusal, ParameterTool, Stays};
use project::{DataId, ProjectView};

texts::area!(words, "assembly");

/// Why a parameter of a part can't be saved.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SaveRefusal {
    #[error(transparent)]
    Name(#[from] NameRefusal),
    #[error(transparent)]
    Read(#[from] ReadByInstance),
}

/// Why a part takes no parameter `name`: the value set for `instance` reads the parameter of the
/// assembly around the part, and would read the part's from then on.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", words::assembly_name_read_by_instance(.instance, .name))]
pub struct ReadByInstance {
    pub instance: String,
    pub name: String,
}

/// The parameters of a part, with the instances whose values read them.
#[derive(Debug, Clone, Copy)]
pub struct PartParameterTool<'a> {
    view: &'a ProjectView,
    part: DataId,
    data: &'a PersistentData,
    outer: &'a [Parameter],
    host: Option<&'a Assembly>,
    own: ParameterTool<'a>,
}

impl<'a> PartParameterTool<'a> {
    /// The parameters of `data`, the part `part` in `view`, whose formulas also read `outer`, those
    /// of the assembly around the part. `draft` is the step open in a dialog.
    #[must_use]
    pub fn new(
        view: &'a ProjectView,
        part: DataId,
        data: &'a PersistentData,
        outer: &'a [Parameter],
        draft: Option<&'a Step>,
    ) -> Self {
        Self {
            view,
            part,
            data,
            outer,
            host: host_of(view, part).map(|(_, assembly)| assembly),
            own: ParameterTool::new(data, outer, draft),
        }
    }

    /// The instances with a value for one of the part's parameters that names `name`.
    fn naming(&self, name: &str) -> Vec<&'a Instance> {
        let own = self.data.parameters();
        self.host.map_or_default(|assembly| {
            let naming = assembly.overrides_naming(self.part, own, name);
            naming.collect()
        })
    }

    fn name_of(&self, instance: &Instance) -> String {
        let placed = self.host.map_or_default(Assembly::instances);
        instance_name(self.view, placed, instance.id)
    }

    /// The names of the instances with a value that names `name`, which reads the part's parameter
    /// of that name, else the assembly's.
    #[must_use]
    pub fn readers(&self, name: &str) -> Vec<String> {
        let naming = self.naming(name).into_iter();
        naming.map(|instance| self.name_of(instance)).collect()
    }

    /// Whether the expressions of the part, of the open dialog and of the values set for its
    /// instances may take `to` in place of the parameter `from`, none getting too long.
    #[must_use]
    pub fn may_replace(&self, from: &str, to: &str) -> bool {
        self.own.may_replace(from, to)
            && self
                .naming(from)
                .into_iter()
                .all(|instance| may_take(instance, from, to))
    }

    /// Why the part can't get a parameter `name`, a name none of its parameters has.
    #[must_use]
    pub fn read_refusal(&self, name: &str) -> Option<ReadByInstance> {
        let has = |table: &[Parameter]| table.iter().any(|p| p.name == name);
        if has(self.data.parameters()) || !has(self.outer) {
            return None;
        }
        let instance = *self.naming(name).first()?;
        Some(ReadByInstance {
            instance: self.name_of(instance),
            name: name.to_owned(),
        })
    }

    /// See [`ParameterTool::fitted`].
    #[must_use]
    pub fn fitted(&self, parameter: &Parameter) -> Fitted {
        self.own.fitted(parameter)
    }

    /// Saves like [`ParameterTool::save`], the values set for instances following the new name.
    ///
    /// # Errors
    /// When a new parameter or the renamed one can't have its name.
    pub fn save(
        &self,
        set: Option<Parameter>,
        renamed: Option<(String, String)>,
    ) -> Result<HostWrites, SaveRefusal> {
        let names = set.iter().map(|set| &set.name);
        let mut names = names.chain(renamed.iter().map(|(_, to)| to));
        if let Some(refusal) = names.find_map(|name| self.read_refusal(name)) {
            return Err(refusal.into());
        }
        let writes = self.own.save(set, renamed.clone())?;
        let mut writes = HostWrites::of_part(self.part, writes);
        if let Some((from, to)) = renamed {
            if !self.may_replace(&from, &to) {
                return Err(NameRefusal::TooLong(from).into());
            }
            for instance in self.naming(&from) {
                if let Some(edit) = rewritten(instance, &from, &to) {
                    writes.assembly(edit);
                }
            }
        }
        Ok(writes)
    }

    /// The value the parameter `name` has at `instance`.
    fn value_at(&self, instance: &Instance, name: &str) -> Option<String> {
        let mut own = self.data.parameters().clone();
        own.apply_overrides(&instance.overrides);
        expression::parameter_literal(name, &own.scoped(self.outer))
    }

    /// The instances whose values name `name`, with the value it has at each, which takes its place
    /// there.
    fn stand_ins(&self, name: &str) -> Vec<(&'a Instance, String)> {
        let naming = self.naming(name).into_iter();
        let placed = naming.filter_map(|at| Some((at, self.value_at(at, name)?)));
        placed.collect()
    }

    /// The value [`Self::delete`] puts where the part used the parameter `name`, `None` for one
    /// without a value.
    ///
    /// # Errors
    /// When an expression would get too long with the value in it.
    pub fn stand_in(&self, name: &str) -> Result<Option<String>, Stays> {
        let value = self.own.stand_in(name)?;
        let placed = self.stand_ins(name);
        if (placed.iter()).any(|(instance, value)| !may_take(instance, name, value)) {
            return Err(Stays(name.to_owned()));
        }
        Ok(value)
    }

    /// Deletes like [`ParameterTool::delete`], a value set for an instance keeping the size it has
    /// there.
    ///
    /// # Errors
    /// When [`Self::stand_in`] refuses it.
    pub fn delete(&self, name: &str) -> Result<HostWrites, Stays> {
        self.stand_in(name)?;
        let mut writes = HostWrites::of_part(self.part, self.own.delete(name)?);
        for (instance, value) in self.stand_ins(name) {
            if let Some(edit) = rewritten(instance, name, &value) {
                writes.assembly(edit);
            }
        }
        Ok(writes)
    }
}

/// Whether the values set for `instance` may take `to` in place of the parameter `from`.
pub(super) fn may_take(instance: &Instance, from: &str, to: &str) -> bool {
    let values = instance.overrides.values().map(|value| value.text.as_str());
    expression::may_replace(values, from, to)
}

/// Writes `to` in place of the parameter `from` into the values set for `instance`.
pub(super) fn rewritten(instance: &Instance, from: &str, to: &str) -> Option<AssemblyTransaction> {
    let mut overrides = instance.overrides.clone();
    for value in overrides.values_mut() {
        value.text = expression::replace_name(&value.text, from, to);
    }
    instance.change_overrides(overrides)
}
