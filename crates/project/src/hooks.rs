//! Optional module hooks the history rules read: field writes, histories taken by args, the
//! remap of references in a copy, and project wide data.

use crate::branch::BranchId;
use crate::history::LogKey;
use crate::module_data::{
    DataTransactionArgs, ErasedData, ErasedDataTransactionArgs, ModuleId, ModuleRegistry,
};
use crate::DataId;
use module::{DataSection, Module};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// One field a transaction sets, as its module names it, with the value it stores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldWrite {
    pub target: Value,
    pub value: Value,
}

/// Modules whose transactions set fields that competing writers can disagree on.
pub trait FieldWrites: Module {
    /// The fields `args` sets, each with the value it stores, in the order it sets them.
    fn field_writes(args: &<Self::PersistentData as DataSection>::Args) -> Vec<FieldWrite>;
    /// The args that set `target` to `value`, `None` when the module can not write it.
    fn write_field(
        target: &Value,
        value: &Value,
    ) -> Option<<Self::PersistentData as DataSection>::Args>;
    /// The value `target` holds in `data`.
    fn field_value(data: &Self::PersistentData, target: &Value) -> Option<Value>;
}

/// A history a transaction reads, such as that of a part an assembly keeps as it was.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TakenHistory {
    pub branch: BranchId,
    /// The heads of the history, in key order.
    pub taken: Vec<LogKey>,
}

/// Modules whose transactions read another branch at a history they took.
pub trait TakesHistories: Module {
    fn histories(args: &<Self::PersistentData as DataSection>::Args) -> Vec<TakenHistory>;
    /// Hands `rename` the keys of every history [`Self::histories`] finds in `args`, for a copy
    /// of the project that numbers its clocks anew.
    fn rename_keys(
        args: &mut <Self::PersistentData as DataSection>::Args,
        rename: &mut dyn FnMut(&mut Vec<LogKey>),
    );
    /// The versions `data` keeps of other data, which a view holds under their [`crate::kept_id`].
    /// [`DataReferences`](crate::DataReferences) names those ids and [`RemapReferences`] leaves
    /// what a version is kept of alone.
    fn kept(_data: &Self::PersistentData) -> Vec<(DataId, TakenHistory)> {
        Vec::new()
    }
}

/// Modules whose persistent data refers to other data, which a copy of a document remaps.
pub trait RemapReferences: Module {
    /// Points the references of `data` to data `map` names at their copies.
    fn remap(data: &mut Self::PersistentData, map: &HashMap<DataId, DataId>);
}

pub type FieldWritesFn = fn(&ErasedDataTransactionArgs) -> Vec<FieldWrite>;
pub type WriteFieldFn = fn(&Value, &Value) -> Option<ErasedDataTransactionArgs>;
pub type FieldValueFn = fn(&ErasedData, &Value) -> Option<Value>;
pub type TakenFn = fn(&ErasedDataTransactionArgs) -> Vec<TakenHistory>;
pub type RenameKeysFn = fn(&mut ErasedDataTransactionArgs, &mut dyn FnMut(&mut Vec<LogKey>));
pub type KeptFn = fn(&ErasedData) -> Vec<(DataId, TakenHistory)>;
pub type RemapFn = fn(&mut ErasedData, &HashMap<DataId, DataId>);

/// The hooks a module was registered with.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hooks {
    pub project_wide: bool,
    pub field_writes: Option<(FieldWritesFn, WriteFieldFn, FieldValueFn)>,
    pub taken: Option<TakenFn>,
    pub rename_keys: Option<RenameKeysFn>,
    pub kept: Option<KeptFn>,
    pub remap: Option<RemapFn>,
}

/// The hooks of a module that replay reads, to tell whether two registries replay alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayHooks {
    project_wide: bool,
    /// The address of the remap. The same remap at two addresses only costs a replay.
    remap: Option<usize>,
}

impl Hooks {
    pub fn of_replay(&self) -> ReplayHooks {
        ReplayHooks {
            project_wide: self.project_wide,
            remap: self.remap.map(|remap| remap as usize),
        }
    }
}

impl ModuleRegistry {
    fn hooks_mut<M: Module>(&mut self) -> &mut Hooks
    where
        M::PersistentData: for<'de> serde::Deserialize<'de>,
    {
        if !self.0.contains_key(&ModuleId::from_module::<M>()) {
            self.register::<M>();
        }
        &mut self
            .0
            .get_mut(&ModuleId::from_module::<M>())
            .expect("registered above")
            .hooks
    }

    /// Registers `M` with its field writes, which the review of competing writes reads.
    pub fn register_field_writes<M: FieldWrites>(&mut self)
    where
        M::PersistentData: for<'de> serde::Deserialize<'de>,
    {
        self.hooks_mut::<M>().field_writes = Some((
            |args| {
                args.downcast_ref::<M>()
                    .map_or_else(Vec::new, |args| M::field_writes(&args.0))
            },
            |target, value| {
                M::write_field(target, value)
                    .map(|args| ErasedDataTransactionArgs::from(DataTransactionArgs::<M>(args)))
            },
            |data, target| M::field_value(&data.downcast_ref::<M>()?.persistent, target),
        ));
    }

    /// Registers `M` with the histories its transactions take, which receiving checks, and the
    /// versions its data keeps, which views hold.
    pub fn register_taken<M: TakesHistories>(&mut self)
    where
        M::PersistentData: for<'de> serde::Deserialize<'de>,
    {
        let hooks = self.hooks_mut::<M>();
        hooks.taken = Some(|args| {
            args.downcast_ref::<M>()
                .map_or_else(Vec::new, |args| M::histories(&args.0))
        });
        hooks.rename_keys = Some(|args, rename| {
            if let Some(args) = args.downcast_mut::<M>() {
                M::rename_keys(&mut args.0, rename);
            }
        });
        hooks.kept = Some(|data| {
            data.downcast_ref::<M>()
                .map_or_else(Vec::new, |data| M::kept(&data.persistent))
        });
    }

    /// Registers `M` with the remap of its references for a copy of a document.
    pub fn register_remap<M: RemapReferences>(&mut self)
    where
        M::PersistentData: for<'de> serde::Deserialize<'de>,
    {
        self.hooks_mut::<M>().remap = Some(|data, map| {
            if let Some(data) = data.downcast_mut::<M>() {
                M::remap(&mut data.persistent, map);
            }
        });
    }

    /// Registers `M` as a module of project wide data, which every branch shows alike. A module
    /// can never stop or start being project wide once files hold its data.
    pub fn register_project_wide<M: Module>(&mut self)
    where
        M::PersistentData: for<'de> serde::Deserialize<'de>,
    {
        self.hooks_mut::<M>().project_wide = true;
    }

    pub(crate) fn hooks(&self, module: ModuleId) -> Hooks {
        self.0
            .get(&module)
            .map_or_else(Hooks::default, |entry| entry.hooks)
    }
}
