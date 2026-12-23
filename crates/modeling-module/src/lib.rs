#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

pub mod body;
mod built_model;
mod curve_crossings;
mod dependencies;
pub mod expression;
pub mod free_curve;
pub mod inputs;
mod moved_curve;
pub mod number;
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
mod shared_data;
pub mod snap;
pub mod step_error;
pub mod tool;
pub mod topo;
pub mod transfer;
mod walk;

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
        "Modeling".to_string()
    }

    fn uuid() -> uuid::Uuid {
        uuid::Uuid::parse_str("04d338d9-b7a9-4f5a-b04d-724466f4058f").expect("static UUID")
    }

    // Version 2 only added fields with defaults and variants, version 3 lets a sketch pattern copy projected edges, version 4 adds splines, version 5 projects edges of any shape, version 6 adds texts, version 7 adds ellipses, version 8 holds points and Tangents along splines, projected curves and ellipses, version 9 offsets them and version 10 adds texts in own fonts and along arcs and splines, so older args and drafts read unchanged.
    fn version() -> u32 {
        10
    }
}
