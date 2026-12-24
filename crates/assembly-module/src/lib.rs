#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Assemblies: parts and other assemblies of a project placed as instances,
//! held together by joints and copied by patterns, and the exploded views
//! showing them apart.

pub mod assembly;
pub mod build;
pub mod explosion;
pub mod freedom;
pub mod held;
mod inline_part;
pub mod interference;
pub mod joint;
mod joint_solver;
mod kept;
pub mod linkage;
pub mod mechanism;
pub mod number;
mod own_document;
pub mod pattern;
pub mod references;
mod saved_draft;
pub mod session;
pub mod swing;
mod together;
pub mod tool;
pub mod user_data;
pub mod view_state;

pub use inline_part::{
    delete_inline_part, host_parameters, new_inline_part, DeletePartError, NewPartError,
};
pub use own_document::{move_to_own_document, OwnDocumentError};

use module::DataSection;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default)]
pub struct AssemblyModule {}

impl module::Module for AssemblyModule {
    type PersistentData = assembly::Assembly;
    type PersistentUserData = user_data::AssemblyUserData;
    type SessionData = session::AssemblySession;
    type SharedData = AssemblyShared;

    fn name() -> String {
        "Assembly".to_string()
    }

    fn uuid() -> uuid::Uuid {
        uuid::uuid!("bcff03ea-ea75-4f8f-9c7b-8f4129968a03")
    }

    // Every version from 2 to 9 only added fields with defaults and variants, so older args and drafts read unchanged.
    // Version 10 bounds the work of a replay and reads older args and drafts unchanged too.
    // Version 11 bounds what a change of another peer may hold, and reads them unchanged as well.
    fn version() -> u32 {
        11
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssemblyShared {}

impl DataSection for AssemblyShared {
    type Args = ();

    fn apply(&mut self, _args: Self::Args) {}

    fn undo_history_name(_args: &Self::Args) -> String {
        String::new()
    }
}
