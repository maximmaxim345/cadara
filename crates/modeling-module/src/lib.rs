#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

pub mod assembly_fault;
pub mod body;
mod built_model;
mod connected_faces;
mod curve_crossings;
mod dependencies;
mod describe;
pub mod expression;
pub mod fields;
pub mod flat_pattern;
pub mod free_curve;
pub mod gear_rack;
pub mod gear_ring;
pub mod gear_tooth;
mod history_hooks;
pub mod holes;
pub mod inputs;
pub mod model_names;
mod moved_curve;
pub mod number;
pub mod number_text;
pub mod occurrence;
pub mod operation;
pub mod oval;
pub mod parameters;
pub mod persistent_data;
pub mod persistent_user_data;
pub mod placement;
pub mod profile;
pub mod saved_draft;
pub mod section_view;
pub mod session_data;
pub mod shared_data;
pub mod snap;
pub mod step_error;
pub mod tool;
pub mod topo;
pub mod transfer;
pub mod view_state;
mod walk;
mod writes_state;

#[doc(hidden)]
pub use walk::internal;

/// How far the view's triangles may stray from the model, in millimeters.
/// Fillet and Chamfer results are checked at it, so changing it changes which saved steps build.
pub const VIEW_DEFLECTION: f64 = 0.01;

#[derive(Debug, Clone, Default)]
pub struct ModelingModule {}

impl module::Module for ModelingModule {
    type PersistentData = persistent_data::PersistentData;
    type PersistentUserData = persistent_user_data::PersistentUserData;
    type SessionData = session_data::SessionData;
    type SharedData = shared_data::SharedData;

    fn name() -> String {
        texts::untranslated("Modeling").to_string()
    }

    fn uuid() -> uuid::Uuid {
        uuid::Uuid::parse_str("04d338d9-b7a9-4f5a-b04d-724466f4058f").expect("static UUID")
    }

    // Every version from 2 to 73 only added fields with defaults and variants, so older args and drafts read unchanged.
    // Version 74 bounds the work of a replay and what a change of another peer may hold, and reads them unchanged too, as
    // versions 75 to 78 do, which only added fields with defaults and, in 78, a variant.
    fn version() -> u32 {
        78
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
