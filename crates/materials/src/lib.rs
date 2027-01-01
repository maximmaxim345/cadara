#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The Materials module: one material library per project, a data without an owner document at
//! an id fixed by the project's root, and the built in materials the app ships
//! (`docs/specs/materials.md`).
//!
//! A built in material enters the library the first time it is used, with its built in values,
//! so a project never depends on the app's list:
//!
//! ```
//! use materials::{built_in_named, library, library_id, plan_use, MaterialsModule};
//! use project::{ChangeBuilder, ModuleRegistry, Project};
//!
//! let mut reg = ModuleRegistry::new();
//! reg.register::<MaterialsModule>();
//! let mut project = Project::new();
//! let id = library_id(&project);
//! let pla = built_in_named("PLA").unwrap();
//!
//! let view = project.create_view(&reg).unwrap();
//! assert!(library(&view, id).is_none(), "opening writes nothing");
//! let mut cb = ChangeBuilder::from(&view);
//! assert!(plan_use(&view, id, pla.id, &mut cb).unwrap());
//! project.apply_changes_in(cb, id, &reg).unwrap();
//!
//! let view = project.create_view(&reg).unwrap();
//! let copied = library(&view, id).unwrap().get(pla.id).unwrap();
//! assert_eq!(copied.density, Some(1240.0));
//! ```

mod bodies;
mod built_in;
mod copying;
mod density;
mod describe;
mod draft;
mod fields;
mod library;
mod look;
mod write;

pub use bodies::{
    colors_named, densities, library_in, of_bodies, of_occurrence, of_solids, recolored, Preview,
    Previewed, Resolved, Source, Unweighed,
};
pub use built_in::{built_in, built_in_named, BuiltIn, BUILT_IN};
pub use copying::{plan_copied, CopyMaterialsError};
pub use density::{density_text, DensityUnit};
pub use draft::{Choice, DraftError, MaterialDraft};
pub use fields::target;
pub use library::{Library, LibraryChange, Material, MaterialChange, MAX_DENSITY};
pub use look::{
    in_unit_range, linear_from_srgb, linear_from_srgb_hex, srgb8, srgb_from_linear, srgb_hex, Look,
};
pub use write::{
    assign, check_edit, library, library_id, plan_add, plan_delete, plan_edit, plan_keep,
    plan_keep_as_is, plan_keep_named, plan_use, AddError, DeleteError, EditError, InvalidValue,
    UseError,
};

use module::{DataSection, Module};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The module of the material library.
#[derive(Clone, Default, Debug)]
pub struct MaterialsModule;

impl Module for MaterialsModule {
    type PersistentData = Library;
    type PersistentUserData = NoMaterialState;
    type SessionData = NoMaterialState;
    type SharedData = NoMaterialState;

    fn name() -> String {
        "Materials".to_string()
    }

    fn uuid() -> Uuid {
        project::fixed::MATERIALS_MODULE.uuid()
    }

    fn version() -> u32 {
        1
    }

    fn object_name(data: &Library, object: &serde_json::Value) -> Option<String> {
        describe::object_name(data, object)
    }

    fn field_name(_: &Library, target: &serde_json::Value) -> Option<String> {
        describe::field_name(target)
    }

    fn value_text(
        _: &Library,
        target: &serde_json::Value,
        value: &serde_json::Value,
    ) -> Option<String> {
        describe::value_text(target, value)
    }
}

/// The user, session and shared data of the library, which hold nothing: every user sees the
/// same materials.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoMaterialState;

impl DataSection for NoMaterialState {
    type Args = ();

    fn apply(&mut self, (): Self::Args) {}

    fn undo_history_name((): &Self::Args) -> String {
        String::new()
    }
}

/// Registers the module with its field writes in `reg`.
pub fn register(reg: &mut project::ModuleRegistry) {
    reg.register::<MaterialsModule>();
    reg.register_field_writes::<MaterialsModule>();
}
