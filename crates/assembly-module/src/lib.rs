#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Assemblies: parts and other assemblies of a project placed as instances
//! and held together by joints.

pub mod assembly;
pub mod build;
pub mod freedom;
mod inline_part;
pub mod interference;
pub mod joint;
mod joint_solver;
pub mod number;
mod own_document;
pub mod references;
mod saved_draft;
pub mod session;
pub mod tool;
pub mod user_data;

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

    // Version 2 only added fields with defaults and variants, so version 1 args and drafts read unchanged.
    // Version 3 bounds the work of a replay and reads them unchanged too.
    // Version 4 bounds what a change of another peer may hold, and reads them unchanged as well.
    fn version() -> u32 {
        4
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
