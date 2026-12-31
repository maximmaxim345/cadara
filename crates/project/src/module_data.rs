//! Type erasure and serialization support for data types generic of [`Module`].
//!
//! Provides machinery for:
//! - Type-erased data containers for module-specific data
//! - Serialization/deserialization of type-erased data
//! - Module registry for runtime type information

use core::fmt;
use dyn_clone::DynClone;
use module::{CheckError, DataSection, Module};
use paste::paste;
use serde::de::{DeserializeSeed, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Debug;
use std::marker::PhantomData;
use std::sync::Arc;
use thiserror::Error;
use uuid::Uuid;

/// Globally unique identifier of a [`Module`].
///
/// Newtype around [`Module::uuid`].
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(transparent)]
pub struct ModuleId(Uuid);

impl ModuleId {
    /// Create a [`ModuleId`] from a [`Module`].
    #[must_use]
    pub fn from_module<M: Module>() -> Self {
        Self(M::uuid())
    }

    /// The module with this id.
    #[must_use]
    pub const fn from_uuid(id: Uuid) -> Self {
        Self(id)
    }

    /// The id of the module.
    #[must_use]
    pub const fn uuid(self) -> Uuid {
        self.0
    }
}

impl fmt::Display for ModuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ModuleId({})", self.0)
    }
}

/// Generates type-erased implementations for a data type that is generic over [`Module`].
///
/// This macro creates a complete type erasure solution by implementing:
/// - Serialization and deserialization support
/// - Dynamic wrapper types with safe downcasting capabilities
/// - Clone functionality for dynamic types
///
/// Using [`serde::Deserialize`] only works inside [`crate::Project::from_bytes`]
/// since [`MODULE_REGISTRY`] is accessed.
///
/// # Arguments
/// * `$d` - The data type to implement type erasure for
/// * `$reg_entry` - Field name in [`ModuleRegistryEntry`] containing the deserializer function.
///   The field must be of type `BoxedDeserializeFunction<Arc<dyn dTrait>>` where `d` is
///   the name of the type passed into this macro.
///
/// # Generated Types
/// For an input type `T`, the macro generates:
/// - `TTrait` - Common behavior trait for type-erased operations
/// - `DynT` - Type-erased wrapper with serialization capabilities
/// - `TDeserializer` - Deserializer for type-erased data
macro_rules! define_type_erased {
    ($d:ty, $reg_entry:ident) => {
        define_type_erased!($d, $reg_entry,);
    };
    ($d:ty, $reg_entry:ident, $($extra_traits:path),*) => {
        paste! {
            #[doc = "A trait shared by all [`" $d "`] types for all [`Module`]"]
            #[allow(dead_code)]
            pub trait [<$d Trait>]: erased_serde::Serialize + Debug + Send + Sync + Any + DynClone $(+ $extra_traits)* {
                /// Provides read-only access to the underlying data type.
                fn as_any(&self) -> &dyn Any;
                /// Provides mutable access to the underlying data type.
                fn as_mut_any(&mut self) -> &mut dyn Any;
            }

            erased_serde::serialize_trait_object!([<$d Trait>]);

            impl<M: Module> [<$d Trait>] for $d<M> {
                fn as_mut_any(&mut self) -> &mut dyn Any {
                    self
                }

                fn as_any(&self) -> &dyn Any {
                    self
                }
            }

            #[doc = "Serializable, Deserializable and Cloneable wrapper around all generic [`" $d "`] types."]
            #[derive(Debug, Serialize, Clone)]
            pub struct [<Erased $d>] {
                // globally unique identifier of the module, over that the struct contained in `data` is generic
                pub(crate) module: ModuleId,
                #[doc = "Type erased [`" $d "`], shared with its clones until one of them changes."]
                pub(crate) data: Arc<dyn [<$d Trait>]>,
            }

            #[allow(dead_code)]
            impl [<Erased $d>] {
                pub(crate) fn downcast_ref<M: Module>(&self) -> Option<&$d<M>> {
                    self.data.as_any().downcast_ref()
                }

                pub(crate) fn downcast_mut<M: Module>(&mut self) -> Option<&mut $d<M>> {
                    dyn_clone::arc_make_mut(&mut self.data).as_mut_any().downcast_mut()
                }

            }

            impl<M: Module> From<$d<M>> for [<Erased $d>] {
                fn from(d: $d<M>) -> Self {
                    Self {
                        module: ModuleId::from_module::<M>(),
                        data: Arc::new(d),
                    }
                }
            }

            impl<'de> Deserialize<'de> for [<Erased $d>] {
                fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
                where
                    D: serde::Deserializer<'de>,
                {
                    // Retrieve the registry from thread local storage
                    // And use it to deserialize the model using the seed
                    MODULE_REGISTRY.with(|r| {
                        let registry = r.borrow();
                        let registry = registry.ok_or_else(|| {
                            serde::de::Error::custom("no module registry found in thread local storage")
                        })?;
                        let seed = [<$d Deserializer>] {
                            // SAFETY: As long as the registry is alive, we can safely hold a reference to it.
                            // The registry is only invalidated after deserialization is complete, so only
                            // after this reference is dropped.
                            registry: unsafe { &*registry },
                        };
                        seed.deserialize(deserializer)
                    })
                }
            }

            struct [<$d Deserializer>]<'a> {
                pub(crate) registry: &'a ModuleRegistry,
            }

            // We manually implement deserialization logic to support runtime polymorphism
            // The `typetag` could do this for us, but it unfortunately does not support WebAssembly
            impl<'a, 'de> DeserializeSeed<'de> for [<$d Deserializer>]<'a>
            where
                'a: 'de,
            {
                type Value = [<Erased $d>];

                #[expect(clippy::too_many_lines)]
                fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
                where
                    D: Deserializer<'de>,
                {
                    enum ModuleField {
                        Module,
                        Data,
                        Ignore,
                    }

                    struct FieldVisitor;

                    impl Visitor<'_> for FieldVisitor {
                        type Value = ModuleField;

                        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                            formatter.write_str("field identifier")
                        }

                        fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E>
                        where
                            E: serde::de::Error,
                        {
                            match value {
                                0 => Ok(ModuleField::Module),
                                1 => Ok(ModuleField::Data),
                                _ => Ok(ModuleField::Ignore),
                            }
                        }

                        fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
                        where
                            E: serde::de::Error,
                        {
                            match value {
                                "module" => Ok(ModuleField::Module),
                                "data" => Ok(ModuleField::Data),
                                _ => Ok(ModuleField::Ignore),
                            }
                        }

                        fn visit_bytes<E>(self, value: &[u8]) -> Result<Self::Value, E>
                        where
                            E: serde::de::Error,
                        {
                            match value {
                                b"module" => Ok(ModuleField::Module),
                                b"data" => Ok(ModuleField::Data),
                                _ => Ok(ModuleField::Ignore),
                            }
                        }
                    }

                    impl<'de> Deserialize<'de> for ModuleField {
                        #[inline]
                        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
                        where
                            D: Deserializer<'de>,
                        {
                            deserializer.deserialize_identifier(FieldVisitor)
                        }
                    }

                    struct ModuleVisitor<'de> {
                        marker: PhantomData<[<Erased $d>]>,
                        lifetime: PhantomData<&'de ()>,
                        registry: &'de ModuleRegistry,
                    }

                    impl<'de> Visitor<'de> for ModuleVisitor<'de> {
                        type Value = [<Erased $d>];

                        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                            formatter.write_str(concat!("struct ", stringify!([<Erased $d>])))
                        }

                        #[inline]
                        fn visit_map<V>(self, mut map: V) -> Result<[<Erased $d>], V::Error>
                        where
                            V: serde::de::MapAccess<'de>,
                        {
                            let mut module = None;
                            let mut data = None;
                            // A migrated body is a `serde_json::Value`, whose maps sort `data` before `module`.
                            let mut early_data = None;
                            let deserialize_fn = |module: ModuleId| {
                                self.registry
                                    .0
                                    .get(&module)
                                    .map(|entry| entry.$reg_entry)
                                    .ok_or_else(|| serde::de::Error::custom("module not found in registry"))
                            };
                            while let Some(key) = map.next_key()? {
                                match key {
                                    ModuleField::Module => {
                                        if module.is_some() {
                                            return Err(serde::de::Error::duplicate_field("module"));
                                        }
                                        module = Some(map.next_value::<ModuleId>()?);
                                    }
                                    ModuleField::Data => {
                                        if data.is_some() || early_data.is_some() {
                                            return Err(serde::de::Error::duplicate_field("data"));
                                        }
                                        match module {
                                            Some(module) => {
                                                let d = deserialize_fn(module)?;
                                                data = Some(map.next_value_seed(ErasedDeserializeSeed(d))?);
                                            }
                                            None => early_data = Some(map.next_value::<serde_json::Value>()?),
                                        }
                                    }
                                    ModuleField::Ignore => {
                                        let _: serde::de::IgnoredAny = map.next_value()?;
                                    }
                                }
                            }
                            let module = module.ok_or_else(|| serde::de::Error::missing_field("module"))?;
                            let data = match (data, early_data) {
                                (Some(data), _) => data,
                                (None, Some(value)) => ErasedDeserializeSeed(deserialize_fn(module)?)
                                    .deserialize(value)
                                    .map_err(serde::de::Error::custom)?,
                                (None, None) => return Err(serde::de::Error::missing_field("data")),
                            };
                            Ok([<Erased $d>] { module, data })
                        }
                    }

                    const FIELDS: &[&str] = &["module", "data"];
                    deserializer.deserialize_struct(
                        stringify!([<Erased $d>]),
                        FIELDS,
                        ModuleVisitor {
                            marker: PhantomData::<[<Erased $d>]>,
                            lifetime: PhantomData,
                            registry: self.registry,
                        },
                    )
                }
            }
        }
    };
}

pub trait DataCompare {
    fn persistent_eq(&self, other: &dyn DataTrait) -> bool;
    fn persistent_part_eq(&self, other: &dyn DataTrait, part: &str) -> bool;
    fn persistent_user_eq(&self, other: &dyn DataTrait) -> bool;
    fn session_eq(&self, other: &dyn DataTrait) -> bool;
    fn shared_eq(&self, other: &dyn DataTrait) -> bool;
    /// Feeds the persistent section as JSON to `hasher`.
    fn hash_persistent(&self, hasher: &mut blake3::Hasher);
}

/// Complete state of the data of a module, publicly accessible through a [`crate::DataView`].
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Data<M: Module> {
    pub persistent: M::PersistentData,
    pub persistent_user: M::PersistentUserData,
    pub session: M::SessionData,
    pub shared: M::SharedData,
}
define_type_erased!(Data, deserialize_data, DataCompare);

impl<M: Module> DataCompare for Data<M> {
    fn persistent_eq(&self, other: &dyn DataTrait) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|other| self.persistent == other.persistent)
    }
    fn persistent_part_eq(&self, other: &dyn DataTrait, part: &str) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|other| self.persistent.part_eq(&other.persistent, part))
    }
    fn persistent_user_eq(&self, other: &dyn DataTrait) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|other| self.persistent_user == other.persistent_user)
    }
    fn session_eq(&self, other: &dyn DataTrait) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|other| self.session == other.session)
    }
    fn shared_eq(&self, other: &dyn DataTrait) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|other| self.shared == other.shared)
    }
    fn hash_persistent(&self, hasher: &mut blake3::Hasher) {
        serde_json::to_writer(hasher, &self.persistent)
            .expect("persistent data is saved as JSON, and a hasher takes every write");
    }
}

/// Wrapper type around [`Module::SharedData`]
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct SharedData<M: Module>(M::SharedData);
define_type_erased!(SharedData, deserialize_shared);

/// Wrapper type around [`Module::SessionData`]
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct SessionData<M: Module>(M::SessionData);
define_type_erased!(SessionData, deserialize_session);

/// Wrapper type for transaction arguments that can be applied to a [`Module::PersistentData`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DataTransactionArgs<M: Module>(pub <M::PersistentData as DataSection>::Args);
define_type_erased!(DataTransactionArgs, deserialize_transaction_args);

/// Wrapper type for transaction arguments that can be applied to a [`Module::PersistentData`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UserDataTransactionArgs<M: Module>(pub <M::PersistentUserData as DataSection>::Args);
define_type_erased!(UserDataTransactionArgs, deserialize_user_transaction_args);

/// Wrapper type for transaction arguments that can be applied to a [`Module::SessionData`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionDataTransactionArgs<M: Module>(pub <M::SessionData as DataSection>::Args);
define_type_erased!(
    SessionDataTransactionArgs,
    deserialize_session_transaction_args
);

/// Wrapper type for transaction arguments that can be applied to a [`Module::SharedData`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SharedDataTransactionArgs<M: Module>(pub <M::SharedData as DataSection>::Args);
define_type_erased!(
    SharedDataTransactionArgs,
    deserialize_shared_transaction_args
);

/// Type alias for a function that dynamically deserializes type-erased data.
///
/// This function takes a deserializer and returns a result containing the output type.
///
/// # Type Parameters
/// * `O` - The output type that will be produced by deserialization.
type ErasedDeserializeFn<O> =
    for<'de> fn(&mut dyn erased_serde::Deserializer<'de>) -> Result<O, erased_serde::Error>;

/// A seed type for deserializing a shared trait object.
///
/// This struct provides the necessary machinery to deserialize type-erased data that is stored
/// as a shared trait object. It uses a given deserialization function to perform the deserialization.
///
/// # Type Parameters
/// * `O` - The trait object type to be deserialized.
struct ErasedDeserializeSeed<O: ?Sized>(pub ErasedDeserializeFn<Arc<O>>);

impl<'de, O: ?Sized> DeserializeSeed<'de> for ErasedDeserializeSeed<O> {
    type Value = Arc<O>;

    /// Deserializes a value using the contained deserializer function.
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        self.0(&mut <dyn erased_serde::Deserializer>::erase(deserializer))
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Error)]
pub enum ModuleRegistryError {
    #[error("Failed to downcast module data")]
    DataDowncastError,
    #[error("Failed to downcast transaction arguments")]
    ArgsDowncastError,
}

/// How the objects, fields and values of a module's data read to the user.
#[derive(Clone, Copy, Debug)]
pub struct Describe {
    pub object_name: fn(&ErasedData, &serde_json::Value) -> Option<String>,
    pub field_name: fn(&ErasedData, &serde_json::Value) -> Option<String>,
    pub value_text: fn(&ErasedData, &serde_json::Value, &serde_json::Value) -> Option<String>,
}

/// Registry entry containing type-erased functions for module specific operations.
///
/// This is effectively a v-table for runtime polymorphism.
#[derive(Clone, Debug)]
pub struct ModuleRegistryEntry {
    pub(crate) version: u32,
    pub(crate) migrate_args: MigrateFn,
    pub(crate) migrate_user_args: MigrateFn,
    pub(crate) migrate_draft: MigrateFn,
    pub(crate) migrate_target: MigrateFn,
    pub(crate) deserialize_data: ErasedDeserializeFn<Arc<dyn DataTrait>>,
    pub(crate) deserialize_transaction_args: ErasedDeserializeFn<Arc<dyn DataTransactionArgsTrait>>,
    pub(crate) deserialize_user_transaction_args:
        ErasedDeserializeFn<Arc<dyn UserDataTransactionArgsTrait>>,
    pub(crate) deserialize_session_transaction_args:
        ErasedDeserializeFn<Arc<dyn SessionDataTransactionArgsTrait>>,
    pub(crate) deserialize_shared_transaction_args:
        ErasedDeserializeFn<Arc<dyn SharedDataTransactionArgsTrait>>,
    pub(crate) deserialize_shared: ErasedDeserializeFn<Arc<dyn SharedDataTrait>>,
    pub(crate) deserialize_session: ErasedDeserializeFn<Arc<dyn SessionDataTrait>>,
    /// Creates a new instance of type-erased module data
    pub(crate) init_data: fn() -> ErasedData,
    /// Creates a new instance of type-erased session data
    pub(crate) init_session_data: fn() -> ErasedSessionData,
    /// Creates a new instance of type-erased shared data
    pub(crate) init_shared_data: fn() -> ErasedSharedData,
    /// Applies a type-erased transaction to [`Module::PersistentData`].
    pub(crate) apply_data_transaction:
        fn(&mut ErasedData, &ErasedDataTransactionArgs) -> Result<(), ModuleRegistryError>,
    /// Overrides [`Data::session`] with the given [`SessionData`]
    pub(crate) replace_session_data:
        fn(&mut ErasedData, &ErasedSessionData) -> Result<(), ModuleRegistryError>,
    /// Overrides [`Data::shared`] with the given [`SharedData`]
    pub(crate) replace_shared_data:
        fn(&mut ErasedData, &ErasedSharedData) -> Result<(), ModuleRegistryError>,
    /// Applies a type-erased transaction to [`Module::PersistentUserData`].
    pub(crate) apply_user_data_transaction:
        fn(&mut ErasedData, &ErasedUserDataTransactionArgs) -> Result<(), ModuleRegistryError>,
    /// Applies a type-erased transaction to [`Module::SessionData`].
    pub(crate) apply_session_data_transaction: fn(
        &mut ErasedSessionData,
        &ErasedSessionDataTransactionArgs,
    ) -> Result<(), ModuleRegistryError>,
    /// Applies a type-erased transaction to [`Module::SharedData`].
    pub(crate) apply_shared_data_transaction: fn(
        &mut ErasedSharedData,
        &ErasedSharedDataTransactionArgs,
    ) -> Result<(), ModuleRegistryError>,
    /// How its objects, fields and values read, see [`Module::object_name`].
    pub(crate) describe: Describe,
    /// The data the persistent data reads, `None` for modules registered without references.
    pub(crate) references: Option<crate::references::ReferencesFn>,
    /// The optional hooks the history rules read.
    pub(crate) hooks: crate::hooks::Hooks,
    /// Resets [`Data::persistent_user`] to its default.
    pub(crate) reset_user: fn(&mut ErasedData),
    /// [`DataSection::check`] of a transaction on [`Module::PersistentData`].
    pub(crate) check: fn(&ErasedDataTransactionArgs) -> Result<(), CheckError>,
    /// [`DataSection::check`] of a transaction on [`Module::PersistentUserData`].
    pub(crate) check_user: fn(&ErasedUserDataTransactionArgs) -> Result<(), CheckError>,
    /// [`DataSection::undo_history_name`] of a transaction on [`Module::PersistentData`].
    pub(crate) history_name: fn(&ErasedDataTransactionArgs) -> Option<String>,
    /// [`DataSection::undo_history_name`] of a transaction on [`Module::PersistentUserData`].
    pub(crate) user_history_name: fn(&ErasedUserDataTransactionArgs) -> Option<String>,
}

thread_local! {
    /// Thread local storage of a [`ModuleRegistry`].
    ///
    /// Thread local storage to pass a [`ModuleRegistry`] to the custom implementations of [`serde::Deserialize`] through
    /// automatically derived implementations.
    ///
    /// Alternatively, we could replace each step of the deserialization process with a custom implementation with a seed
    /// that contains the registry, but this would be considerably more complex and less maintainable.
    ///
    /// # Safety
    ///
    /// Since Deserialization is single threaded, and we reset the containing pointer after Deserialization,
    /// it is impossible to cause UB.
    pub static MODULE_REGISTRY: RefCell<Option<*const ModuleRegistry>> = const { RefCell::new(None) };
}

/// One step of a [`Module`] migration, like [`Module::migrate_args`].
pub type MigrateFn = fn(u32, &mut serde_json::Value);

/// A registry containing all supported modules necessary for working with a [`crate::Project`].
///
/// A new [`ModuleRegistry`] holds only the [`crate::BranchesModule`]. Register the other
/// [`Module`]s with [`ModuleRegistry::register`].
#[derive(Clone, Debug)]
pub struct ModuleRegistry(pub(crate) HashMap<ModuleId, ModuleRegistryEntry>);

impl Default for ModuleRegistry {
    fn default() -> Self {
        let mut reg = Self(HashMap::new());
        reg.register_project_wide::<crate::BranchesModule>();
        reg
    }
}

/// Version of each module a saved body uses.
pub type ModuleVersions = BTreeMap<ModuleId, u32>;

/// Error of [`ModuleRegistry::check_versions`].
#[derive(Debug, Error)]
pub enum VersionError {
    #[error("{}", crate::format::NEWER_CADARA)]
    Newer(ModuleId),
    #[error("{}", crate::format::NEWER_CADARA)]
    Unknown(ModuleId),
}

impl ModuleRegistry {
    #[must_use]
    pub fn version(&self, module: ModuleId) -> Option<u32> {
        self.0.get(&module).map(|entry| entry.version)
    }

    /// The registered version of every module.
    #[must_use]
    pub fn versions(&self) -> ModuleVersions {
        self.0
            .iter()
            .map(|(id, entry)| (*id, entry.version))
            .collect()
    }

    /// Whether a copy of a document in another project takes the data of `module` along.
    #[must_use]
    pub fn writes_state(&self, module: ModuleId) -> bool {
        self.hooks(module).state.is_some()
    }

    /// Whether the review of competing writes reads what the transactions of `module` set.
    #[must_use]
    pub fn writes_fields(&self, module: ModuleId) -> bool {
        self.hooks(module).fields.is_some()
    }

    /// Whether replay knows which objects the transactions of `module` edit.
    #[must_use]
    pub fn edits_objects(&self, module: ModuleId) -> bool {
        self.hooks(module).objects.is_some()
    }

    /// Checks that every module of a saved body is registered at its version or a newer one.
    ///
    /// # Errors
    /// Returns [`VersionError`] for the first module that is unknown or newer than the registered one.
    pub fn check_versions(&self, modules: &ModuleVersions) -> Result<(), VersionError> {
        for (&module, &saved) in modules {
            match self.version(module) {
                None => return Err(VersionError::Unknown(module)),
                Some(known) if saved > known => return Err(VersionError::Newer(module)),
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// Raises the registered version of `module` by one, as a version step with no change to its
    /// args would, so files saved before load as upgraded. Debug builds only, for tests and the
    /// debug driver.
    #[cfg(debug_assertions)]
    pub fn pretend_newer_version(&mut self, module: ModuleId) {
        if let Some(entry) = self.0.get_mut(&module) {
            entry.version += 1;
        }
    }

    /// Whether every module of a saved body is registered at the version it was saved in.
    pub(crate) fn is_current(&self, modules: &ModuleVersions) -> bool {
        modules
            .iter()
            .all(|(&module, &saved)| self.version(module) == Some(saved))
    }

    /// Upgrades `value` of `module`, saved at version `from`, to the registered version, one step at a time.
    pub(crate) fn migrate(
        &self,
        module: ModuleId,
        from: u32,
        step: impl Fn(&ModuleRegistryEntry) -> MigrateFn,
        value: &mut serde_json::Value,
    ) {
        let Some(entry) = self.0.get(&module) else {
            return;
        };
        let step = step(entry);
        for version in from..entry.version {
            step(version, value);
        }
    }

    /// Upgrades a kept draft of `module`, saved at version `from`, to the registered version.
    pub fn migrate_draft(&self, module: ModuleId, from: u32, draft: &mut serde_json::Value) {
        self.migrate(module, from, |entry| entry.migrate_draft, draft);
    }

    /// Create a new, empty [`ModuleRegistry`].
    ///
    /// Use [`ModuleRegistry::register`] to add [`Module`]s to it.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a [`Module`] to be known by the [`ModuleRegistry`]
    #[expect(clippy::too_many_lines)]
    pub fn register<M>(&mut self)
    where
        M: Module,
        M::PersistentData: for<'de> Deserialize<'de>,
    {
        // TODO: these are a lot of functions, replace_session_data and replace_shared_data should
        // probably be replaced with a better system
        let existing = self.0.get(&ModuleId::from_module::<M>());
        let references = existing.and_then(|entry| entry.references);
        let hooks = existing.map_or_else(crate::hooks::Hooks::default, |entry| entry.hooks);
        self.0.insert(
            ModuleId::from_module::<M>(),
            ModuleRegistryEntry {
                version: M::version(),
                migrate_args: M::migrate_args,
                migrate_user_args: M::migrate_user_args,
                migrate_draft: M::migrate_draft,
                migrate_target: M::migrate_target,
                deserialize_data: |d| Ok(Arc::new(erased_serde::deserialize::<Data<M>>(d)?)),
                deserialize_transaction_args: |d| {
                    Ok(Arc::new(
                        erased_serde::deserialize::<DataTransactionArgs<M>>(d)?,
                    ))
                },
                deserialize_user_transaction_args: |d| {
                    Ok(Arc::new(erased_serde::deserialize::<
                        UserDataTransactionArgs<M>,
                    >(d)?))
                },
                deserialize_session_transaction_args: |d| {
                    Ok(Arc::new(erased_serde::deserialize::<
                        SessionDataTransactionArgs<M>,
                    >(d)?))
                },
                deserialize_shared_transaction_args: |d| {
                    Ok(Arc::new(erased_serde::deserialize::<
                        SharedDataTransactionArgs<M>,
                    >(d)?))
                },
                deserialize_shared: |d| {
                    Ok(Arc::new(erased_serde::deserialize::<SharedData<M>>(d)?))
                },
                deserialize_session: |d| {
                    Ok(Arc::new(erased_serde::deserialize::<SessionData<M>>(d)?))
                },
                init_data: || ErasedData {
                    module: ModuleId::from_module::<M>(),
                    data: Arc::new(Data::<M>::default()),
                },
                init_session_data: || ErasedSessionData {
                    module: ModuleId::from_module::<M>(),
                    data: Arc::new(SessionData::<M>::default()),
                },
                init_shared_data: || ErasedSharedData {
                    module: ModuleId::from_module::<M>(),
                    data: Arc::new(SharedData::<M>::default()),
                },
                apply_data_transaction: |data, args| {
                    let data = data
                        .downcast_mut::<M>()
                        .ok_or(ModuleRegistryError::DataDowncastError)?;
                    let args = args
                        .downcast_ref::<M>()
                        .ok_or(ModuleRegistryError::ArgsDowncastError)?;
                    DataSection::apply(&mut data.persistent, args.0.clone());
                    Ok(())
                },
                replace_session_data: |data, session_data| {
                    let data = data
                        .downcast_mut::<M>()
                        .ok_or(ModuleRegistryError::DataDowncastError)?;
                    let session_data = session_data
                        .downcast_ref::<M>()
                        .ok_or(ModuleRegistryError::ArgsDowncastError)?;
                    data.session = session_data.0.clone();
                    Ok(())
                },
                replace_shared_data: |data, shared_data| {
                    let data = data
                        .downcast_mut::<M>()
                        .ok_or(ModuleRegistryError::DataDowncastError)?;
                    let shared_data = shared_data
                        .downcast_ref::<M>()
                        .ok_or(ModuleRegistryError::ArgsDowncastError)?;
                    data.shared = shared_data.0.clone();
                    Ok(())
                },
                apply_user_data_transaction: |data, args| {
                    let data = data
                        .downcast_mut::<M>()
                        .ok_or(ModuleRegistryError::DataDowncastError)?;
                    let args = args
                        .downcast_ref::<M>()
                        .ok_or(ModuleRegistryError::ArgsDowncastError)?;
                    DataSection::apply(&mut data.persistent_user, args.0.clone());
                    Ok(())
                },
                apply_session_data_transaction: |data, args| {
                    let data = data
                        .downcast_mut::<M>()
                        .ok_or(ModuleRegistryError::DataDowncastError)?;
                    let args = args
                        .downcast_ref::<M>()
                        .ok_or(ModuleRegistryError::ArgsDowncastError)?;
                    DataSection::apply(&mut data.0, args.0.clone());
                    Ok(())
                },
                apply_shared_data_transaction: |data, args| {
                    let data = data
                        .downcast_mut::<M>()
                        .ok_or(ModuleRegistryError::DataDowncastError)?;
                    let args = args
                        .downcast_ref::<M>()
                        .ok_or(ModuleRegistryError::ArgsDowncastError)?;
                    DataSection::apply(&mut data.0, args.0.clone());
                    Ok(())
                },
                describe: Describe {
                    object_name: |data, object| {
                        M::object_name(&data.downcast_ref::<M>()?.persistent, object)
                    },
                    field_name: |data, target| {
                        M::field_name(&data.downcast_ref::<M>()?.persistent, target)
                    },
                    value_text: |data, target, value| {
                        M::value_text(&data.downcast_ref::<M>()?.persistent, target, value)
                    },
                },
                references,
                hooks,
                reset_user: |data| {
                    if let Some(data) = data.downcast_mut::<M>() {
                        data.persistent_user = M::PersistentUserData::default();
                    }
                },
                check: |args| {
                    args.downcast_ref::<M>()
                        .map_or(Ok(()), |args| M::PersistentData::check(&args.0))
                },
                check_user: |args| {
                    args.downcast_ref::<M>()
                        .map_or(Ok(()), |args| M::PersistentUserData::check(&args.0))
                },
                history_name: |args| {
                    args.downcast_ref::<M>()
                        .map(|args| M::PersistentData::undo_history_name(&args.0))
                },
                user_history_name: |args| {
                    args.downcast_ref::<M>()
                        .map(|args| M::PersistentUserData::undo_history_name(&args.0))
                },
            },
        );
    }
}
