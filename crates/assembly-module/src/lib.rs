#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! `CADara` module assembling part documents of the same project.
//!
//! An assembly stores placed instances of other documents. It holds no
//! geometry of its own: the viewport resolves each referenced document's
//! model on every rebuild, so edits to a part update every assembly that
//! places it.

pub mod persistent_data;
pub mod session_data;

use module::DataSection;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default)]
pub struct AssemblyModule {}

impl module::Module for AssemblyModule {
    type PersistentData = persistent_data::PersistentData;
    type PersistentUserData = Empty;
    type SessionData = session_data::SessionData;
    type SharedData = Empty;

    fn name() -> String {
        "Assembly".to_string()
    }

    fn uuid() -> uuid::Uuid {
        uuid::Uuid::parse_str("8db78525-1143-4fb8-bac8-c000b0df14d3").expect("static UUID")
    }
}

/// Placeholder for the unused data sections.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Empty {}

impl DataSection for Empty {
    type Args = ();

    fn apply(&mut self, (): Self::Args) {}

    fn undo_history_name((): &Self::Args) -> String {
        String::new()
    }
}
