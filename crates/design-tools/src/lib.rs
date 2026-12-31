#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Geometry queries and edits for a frontend that already has a project view.
//! Pass matching model inputs, resolved references and fresh IDs. A plan returns
//! transactions for the caller to validate and commit. Nothing here opens
//! files, grants access to a project, or changes the live project.
//!
//! Drawing commands need synchronous projection on a native worker.
//! The web workspace uses [`layout`] and asks for view lines asynchronously.

use commands as wire;
pub use commands::PlanError;
pub use design_commands as commands;
pub use library::{BranchLibrary, LibraryWrite};
pub mod assembly_edit;
pub mod dependencies;
#[cfg(not(target_arch = "wasm32"))]
pub mod drawing_edit;
mod edited;
pub use edited::edited;
pub mod effects;
mod formula;
pub mod health;
pub mod inspection;
pub mod layout;
mod library;
pub mod part_edit;
pub mod sketch_edit;
pub mod validation;

/// A refusal of what a command names, which says the field and what it takes.
fn input(why: &'static str) -> PlanError {
    PlanError::Input(why.to_owned())
}
