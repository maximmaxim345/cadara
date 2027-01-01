#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Assemblies: parts and other assemblies of a project placed as instances,
//! held together by joints and copied by patterns, and the exploded views
//! showing them apart.

pub mod assembly;
pub mod build;
mod describe;
pub mod explosion;
pub mod flexible;
pub mod freedom;
pub mod gears;
pub mod held;
mod history_hooks;
mod hung;
mod inline_part;
pub mod interference;
pub mod joint;
mod joint_solver;
mod kept;
pub mod linkage;
pub mod mechanism;
pub mod motion_link;
pub mod names;
pub mod number;
mod opened;
mod own_document;
pub mod pattern;
pub mod position_failure;
pub mod references;
pub mod removal;
mod saved_draft;
pub mod session;
pub mod shared_data;
pub mod swing;
mod together;
pub mod tool;
pub mod user_data;
pub mod view_state;

pub use inline_part::{
    delete_inline_part, host_of, host_parameters, new_inline_part, new_part_writes,
    DeletePartError, NewPartError,
};
pub use own_document::{move_to_own_document, OwnDocumentError};

#[derive(Debug, Clone, Default)]
pub struct AssemblyModule {}

impl module::Module for AssemblyModule {
    type PersistentData = assembly::Assembly;
    type PersistentUserData = user_data::AssemblyUserData;
    type SessionData = session::AssemblySession;
    type SharedData = shared_data::SharedData;

    fn name() -> String {
        "Assembly".to_string()
    }

    fn uuid() -> uuid::Uuid {
        uuid::uuid!("bcff03ea-ea75-4f8f-9c7b-8f4129968a03")
    }

    // Every version from 2 to 21 only added fields with defaults and variants, so older args and drafts read unchanged.
    // Version 22 bounds the work of a replay and what a change of another peer may hold, and reads them unchanged too, as
    // versions 23 and 24 do, which only added a field with a default and a variant.
    fn version() -> u32 {
        24
    }

    fn object_name(data: &Self::PersistentData, object: &serde_json::Value) -> Option<String> {
        describe::object_name(data, object)
    }

    fn field_name(data: &Self::PersistentData, target: &serde_json::Value) -> Option<String> {
        describe::field_name(data, target)
    }

    fn value_text(
        data: &Self::PersistentData,
        target: &serde_json::Value,
        value: &serde_json::Value,
    ) -> Option<String> {
        describe::value_text(data, target, value)
    }
}
