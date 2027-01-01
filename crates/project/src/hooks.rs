//! Optional module hooks the history rules read: field writes, the objects an edit needs,
//! histories taken by args, the remap of references in a copy, what writes a state into another
//! project, and project wide data.

use crate::branch::BranchId;
use crate::history::LogKey;
use crate::module_data::{
    DataTransactionArgs, ErasedData, ErasedDataTransactionArgs, ModuleId, ModuleRegistry,
};
use crate::{AttachmentId, DataId};
use module::{DataSection, Module};
use serde_json::Value;
use std::any::TypeId;
use std::collections::{BTreeMap, HashMap};

/// One field a transaction sets, as its module names it, with the value it stores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldWrite {
    pub target: Value,
    pub value: Value,
}

/// Modules whose transactions set fields that competing writers can disagree on.
pub trait FieldWrites: Module {
    /// The fields `args` sets, each with the value it stores, in the order it sets them. Null
    /// is a write that names no value, which another one of the same entry stands in for.
    fn field_writes(args: &<Self::PersistentData as DataSection>::Args) -> Vec<FieldWrite>;
    /// Whether `args` writes its fields as a whole, those its writer left alone among them, such
    /// as the numbers of a placement moved along one axis. A number written so has no effect on
    /// a field that holds an expression.
    #[must_use]
    fn writes_whole(_args: &<Self::PersistentData as DataSection>::Args) -> bool {
        false
    }
    /// The fields `args` sets without naming them, such as the parameters a whole table leaves out:
    /// what all their targets hold, with the value each gets. Goes with [`FieldWrites::writes_whole`].
    #[must_use]
    fn clears(_args: &<Self::PersistentData as DataSection>::Args) -> Option<FieldWrite> {
        None
    }
    /// The args that set `target` of `data` to `value`, `None` when the module can not write it.
    fn write_field(
        data: &Self::PersistentData,
        target: &Value,
        value: &Value,
    ) -> Option<<Self::PersistentData as DataSection>::Args>;
    /// The value `target` holds in `data`, `None` when `data` has no such field. `written` is a
    /// value some write of the field stores.
    fn field_value(data: &Self::PersistentData, target: &Value, written: &Value) -> Option<Value>;
    /// Whether `data` works out what `target` stands at from other fields, such as the place of a
    /// part its joints hold. The review asks nothing about the values stored in it.
    #[must_use]
    fn is_worked_out(_data: &Self::PersistentData, _target: &Value) -> bool {
        false
    }
    /// The fields whose value `args` changes a part of, such as the type of a chamfer for its
    /// second size. Such a change competes with a write that takes the part away, and the review
    /// passes null as its value to [`FieldWrites::same_value`].
    #[must_use]
    fn touches(_args: &<Self::PersistentData as DataSection>::Args) -> Vec<Value> {
        Vec::new()
    }
    /// Whether `args`, written after `target` was set, changed what came with that value, such as
    /// the angle typed after a switch to a circular pattern.
    #[must_use]
    fn goes_along(_target: &Value, _args: &<Self::PersistentData as DataSection>::Args) -> bool {
        false
    }
    /// What applies after [`FieldWrites::write_field`] so that `target` of `data` holds all the
    /// branch of `value` had. `along` holds what [`FieldWrites::goes_along`] told of that branch,
    /// in the order it was written, and `chosen` the fields of `data` a choice settled before this
    /// one, with the value it took.
    fn write_rest(
        _data: &Self::PersistentData,
        _target: &Value,
        _value: &Value,
        _along: &[<Self::PersistentData as DataSection>::Args],
        _chosen: &[FieldWrite],
    ) -> Vec<<Self::PersistentData as DataSection>::Args> {
        Vec::new()
    }
    /// Whether two values of the field `target` of `data` are the same input, such as two that
    /// differ only in what another field holds.
    #[must_use]
    fn same_value(_data: &Self::PersistentData, _target: &Value, a: &Value, b: &Value) -> bool {
        a == b
    }
}

/// How an object a transaction takes went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Went<A> {
    /// It got another name or place, which stands in for it.
    To(Value),
    /// It is gone with what it held.
    Whole,
    /// It is gone and what it held stays, with the transactions that put it back around that.
    /// None when nothing can.
    Alone(Vec<A>),
}

/// An object a transaction takes, with how it went.
pub type TakenObject<A> = (Value, Went<A>);

/// The transactions that apply before and after one that sets or removes an object which went
/// alone.
pub type Around<A> = (Vec<A>, Vec<A>);

/// Where a transaction writes a text with names in it, and the text.
pub type TextAt = (Value, Value);

/// An object a transaction puts at a place in an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Put {
    /// The place it goes to, named by what comes after it.
    pub at: Value,
    /// The place right before the object.
    pub object: Value,
    /// The place right after the object where it stands in the data now.
    pub next: Value,
}

/// What a transaction does to the name of an object that others name by it, such as a
/// parameter. The name can go to another object later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Naming {
    /// Sets the object, or makes one of that name when there is none.
    Sets(String),
    Renames {
        from: String,
        to: String,
    },
    /// Removes the object, with what it puts where the name was used.
    Drops {
        name: String,
        left: Option<Value>,
    },
}

impl Naming {
    /// The name its writer knew the object by.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Sets(name) | Self::Renames { from: name, .. } | Self::Drops { name, .. } => name,
        }
    }
}

/// What a name means now to someone who knew an object by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StandIn {
    /// The object has this name.
    Name(String),
    /// The object is gone and this was put where its name was used, as [`Naming::Drops`] had it.
    Left(Value),
    /// Like [`StandIn::Left`], by the transaction that applies now.
    Leaves(Value),
    /// The object is gone and nothing was put where its name was used.
    Nothing,
}

/// What stands in for each name that means something else now.
pub type StandIns = BTreeMap<String, StandIn>;

/// What a transaction becomes when the place it names moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Followed<A> {
    /// It does not name the place.
    Same,
    /// It means the place where that object went.
    As(A),
    /// The object it moves already stands in for the place, which it names as this does.
    Stays(A),
}

/// An object with the transactions that remove what is built on it.
pub type BuiltOn<A> = (Value, Vec<A>);

/// Modules whose transactions edit objects inside their data, such as a step, a sketch point or
/// a parameter, which a writer who had not seen the edit can remove, move or rename.
///
/// An object is named by any JSON value the module picks. An object whose name holds every field
/// of another's is a part of it, such as a sketch point of its step.
pub trait EditsObjects: Module {
    /// The objects `args` edits, which must exist for it to take effect, a whole before its
    /// parts.
    fn edits(args: &<Self::PersistentData as DataSection>::Args) -> Vec<Value>;
    /// Whether `object` exists in `data`.
    fn exists(data: &Self::PersistentData, object: &Value) -> bool;
    /// The objects `args` changes when they exist and adds when they don't.
    fn sets(_args: &<Self::PersistentData as DataSection>::Args) -> Vec<Value> {
        Vec::new()
    }
    /// The objects `args` adds, without those it sets.
    fn adds(_args: &<Self::PersistentData as DataSection>::Args) -> Vec<Value> {
        Vec::new()
    }
    /// The objects `args` removes.
    fn drops(_args: &<Self::PersistentData as DataSection>::Args) -> Vec<Value> {
        Vec::new()
    }
    /// Those of [`EditsObjects::drops`] that go alone, while what they hold stays.
    fn releases(_args: &<Self::PersistentData as DataSection>::Args) -> Vec<Value> {
        Vec::new()
    }
    /// The places `args` moves along with the object they are named by.
    fn moves(_args: &<Self::PersistentData as DataSection>::Args) -> Vec<Value> {
        Vec::new()
    }
    /// Whether an object `data` has can be gone once `args` applied to it, also one that goes
    /// along with what it was made of.
    fn removes(
        _data: &Self::PersistentData,
        _args: &<Self::PersistentData as DataSection>::Args,
    ) -> bool {
        true
    }
    /// The objects of `data` another transaction can name to set or to follow, with how each went
    /// once `args` applied to it. One that went to no other place counts only when it is gone
    /// then.
    fn takes(
        _data: &Self::PersistentData,
        _args: &<Self::PersistentData as DataSection>::Args,
    ) -> Vec<TakenObject<<Self::PersistentData as DataSection>::Args>> {
        Vec::new()
    }
    /// What applies around `args`, which sets or removes an object that went alone, so that it
    /// has the effect it has when it applies first and the object goes after it. `back` puts
    /// the object back, or the parts of it that went alone. None when `args` stays without
    /// effect.
    fn put_back(
        _data: &Self::PersistentData,
        _args: &<Self::PersistentData as DataSection>::Args,
        _back: &[<Self::PersistentData as DataSection>::Args],
    ) -> Option<Around<<Self::PersistentData as DataSection>::Args>> {
        None
    }
    /// The place `args` puts an object at in an order that others name places in.
    fn puts(
        _data: &Self::PersistentData,
        _args: &<Self::PersistentData as DataSection>::Args,
    ) -> Option<Put> {
        None
    }
    /// The transactions that remove the object `args` sets with everything it is made of, once
    /// its whole entry applied though the object is gone. None when `args` has no effect without
    /// the object.
    fn removal(
        _args: &<Self::PersistentData as DataSection>::Args,
    ) -> Vec<<Self::PersistentData as DataSection>::Args> {
        Vec::new()
    }
    /// The objects `args` builds on, each with the transactions that remove what is built on it.
    /// They apply when it is still gone once the whole entry applied.
    fn builds_on(
        _args: &<Self::PersistentData as DataSection>::Args,
    ) -> Vec<BuiltOn<<Self::PersistentData as DataSection>::Args>> {
        Vec::new()
    }
    /// What `args` does to a name.
    fn naming(_args: &<Self::PersistentData as DataSection>::Args) -> Option<Naming> {
        None
    }
    /// Every name `args` mentions, as the name it sets, renames or drops or inside a text.
    fn names(_args: &<Self::PersistentData as DataSection>::Args) -> Vec<String> {
        Vec::new()
    }
    /// The names in `data`.
    fn named(_data: &Self::PersistentData) -> Vec<String> {
        Vec::new()
    }
    /// The object of the name `name`.
    #[must_use]
    fn object_named(_name: &str) -> Value {
        Value::Null
    }
    /// The next name to try for an object whose name `name` another one has.
    #[must_use]
    fn next_name(name: &str) -> String {
        format!("{name}_2")
    }
    /// The transaction that removes the object of the name `name` and leaves its uses.
    #[must_use]
    fn unname(_name: &str) -> Option<<Self::PersistentData as DataSection>::Args> {
        None
    }
    /// Where `args` writes a text that can hold names, with that text. The text of a named
    /// object is at the object itself.
    fn text(_args: &<Self::PersistentData as DataSection>::Args) -> Option<TextAt> {
        None
    }
    /// The transactions that write every text with names in `data` as it is.
    fn texts(_data: &Self::PersistentData) -> Vec<<Self::PersistentData as DataSection>::Args> {
        Vec::new()
    }
    /// `args` with the names it mentions as `now` has them.
    fn follow_names(
        args: &<Self::PersistentData as DataSection>::Args,
        _now: &StandIns,
    ) -> <Self::PersistentData as DataSection>::Args {
        args.clone()
    }
    /// What a transaction left where a name was used, with the names in it as `now` has them.
    #[must_use]
    fn follow_left(left: &Value, _now: &StandIns) -> Value {
        left.clone()
    }
    /// `args` once the place it names `from` is `to`.
    fn follow(
        _args: &<Self::PersistentData as DataSection>::Args,
        _from: &Value,
        _to: &Value,
    ) -> Followed<<Self::PersistentData as DataSection>::Args> {
        Followed::Same
    }
}

/// Modules whose data holds parts a solve places together, such as a sketch, which it leaves in
/// the wrong place when its transactions were written apart.
pub trait SolvesParts: Module {
    /// What `args` changes that a solve reads or places, whatever data it applies to.
    fn changes(args: &<Self::PersistentData as DataSection>::Args) -> Vec<Value>;
    /// The parts of `data` that `args` changes, each with what an entry written apart from it
    /// changes when the part needs another solve, as [`SolvesParts::changes`] names it.
    /// `rewritten` tells that a repair made `args` of what their writer wrote.
    fn solved(
        data: &Self::PersistentData,
        args: &<Self::PersistentData as DataSection>::Args,
        rewritten: bool,
    ) -> Vec<(Value, Vec<Value>)>;
    /// Marks `part` of `data` so that whoever builds it solves it again.
    fn solve_again(data: &mut Self::PersistentData, part: &Value);
    /// Whether `part` of `data` has the mark.
    fn solves_again(data: &Self::PersistentData, part: &Value) -> bool;
}

/// A history a transaction reads, such as the source of a pin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakenHistory {
    pub branch: BranchId,
    /// The heads of the history, in key order.
    pub taken: Vec<LogKey>,
}

/// Modules whose transactions read another branch at a history they took.
pub trait TakesHistories: Module {
    fn histories(args: &<Self::PersistentData as DataSection>::Args) -> Vec<TakenHistory>;
}

/// Modules whose persistent data refers to other data, which a copy of a document remaps.
pub trait RemapReferences: Module {
    /// Points the references of `data` to data `map` names at their copies.
    fn remap(data: &mut Self::PersistentData, map: &HashMap<DataId, DataId>);
}

/// Modules whose persistent data a copy in another project is written from, by the transactions a
/// user could have made it with. What another project can't hold is left out before.
pub trait WritesState: Module {
    /// Changes `data` to what a copy holds of it, such as without what was deleted. `own` is the
    /// data the copy of its document gets, the only ones it may call its own.
    ///
    /// # Errors
    /// Returns the name of an object of `data` that no transaction can write as it is.
    fn settle(_data: &mut Self::PersistentData, _own: &[DataId]) -> Result<(), String> {
        Ok(())
    }
    /// The files `data` names.
    #[must_use]
    fn files(_data: &Self::PersistentData) -> Vec<AttachmentId> {
        Vec::new()
    }
    /// Other data `data` still names without reading it, which stays behind.
    #[must_use]
    fn left_behind(_data: &Self::PersistentData) -> Vec<DataId> {
        Vec::new()
    }
    /// The transactions that make `data` of the default.
    fn writes(data: &Self::PersistentData) -> Vec<<Self::PersistentData as DataSection>::Args>;
}

/// The hooks of [`FieldWrites`].
#[derive(Clone, Copy, Debug)]
pub struct FieldHooks {
    pub writes: fn(&ErasedDataTransactionArgs) -> Vec<FieldWrite>,
    pub whole: fn(&ErasedDataTransactionArgs) -> bool,
    pub clears: fn(&ErasedDataTransactionArgs) -> Option<FieldWrite>,
    pub write: fn(&ErasedData, &Value, &Value) -> Option<ErasedDataTransactionArgs>,
    pub value: fn(&ErasedData, &Value, &Value) -> Option<Value>,
    pub same: fn(&ErasedData, &Value, &Value, &Value) -> bool,
    pub worked_out: fn(&ErasedData, &Value) -> bool,
    pub touches: ObjectsFn,
    pub goes_along: fn(&Value, &ErasedDataTransactionArgs) -> bool,
    pub rest: RestFn,
}

pub type ObjectsFn = fn(&ErasedDataTransactionArgs) -> Vec<Value>;
pub type RestFn = fn(
    &ErasedData,
    &Value,
    &Value,
    &[ErasedDataTransactionArgs],
    &[FieldWrite],
) -> Vec<ErasedDataTransactionArgs>;
pub type TakenFn = fn(&ErasedDataTransactionArgs) -> Vec<TakenHistory>;
pub type PutBackFn = fn(
    &ErasedData,
    &ErasedDataTransactionArgs,
    &[ErasedDataTransactionArgs],
) -> Option<Around<ErasedDataTransactionArgs>>;
pub type SolvedFn = fn(&ErasedData, &ErasedDataTransactionArgs, bool) -> Vec<(Value, Vec<Value>)>;
pub type RemapFn = fn(&mut ErasedData, &HashMap<DataId, DataId>);

/// The hooks of [`EditsObjects`].
#[derive(Clone, Copy, Debug)]
pub struct ObjectHooks {
    /// The module they are of.
    pub of: TypeId,
    pub edits: ObjectsFn,
    pub sets: ObjectsFn,
    pub adds: ObjectsFn,
    pub drops: ObjectsFn,
    pub releases: ObjectsFn,
    pub moves: ObjectsFn,
    pub exists: fn(&ErasedData, &Value) -> bool,
    pub removes: fn(&ErasedData, &ErasedDataTransactionArgs) -> bool,
    pub takes:
        fn(&ErasedData, &ErasedDataTransactionArgs) -> Vec<TakenObject<ErasedDataTransactionArgs>>,
    pub put_back: PutBackFn,
    pub puts: fn(&ErasedData, &ErasedDataTransactionArgs) -> Option<Put>,
    pub removal: fn(&ErasedDataTransactionArgs) -> Vec<ErasedDataTransactionArgs>,
    pub builds_on: fn(&ErasedDataTransactionArgs) -> Vec<BuiltOn<ErasedDataTransactionArgs>>,
    pub naming: fn(&ErasedDataTransactionArgs) -> Option<Naming>,
    pub names: fn(&ErasedDataTransactionArgs) -> Vec<String>,
    pub named: fn(&ErasedData) -> Vec<String>,
    pub object_named: fn(&str) -> Value,
    pub next_name: fn(&str) -> String,
    pub unname: fn(&str) -> Option<ErasedDataTransactionArgs>,
    pub text: fn(&ErasedDataTransactionArgs) -> Option<TextAt>,
    pub texts: fn(&ErasedData) -> Vec<ErasedDataTransactionArgs>,
    pub follow_names: fn(&ErasedDataTransactionArgs, &StandIns) -> ErasedDataTransactionArgs,
    pub follow_left: fn(&Value, &StandIns) -> Value,
    pub follow:
        fn(&ErasedDataTransactionArgs, &Value, &Value) -> Followed<ErasedDataTransactionArgs>,
}

/// The hooks of [`SolvesParts`].
#[derive(Clone, Copy, Debug)]
pub struct SolveHooks {
    /// The module they are of.
    pub of: TypeId,
    pub changes: ObjectsFn,
    pub solved: SolvedFn,
    pub solve_again: fn(&mut ErasedData, &Value),
    pub solves_again: fn(&ErasedData, &Value) -> bool,
}

/// The hooks of [`WritesState`].
#[derive(Clone, Copy, Debug)]
pub struct StateHooks {
    pub settle: fn(&mut ErasedData, &[DataId]) -> Result<(), String>,
    pub files: fn(&ErasedData) -> Vec<AttachmentId>,
    pub left_behind: fn(&ErasedData) -> Vec<DataId>,
    pub writes: fn(&ErasedData) -> Vec<ErasedDataTransactionArgs>,
}

/// The hooks a module was registered with.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hooks {
    pub project_wide: bool,
    pub fields: Option<FieldHooks>,
    pub objects: Option<ObjectHooks>,
    pub solves: Option<SolveHooks>,
    pub taken: Option<TakenFn>,
    pub remap: Option<RemapFn>,
    pub state: Option<StateHooks>,
}

/// The hooks of a module that replay reads, to tell whether two registries replay alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayHooks {
    project_wide: bool,
    /// The module whose [`EditsObjects`] it is.
    objects: Option<TypeId>,
    /// The module whose [`SolvesParts`] it is.
    solves: Option<TypeId>,
    /// The address of the remap. The same remap at two addresses only costs a replay.
    remap: Option<usize>,
}

impl Hooks {
    pub fn of_replay(&self) -> ReplayHooks {
        ReplayHooks {
            project_wide: self.project_wide,
            objects: self.objects.map(|objects| objects.of),
            solves: self.solves.map(|solves| solves.of),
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
        self.hooks_mut::<M>().fields = Some(FieldHooks {
            writes: |args| {
                args.downcast_ref::<M>()
                    .map_or_else(Vec::new, |args| M::field_writes(&args.0))
            },
            whole: |args| {
                args.downcast_ref::<M>()
                    .is_some_and(|args| M::writes_whole(&args.0))
            },
            clears: |args| M::clears(&args.downcast_ref::<M>()?.0),
            write: |data, target, value| {
                M::write_field(&data.downcast_ref::<M>()?.persistent, target, value)
                    .map(|args| ErasedDataTransactionArgs::from(DataTransactionArgs::<M>(args)))
            },
            value: |data, target, written| {
                M::field_value(&data.downcast_ref::<M>()?.persistent, target, written)
            },
            same: |data, target, a, b| {
                data.downcast_ref::<M>()
                    .is_some_and(|data| M::same_value(&data.persistent, target, a, b))
            },
            worked_out: |data, target| {
                data.downcast_ref::<M>()
                    .is_some_and(|data| M::is_worked_out(&data.persistent, target))
            },
            touches: |args| {
                args.downcast_ref::<M>()
                    .map_or_else(Vec::new, |args| M::touches(&args.0))
            },
            goes_along: |target, args| {
                args.downcast_ref::<M>()
                    .is_some_and(|args| M::goes_along(target, &args.0))
            },
            rest: |data, target, value, along, chosen| {
                let Some(data) = data.downcast_ref::<M>() else {
                    return Vec::new();
                };
                let along = along.iter().filter_map(|args| args.downcast_ref::<M>());
                let along: Vec<_> = along.map(|args| args.0.clone()).collect();
                let rest = M::write_rest(&data.persistent, target, value, &along, chosen);
                rest.into_iter()
                    .map(|args| DataTransactionArgs::<M>(args).into())
                    .collect()
            },
        });
    }

    /// Registers `M` with the objects its transactions edit, which the repairs read.
    pub fn register_edits_objects<M: EditsObjects>(&mut self)
    where
        M::PersistentData: for<'de> serde::Deserialize<'de>,
    {
        fn read<M: Module, T: Default>(
            args: &ErasedDataTransactionArgs,
            read: impl FnOnce(&<M::PersistentData as DataSection>::Args) -> T,
        ) -> T {
            args.downcast_ref::<M>()
                .map_or_else(T::default, |args| read(&args.0))
        }
        type Args<M> = <<M as Module>::PersistentData as DataSection>::Args;
        fn erase<M: Module>(args: Args<M>) -> ErasedDataTransactionArgs {
            DataTransactionArgs::<M>(args).into()
        }
        fn erase_all<M: Module>(all: Vec<Args<M>>) -> Vec<ErasedDataTransactionArgs> {
            all.into_iter().map(erase::<M>).collect()
        }
        self.hooks_mut::<M>().objects = Some(ObjectHooks {
            of: TypeId::of::<M>(),
            edits: |args| read::<M, _>(args, M::edits),
            sets: |args| read::<M, _>(args, M::sets),
            adds: |args| read::<M, _>(args, M::adds),
            drops: |args| read::<M, _>(args, M::drops),
            releases: |args| read::<M, _>(args, M::releases),
            moves: |args| read::<M, _>(args, M::moves),
            exists: |data, object| {
                data.downcast_ref::<M>()
                    .is_none_or(|data| M::exists(&data.persistent, object))
            },
            removes: |data, args| {
                let removes = data.downcast_ref::<M>().zip(args.downcast_ref::<M>());
                removes.is_none_or(|(data, args)| M::removes(&data.persistent, &args.0))
            },
            takes: |data, args| {
                let Some(data) = data.downcast_ref::<M>() else {
                    return Vec::new();
                };
                let takes = read::<M, _>(args, |args| M::takes(&data.persistent, args));
                let erased = takes.into_iter().map(|(object, went)| {
                    let went = match went {
                        Went::To(now) => Went::To(now),
                        Went::Whole => Went::Whole,
                        Went::Alone(back) => Went::Alone(erase_all::<M>(back)),
                    };
                    (object, went)
                });
                erased.collect()
            },
            put_back: |data, args, back| {
                let data = &data.downcast_ref::<M>()?.persistent;
                let back = back.iter().filter_map(|args| args.downcast_ref::<M>());
                let back: Vec<Args<M>> = back.map(|args| args.0.clone()).collect();
                let (before, after) = read::<M, _>(args, |args| M::put_back(data, args, &back))?;
                Some((erase_all::<M>(before), erase_all::<M>(after)))
            },
            puts: |data, args| {
                let data = data.downcast_ref::<M>()?;
                read::<M, _>(args, |args| M::puts(&data.persistent, args))
            },
            removal: |args| erase_all::<M>(read::<M, _>(args, M::removal)),
            builds_on: |args| {
                let on = read::<M, _>(args, M::builds_on).into_iter();
                on.map(|(object, removal)| (object, erase_all::<M>(removal)))
                    .collect()
            },
            naming: |args| read::<M, _>(args, M::naming),
            names: |args| read::<M, _>(args, M::names),
            named: |data| {
                data.downcast_ref::<M>()
                    .map_or_else(Vec::new, |data| M::named(&data.persistent))
            },
            object_named: M::object_named,
            next_name: M::next_name,
            unname: |name| M::unname(name).map(erase::<M>),
            text: |args| read::<M, _>(args, M::text),
            texts: |data| {
                data.downcast_ref::<M>()
                    .map_or_else(Vec::new, |data| erase_all::<M>(M::texts(&data.persistent)))
            },
            follow_names: |args, now| {
                args.downcast_ref::<M>().map_or_else(
                    || args.clone(),
                    |args| DataTransactionArgs::<M>(M::follow_names(&args.0, now)).into(),
                )
            },
            follow_left: M::follow_left,
            follow: |args, from, to| {
                args.downcast_ref::<M>().map_or(Followed::Same, |args| {
                    match M::follow(&args.0, from, to) {
                        Followed::Same => Followed::Same,
                        Followed::As(args) => Followed::As(DataTransactionArgs::<M>(args).into()),
                        Followed::Stays(args) => {
                            Followed::Stays(DataTransactionArgs::<M>(args).into())
                        }
                    }
                })
            },
        });
    }

    /// Registers `M` with the parts of its data a solve places, which replay marks where they
    /// were changed apart.
    pub fn register_solves_parts<M: SolvesParts>(&mut self)
    where
        M::PersistentData: for<'de> serde::Deserialize<'de>,
    {
        self.hooks_mut::<M>().solves = Some(SolveHooks {
            of: TypeId::of::<M>(),
            changes: |args| {
                args.downcast_ref::<M>()
                    .map_or_else(Vec::new, |args| M::changes(&args.0))
            },
            solved: |data, args, rewritten| {
                let read = data.downcast_ref::<M>().zip(args.downcast_ref::<M>());
                read.map_or_else(Vec::new, |(data, args)| {
                    M::solved(&data.persistent, &args.0, rewritten)
                })
            },
            solve_again: |data, part| {
                if let Some(data) = data.downcast_mut::<M>() {
                    M::solve_again(&mut data.persistent, part);
                }
            },
            solves_again: |data, part| {
                data.downcast_ref::<M>()
                    .is_some_and(|data| M::solves_again(&data.persistent, part))
            },
        });
    }

    /// Registers `M` with the histories its transactions take, which receiving checks.
    pub fn register_taken<M: TakesHistories>(&mut self)
    where
        M::PersistentData: for<'de> serde::Deserialize<'de>,
    {
        self.hooks_mut::<M>().taken = Some(|args| {
            args.downcast_ref::<M>()
                .map_or_else(Vec::new, |args| M::histories(&args.0))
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

    /// Registers `M` with the transactions that write its data into another project.
    pub fn register_writes_state<M: WritesState>(&mut self)
    where
        M::PersistentData: for<'de> serde::Deserialize<'de>,
    {
        self.hooks_mut::<M>().state = Some(StateHooks {
            settle: |data, own| {
                data.downcast_mut::<M>()
                    .map_or(Ok(()), |data| M::settle(&mut data.persistent, own))
            },
            files: |data| {
                data.downcast_ref::<M>()
                    .map_or_else(Vec::new, |data| M::files(&data.persistent))
            },
            left_behind: |data| {
                data.downcast_ref::<M>()
                    .map_or_else(Vec::new, |data| M::left_behind(&data.persistent))
            },
            writes: |data| {
                let Some(data) = data.downcast_ref::<M>() else {
                    return Vec::new();
                };
                let writes = M::writes(&data.persistent).into_iter();
                writes
                    .map(|args| DataTransactionArgs::<M>(args).into())
                    .collect()
            },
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

    /// The modules of project wide data.
    pub(crate) fn project_wide(&self) -> impl Iterator<Item = ModuleId> + '_ {
        let wide = self.0.iter().filter(|(_, entry)| entry.hooks.project_wide);
        wide.map(|(module, _)| *module)
    }

    pub(crate) fn hooks(&self, module: ModuleId) -> Hooks {
        self.0
            .get(&module)
            .map_or_else(Hooks::default, |entry| entry.hooks)
    }
}
