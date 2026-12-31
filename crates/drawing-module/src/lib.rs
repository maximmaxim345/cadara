#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Drawings: sheets of paper with views of the parts and assemblies of a project
//! (`docs/specs/drawings.md`).
//!
//! A drawing stores what each view shows and each dimension measures and where they lie, never the
//! lines or the numbers themselves.
//!
//! ```
//! use drawing_module::{DrawingModule, DrawingTransaction, Paper, Scale, Sheet};
//! use project::{ChangeBuilder, ModuleRegistry, Project};
//!
//! let mut reg = ModuleRegistry::new();
//! reg.register_references::<DrawingModule>();
//! let mut project = Project::new();
//!
//! let view = project.create_view(&reg).unwrap();
//! let mut cb = ChangeBuilder::from(&view);
//! let drawing = view
//!     .create_document::<DrawingModule>(&mut cb, "/Bracket drawing".try_into().unwrap())
//!     .primary;
//! project.apply_changes(cb, &reg).unwrap();
//!
//! let view = project.create_view(&reg).unwrap();
//! let mut cb = ChangeBuilder::from(&view);
//! let sheet = Sheet::new("Sheet 1", Paper::A4, Scale::FULL);
//! view.open_data_by_id::<DrawingModule>(drawing)
//!     .unwrap()
//!     .apply_persistent(DrawingTransaction::AddSheet(sheet), &mut cb);
//! project.apply_changes(cb, &reg).unwrap();
//!
//! let view = project.create_view(&reg).unwrap();
//! let drawing = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
//! assert_eq!(drawing.persistent.sheets()[0].size(), [210.0, 297.0]);
//! ```

mod describe;
mod dimension;
mod drawing;
mod fields;
mod layout;
mod names;
mod number;
mod parts_table;
mod sheet;
pub mod tool;
mod transaction;
mod view;

pub use dimension::{
    Along, CutSide, Dimension, DimensionText, GivenTolerance, HoleSpot, ItemRef, Measures, Note,
    Quantity, Ray, Tolerance,
};
pub use drawing::{Drawing, LengthUnit, ProjectionAngle};
pub use layout::{Area, Rail, Seen, TITLE_BLOCK};
pub use names::view_name;
pub use number::{Finite, NotFinite};
pub use parts_table::{Part, PartNumber, PartsTable};
pub use sheet::{Paper, Scale, Sheet, TitleBlock, TitleField};
pub use transaction::{
    DimensionChange, DrawingTransaction, NoteChange, PartsTableChange, SheetChange, ViewChange,
};
pub use view::{Cut, Direction, Shows, Side, View};

use module::DataSection;
use project::DataId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The module of a Drawing document.
#[derive(Debug, Clone, Default)]
pub struct DrawingModule;

impl module::Module for DrawingModule {
    type PersistentData = Drawing;
    type PersistentUserData = NoState;
    type SessionData = NoState;
    type SharedData = NoState;

    fn name() -> String {
        "Drawing".to_string()
    }

    fn uuid() -> uuid::Uuid {
        uuid::uuid!("65d8d4bf-c362-4518-a7c9-44698e272c99")
    }

    // Each version only added fields with defaults and variants, so older args read unchanged.
    fn version() -> u32 {
        5
    }

    fn object_name(data: &Drawing, object: &Value) -> Option<String> {
        describe::object_name(data, object)
    }

    fn field_name(_: &Drawing, target: &Value) -> Option<String> {
        describe::field_name(target)
    }

    fn value_text(data: &Drawing, _: &Value, value: &Value) -> Option<String> {
        describe::value_text(data, value)
    }
}

impl project::DataReferences for DrawingModule {
    fn references(data: &Drawing) -> Vec<DataId> {
        data.sources()
    }
}

impl project::RemapReferences for DrawingModule {
    fn remap(data: &mut Drawing, map: &std::collections::HashMap<DataId, DataId>) {
        data.remap(map);
    }
}

impl project::WritesState for DrawingModule {
    /// The parts a parts list has a number for, also those the assembly lost since.
    fn left_behind(data: &Drawing) -> Vec<DataId> {
        let sheets = data.sheets().iter();
        let numbers = sheets.flat_map(|sheet| &sheet.parts_tables);
        let numbers = numbers.flat_map(|table| &table.numbers);
        numbers.map(|given| given.part.source).collect()
    }

    fn writes(data: &Drawing) -> Vec<DrawingTransaction> {
        data.writes()
    }
}

/// The user, session and shared data of a drawing, which hold nothing.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoState;

impl DataSection for NoState {
    type Args = ();

    fn apply(&mut self, (): Self::Args) {}

    fn undo_history_name((): &Self::Args) -> String {
        String::new()
    }
}
