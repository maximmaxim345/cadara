#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

pub mod draft;
pub mod tool;

use serde::{Deserialize, Serialize};
use std::{fmt::Debug, hash::Hash};
use uuid::Uuid;

/// Why [`DataSection::check`] refuses args, as a full sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CheckError(pub &'static str);

/// A trait for data sections that can be modified by transactions defined by the [`Module`] trait.
///
/// Implements the Command pattern.
pub trait DataSection:
    Clone + Default + Debug + PartialEq + Serialize + Send + Sync + for<'a> Deserialize<'a>
{
    /// The type of arguments required to apply the transaction.
    type Args: Clone
        + Debug
        + PartialEq
        + Hash
        + Send
        + Serialize
        + for<'a> Deserialize<'a>
        + Send
        + Sync;

    /// Applies the transaction to the data section.
    ///
    /// # Arguments
    /// * `args` - The arguments needed to apply the transaction.
    ///
    /// # Notes
    /// - This function is deterministic: when called with the same arguments, it will always modify the state of the data section in the same way.
    /// - This function is expected to not error for any valid `args` object.
    // TODO: maybe args should be a ref?
    fn apply(&mut self, args: Self::Args);

    /// Whether the project of another peer takes `args`, asked before they join its log.
    ///
    /// Refuse only what no build writes and what makes later args grow, since everything built on
    /// refused args is left out as well. It sees nothing but `args`, so every peer decides alike.
    /// Own edits and saved projects never ask.
    ///
    /// # Errors
    /// Returns why they are refused. By default nothing is.
    fn check(_args: &Self::Args) -> Result<(), CheckError> {
        Ok(())
    }

    /// Returns the name of the transaction for the undo history.
    ///
    /// # Arguments
    /// * `args` - The arguments for the transaction.
    ///
    /// # Returns
    /// The name of the transaction, should be a short string, ideally max 20 characters.
    fn undo_history_name(args: &Self::Args) -> String;

    /// Whether a reader of the part `part` of this data sees the same in `other`, for a cache
    /// that read only that part. A module names its parts in constants of its own, and any part
    /// it does not name is the whole data.
    fn part_eq(&self, other: &Self, part: &str) -> bool {
        let _ = part;
        self == other
    }
}

/// Modules are the main building blocks of a project in `CADara`.
///
/// A project is essentially a collection of data sections (grouped into documents), which are represented by modules.
/// Modules define the data structure stored in them and how it can be modified.
///
/// A module is responsible for defining the following aspects of a data section:
/// - Data Structure: The data that is stored for each section, separated into four categories:
///     - `PersistentData`: Data that is saved to disk and should be enough to load the data from disk.
///     - `PersistentUserData`: Data that is saved to disk, but not required to load data.
///     - `SessionData`: Data that persists until the user closes the session and is not saved.
///     - `SharedData`: Data that is shared between all users and is not saved.
/// - Transactions: How transactions are applied to each of the four data structures, which is used to modify the data.
pub trait Module: Clone + Default + Debug + Send + Sync + 'static {
    /// Data structure used for persistent storage of the data.
    ///
    /// # Notes
    /// - This data is saved to disk and should be enough to load the data from disk.
    type PersistentData: DataSection;
    /// Data structure used for persistent storage of the user's state.
    ///
    /// This data is saved to disk, but should not be necessary to load the data from disk.
    ///
    /// # Notes
    /// - This data is not shared between different users.
    type PersistentUserData: DataSection;
    /// Data structure used for data which persists until the user closes the session.
    ///
    /// # Notes
    /// - This data is not shared between users.
    /// - This data is not saved to disk.
    type SessionData: DataSection;
    /// Data structure used for data, which is shared with all sessions/users.
    ///
    /// # Notes
    /// - This data will be sent to all other users.
    /// - This data is not saved to disk.
    type SharedData: DataSection;

    /// Returns the human-readable name of the module.
    fn name() -> String;
    /// Returns the static [`Uuid`] associated with the module.
    ///
    /// # Returns
    /// The [`Uuid`] associated with the module.
    /// Must be unique for each module.
    fn uuid() -> Uuid;
    /// Version of the saved form of this module's persistent args and drafts.
    ///
    /// Bump it for any change to how they serialize or what stored args mean
    /// when applied, so older `CADara` versions refuse files they can not read.
    /// A bump adds a step to each `migrate_` method whose saved form or meaning changed.
    fn version() -> u32;

    /// Upgrades stored [`Self::PersistentData`] args saved at `from_version` to the next version.
    fn migrate_args(_from_version: u32, _args: &mut serde_json::Value) {}

    /// Upgrades stored [`Self::PersistentUserData`] args saved at `from_version` to the next version.
    fn migrate_user_args(_from_version: u32, _args: &mut serde_json::Value) {}

    /// Upgrades a kept draft saved at `from_version` to the next version.
    fn migrate_draft(_from_version: u32, _draft: &mut serde_json::Value) {}

    /// How `object` of `data` reads to the user, such as `Extrude 1`, named as the history hooks
    /// of the module name its objects and fields. `None` when it is gone or has no name.
    fn object_name(_data: &Self::PersistentData, _object: &serde_json::Value) -> Option<String> {
        None
    }

    /// The label of the field `target` of `data`, such as `Depth`.
    fn field_name(_data: &Self::PersistentData, _target: &serde_json::Value) -> Option<String> {
        None
    }

    /// `value` of the field `target` as `data` shows it, a number with its unit, such as `720 mm`.
    fn value_text(
        _data: &Self::PersistentData,
        _target: &serde_json::Value,
        _value: &serde_json::Value,
    ) -> Option<String> {
        None
    }

    /// Upgrades the field a stored choice on a review item names, saved at `from_version`, to
    /// the next version.
    fn migrate_target(_from_version: u32, _target: &mut serde_json::Value) {}
}
