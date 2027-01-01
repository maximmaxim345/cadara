//! Edits of an assembly's parameters: adding, changing, renaming and deleting them.
//!
//! The parts made in the assembly read its parameters, and so do the values its instances set for
//! them, so an edit reaches these too and returns [`HostWrites`].

use crate::assembly::{Assembly, AssemblyTransaction, Instance};
use crate::names::source_name;
use crate::number::Expressions;
use crate::session::DraftItem;
use crate::tool::host::HostWrites;
use crate::tool::part_parameters::{may_take, rewritten};
use crate::tool::Writes;
use crate::AssemblyModule;
use modeling_module::expression::{self, Expression, Parameter};
use modeling_module::parameters::Parameters;
use modeling_module::persistent_data::{
    Fitted, Formulas, InnerFormulas, ModelingTransaction, PersistentData, Step,
};
use modeling_module::session_data::SessionChange as PartSessionChange;
use modeling_module::ModelingModule;
use project::{DataId, DataView, ProjectView};
use std::borrow::Cow;
use uuid::Uuid;

texts::area!(words, "assembly");

/// Why a parameter of an assembly can't have a name that is fine for the row.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenameRefusal {
    /// The expressions reading the parameter of this name would get too long.
    #[error("{}", words::assembly_parameter_too_long(.0))]
    TooLong(String),
    /// A part made in the assembly reads the parameter and has one of the new name itself, which
    /// it would read from then on.
    #[error("{}", words::assembly_parameter_own(.part, .name))]
    PartsOwn { part: String, name: String },
}

/// Why the parameter of this name can't be deleted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Stays {
    /// The expressions reading it would get too long with its value in its place.
    #[error("{}", words::assembly_parameter_stays(.0))]
    TooLong(String),
    /// A sketch of a part made in the assembly reads it and has no solution. With the value in its
    /// place the sketch would keep its lines beside numbers they don't have, and say nothing.
    #[error("{}", words::assembly_parameter_unsolved(.name, .part))]
    Unsolved { name: String, part: String },
}

/// The inline parts of `assembly` whose steps or parameters read its parameter `name`.
#[must_use]
pub fn reading_parts(view: &ProjectView, assembly: &Assembly, name: &str) -> Vec<DataId> {
    assembly
        .parts()
        .iter()
        .map(|p| p.data)
        .filter(|data| {
            view.open_data_by_id::<ModelingModule>(*data)
                .is_some_and(|part| {
                    let draft = part.session_data.draft.as_ref().map(|d| &d.item);
                    part_reads(part.persistent, name, draft)
                })
        })
        .collect()
}

/// Whether the steps or parameters of `part`, made in an assembly, read the assembly's parameter
/// `name`, with `draft` in place of its step.
#[must_use]
pub fn part_reads(part: &PersistentData, name: &str, draft: Option<&Step>) -> bool {
    let own = part.parameters();
    own.iter().all(|p| p.name != name)
        && (own.readers(name).len() > 1 || !part.parameter_uses(name, draft).is_empty())
}

/// What an edit of the assembly's parameter `name` writes into `part`, made in it, to put `to`, a
/// new name or the text of a value, in its place. `None` when that edit is refused for the part.
///
/// Besides the formulas in use, a sketch keeps the one of a deleted dimension, as undoing the
/// deletion brings back a dimension reading it. In a part that has a parameter `to` of its own only
/// such a kept formula may read `name`. It stays as it is, as it must not find another parameter.
#[must_use]
pub fn written_into(
    part: &PersistentData,
    name: &str,
    to: &str,
) -> Option<Vec<ModelingTransaction>> {
    let hidden = part.parameters().iter().any(|p| p.name == to);
    if hidden || !part.may_replace_parameter(name, to) {
        return (!part_reads(part, name, None)).then(Vec::new);
    }
    Some(part.outer_replaced(name, to))
}

/// The parameters of `assembly` with all that reads them: its numbers, `draft` in place of its
/// item, and its inline parts with their open drafts and as its instances override them.
#[must_use]
pub fn formulas<'a>(
    view: &'a ProjectView,
    assembly: &'a Assembly,
    draft: Option<&'a DraftItem>,
) -> Formulas<'a> {
    let mut formulas = assembly.formulas(draft);
    for part in assembly.parts() {
        let Some(data) = view.open_data_by_id::<ModelingModule>(part.data) else {
            continue;
        };
        let step = data.session_data.draft.as_ref().map(|d| &d.item);
        let inputs: Vec<_> = data.persistent.inputs(step).collect();
        let table = data.persistent.parameters();
        for instance in assembly.instances() {
            let instance = match draft {
                Some(DraftItem::Instance(drafted)) if drafted.id == instance.id => drafted,
                _ => instance,
            };
            if instance.source != part.data || instance.overrides.is_empty() {
                continue;
            }
            let mut overridden = table.clone();
            overridden.apply_overrides(&instance.overrides);
            formulas.parts.push(InnerFormulas {
                table: Cow::Owned(overridden),
                inputs: inputs.clone(),
            });
        }
        formulas.parts.push(InnerFormulas {
            table: Cow::Borrowed(table),
            inputs,
        });
    }
    formulas
}

/// The text standing for what an inline part with the parameters `own` reads for `name`, a
/// parameter of the assembly with `outer`.
///
/// The rounded value the part builds with, and one like an area by the names of the part.
#[must_use]
pub fn value_inside(outer: &Parameters, own: &Parameters, name: &str) -> Option<String> {
    expression::parameter_literal(name, &own.scoped(&outer.as_outer()))
}

/// What takes the place of a parameter where it is read.
#[derive(Debug, Clone, Copy)]
enum StandIn<'a> {
    Name(&'a str),
    /// The value the assembly reads.
    Value(&'a str),
}

impl<'a> StandIn<'a> {
    const fn text(self) -> &'a str {
        let (Self::Name(text) | Self::Value(text)) = self;
        text
    }
}

/// The parameters of an assembly, with the parts made in it that read them.
#[derive(Debug, Clone, Copy)]
pub struct ParameterTool<'a> {
    view: &'a ProjectView,
    assembly: &'a Assembly,
    draft: Option<&'a DraftItem>,
}

impl<'a> ParameterTool<'a> {
    /// The parameters of `assembly` in `view`. `draft` is the item open in a dialog, whose
    /// expressions count beside those of the assembly.
    #[must_use]
    pub const fn new(
        view: &'a ProjectView,
        assembly: &'a Assembly,
        draft: Option<&'a DraftItem>,
    ) -> Self {
        Self {
            view,
            assembly,
            draft,
        }
    }

    /// The parameters of `data` in `view` with its open dialog.
    #[must_use]
    pub fn of(view: &'a ProjectView, data: &DataView<'a, AssemblyModule>) -> Self {
        let draft = data.session_data.draft.as_ref();
        Self::new(view, data.persistent, draft.map(|d| &d.draft.item))
    }

    /// Whether `name` in an override of an instance of `part` reads the parameter of the assembly:
    /// the part sits inline and has none of that name.
    #[must_use]
    pub fn overrides_read(&self, part: DataId, name: &str) -> bool {
        self.assembly.parts().iter().any(|p| p.data == part)
            && self
                .view
                .open_data_by_id::<ModelingModule>(part)
                .is_some_and(|part| part.persistent.parameters().iter().all(|p| p.name != name))
    }

    /// Whether `instance` places an inline part without a parameter `name` of its own and has an
    /// override reading `name`.
    fn override_reads(&self, instance: &Instance, name: &str) -> bool {
        let mut set = instance.overrides.values();
        set.any(|e| expression::names(&e.text).iter().any(|n| n == name))
            && self.overrides_read(instance.source, name)
    }

    /// Whether an override of `item`, a placed part, reads the parameter `name`.
    #[must_use]
    pub fn item_override_reads(&self, item: &DraftItem, name: &str) -> bool {
        matches!(item, DraftItem::Instance(instance) if self.override_reads(instance, name))
    }

    /// The instances, joints and patterns reading the parameter `name`, by their numbers or
    /// overrides.
    #[must_use]
    pub fn uses(&self, name: &str) -> Vec<Uuid> {
        let mut uses = self.assembly.parameter_uses(name);
        for instance in self.assembly.instances() {
            if !uses.contains(&instance.id) && self.override_reads(instance, name) {
                uses.push(instance.id);
            }
        }
        uses
    }

    /// The inline parts whose steps or parameters read the parameter `name`.
    #[must_use]
    pub fn reading_parts(&self, name: &str) -> Vec<DataId> {
        reading_parts(self.view, self.assembly, name)
    }

    /// What an inline part with the parameters `own` takes for `to` in place of the parameter
    /// `from`, `None` where `from` has no value.
    fn inside<'t>(&self, from: &str, to: StandIn<'t>, own: &Parameters) -> Option<Cow<'t, str>> {
        match to {
            StandIn::Name(name) => Some(Cow::Borrowed(name)),
            StandIn::Value(_) => {
                value_inside(self.assembly.parameters(), own, from).map(Cow::Owned)
            }
        }
    }

    /// Like [`Self::inside`], for the overrides of `instance`.
    fn inside_overrides<'t>(
        &self,
        from: &str,
        to: StandIn<'t>,
        instance: &Instance,
    ) -> Option<Cow<'t, str>> {
        let part = (self.view).open_data_by_id::<ModelingModule>(instance.source)?;
        let mut own = part.persistent.parameters().clone();
        own.apply_overrides(&instance.overrides);
        self.inside(from, to, &own)
    }

    /// Whether the assembly, its overrides and the inline parts reading the parameter `from` may
    /// take `to` in its place, open dialogs included, none of their expressions getting too long.
    fn may_replace(&self, from: &str, to: StandIn<'_>) -> bool {
        let (drafted, numbers) = match self.draft {
            Some(DraftItem::Instance(instance)) => (Some(instance), Some(&instance.expressions)),
            Some(DraftItem::Joint(joint)) => (None, Some(&joint.expressions)),
            Some(DraftItem::Pattern(pattern)) => (None, Some(&pattern.expressions)),
            Some(DraftItem::Explosion(_) | DraftItem::MotionLink(_)) | None => (None, None),
        };
        let mut overridden = (self.assembly.instances().iter().chain(drafted))
            .filter(|instance| self.override_reads(instance, from));
        let numbers = numbers.into_iter().flat_map(Expressions::iter);
        let numbers = numbers.map(|(_, expression)| expression.text.as_str());
        self.assembly.may_replace_parameter(from, to.text())
            && expression::may_replace(numbers, from, to.text())
            && overridden.all(|instance| {
                let to = self.inside_overrides(from, to, instance);
                to.is_none_or(|to| may_take(instance, from, &to))
            })
            && self
                .reading_parts(from)
                .into_iter()
                .filter_map(|part| self.view.open_data_by_id::<ModelingModule>(part))
                .all(|part| {
                    let Some(to) = self.inside(from, to, part.persistent.parameters()) else {
                        return true;
                    };
                    let draft = part.session_data.draft.as_ref();
                    part.persistent.may_replace_parameter(from, &to)
                        && draft.is_none_or(|draft| draft.item.may_replace_parameter(from, &to))
                })
    }

    /// Why the parameter `from` can't be named `to`, a name no other one of the assembly has.
    #[must_use]
    pub fn rename_refusal(&self, from: &str, to: &str) -> Option<RenameRefusal> {
        if from == to {
            return None;
        }
        if !self.may_replace(from, StandIn::Name(to)) {
            return Some(RenameRefusal::TooLong(from.to_owned()));
        }
        let overridden = self.assembly.instances().iter();
        let overridden = overridden
            .filter(|instance| self.override_reads(instance, from))
            .map(|instance| instance.source);
        let mut reading = self.reading_parts(from).into_iter().chain(overridden);
        let part = reading.find(|data| {
            let part = self.view.open_data_by_id::<ModelingModule>(*data);
            part.is_some_and(|part| part.persistent.parameters().iter().any(|p| p.name == to))
        })?;
        Some(RenameRefusal::PartsOwn {
            part: source_name(self.view, part),
            name: to.to_owned(),
        })
    }

    /// The expression to store for `parameter` as typed into its row, which older steps read as
    /// it is meant, and what to say about it.
    #[must_use]
    pub fn fitted(&self, parameter: &Parameter) -> Fitted {
        formulas(self.view, self.assembly, self.draft).fitting(parameter)
    }

    /// Adds or changes the parameter `set`, then renames the parameter `renamed.0` to `renamed.1`
    /// wherever it is read. The value and a new name are up to the caller, who checks a typed row.
    ///
    /// # Errors
    /// When the renamed one can't have its name.
    pub fn save(
        &self,
        set: Option<Parameter>,
        renamed: Option<(String, String)>,
    ) -> Result<HostWrites, RenameRefusal> {
        let refusal = renamed.as_ref();
        if let Some(refusal) = refusal.and_then(|(from, to)| self.rename_refusal(from, to)) {
            return Err(refusal);
        }
        let mut writes = HostWrites::default();
        let set = set.map(AssemblyTransaction::SetParameter);
        let Some((from, to)) = renamed else {
            self.settle(&mut writes, set.into_iter().collect());
            return Ok(writes);
        };
        let rename = AssemblyTransaction::RenameParameter {
            from: from.clone(),
            to: to.clone(),
        };
        self.settle(&mut writes, set.into_iter().chain([rename]).collect());
        self.rewrite_uses(&mut writes, &from, StandIn::Name(&to));
        Ok(writes)
    }

    /// Adds the parameter `name` from a number field that is about to read it. Nothing read the
    /// name before that has to follow, unlike with [`Self::save`].
    #[must_use]
    pub fn create(name: String, expression: Expression) -> Writes {
        let mut writes = Writes::new();
        writes.persistent(AssemblyTransaction::SetParameter(Parameter {
            id: Uuid::new_v4(),
            name,
            expression,
        }));
        writes
    }

    /// The value [`Self::delete`] puts where the assembly used the parameter `name`, `None` for
    /// one without a value. Its parts take [`value_inside`].
    ///
    /// # Errors
    /// When an expression would get too long with the value in it, or a sketch reading it has no
    /// solution.
    pub fn stand_in(&self, name: &str) -> Result<Option<String>, Stays> {
        let value = expression::parameter_literal(name, self.assembly.parameters());
        let stays = |value: &String| {
            expression::check_name(value).is_err() || !self.may_replace(name, StandIn::Value(value))
        };
        if value.as_ref().is_some_and(stays) {
            return Err(Stays::TooLong(name.to_owned()));
        }
        let unsolved = |value: &String| {
            let mut parts = self.assembly.parts().iter().map(|part| part.data);
            parts.find(|part| {
                let part = self.view.open_data_by_id::<ModelingModule>(*part);
                part.is_some_and(|part| {
                    let own = part.persistent.parameters();
                    let value = self.inside(name, StandIn::Value(value), own);
                    value.is_some_and(|value| part.persistent.unsolved_without_outer(name, &value))
                })
            })
        };
        if let Some(part) = value.as_ref().and_then(unsolved) {
            return Err(Stays::Unsolved {
                name: name.to_owned(),
                part: source_name(self.view, part),
            });
        }
        Ok(value)
    }

    /// Deletes the parameter `name`, putting its value where it was used. One without a value
    /// leaves its uses unresolved.
    ///
    /// # Errors
    /// When [`Self::stand_in`] refuses it.
    pub fn delete(&self, name: &str) -> Result<HostWrites, Stays> {
        let value = self.stand_in(name)?;
        let mut writes = HostWrites::default();
        let delete = AssemblyTransaction::DeleteParameter {
            name: name.to_owned(),
            value: value.clone(),
        };
        self.settle(&mut writes, vec![delete]);
        if let Some(value) = value {
            // The deletion puts the value into the numbers of the assembly alone.
            for parameter in self.assembly.parameters().iter() {
                if let Some(expression) = parameter.expression.replaced(name, &value) {
                    writes.assembly(AssemblyTransaction::SetParameter(Parameter {
                        expression,
                        ..parameter.clone()
                    }));
                }
            }
            self.rewrite_uses(&mut writes, name, StandIn::Value(&value));
        }
        Ok(writes)
    }

    /// Writes `changes`, and in the inline parts what lets the copies in their sketches follow the
    /// parameters these set.
    fn settle(&self, writes: &mut HostWrites, changes: Vec<AssemblyTransaction>) {
        let mut parameters = self.assembly.parameters().clone();
        let mut set = Vec::new();
        for change in changes {
            if let AssemblyTransaction::SetParameter(parameter) = &change {
                parameters.set(parameter.clone());
                set.push(parameter.name.clone());
            }
            writes.assembly(change);
        }
        let read = set.iter().flat_map(|name| parameters.readers(name));
        let read: Vec<String> = read.collect();
        for part in self.assembly.parts() {
            let Some(data) = self.view.open_data_by_id::<ModelingModule>(part.data) else {
                continue;
            };
            for change in data.persistent.settled_for_outer(&read) {
                writes.part(part.data, change);
            }
        }
    }

    /// Writes `to` in place of the parameter `from` into the overrides reading it and into the
    /// inline parts, as [`written_into`] says, with the open drafts of those that do.
    fn rewrite_uses(&self, writes: &mut HostWrites, from: &str, to: StandIn<'_>) {
        for instance in self.assembly.instances() {
            if !self.override_reads(instance, from) {
                continue;
            }
            let to = self.inside_overrides(from, to, instance);
            if let Some(edit) = to.and_then(|to| rewritten(instance, from, &to)) {
                writes.assembly(edit);
            }
        }
        let reading = self.reading_parts(from);
        for data in self.assembly.parts().iter().map(|part| part.data) {
            let Some(part) = self.view.open_data_by_id::<ModelingModule>(data) else {
                continue;
            };
            let Some(to) = self.inside(from, to, part.persistent.parameters()) else {
                continue;
            };
            // The caller has refused what this has no answer for.
            let changes = written_into(part.persistent, from, &to).unwrap_or_default();
            for change in changes {
                writes.part(data, change);
            }
            if reading.contains(&data) && part.session_data.draft.is_some() {
                let change = PartSessionChange::ReplaceParameter {
                    from: from.to_owned(),
                    to: to.into_owned(),
                };
                writes.part_session(data, change);
            }
        }
    }
}
