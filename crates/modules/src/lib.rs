#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The modules of every project the app opens, and the kinds of document
//! they make, registered in one place.

mod copying;

pub use copying::{copy_document, Copied, CopyDocumentError};

/// The registry of every module a project may hold data of.
#[must_use]
pub fn registry() -> project::ModuleRegistry {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    reg.register_field_writes::<modeling_module::ModelingModule>();
    reg.register_edits_objects::<modeling_module::ModelingModule>();
    reg.register_solves_parts::<modeling_module::ModelingModule>();
    reg.register_references::<assembly_module::AssemblyModule>();
    reg.register_references::<drawing_module::DrawingModule>();
    reg.register_field_writes::<assembly_module::AssemblyModule>();
    reg.register_edits_objects::<assembly_module::AssemblyModule>();
    reg.register_remap::<assembly_module::AssemblyModule>();
    reg.register_remap::<drawing_module::DrawingModule>();
    reg.register_field_writes::<drawing_module::DrawingModule>();
    reg.register_writes_state::<modeling_module::ModelingModule>();
    reg.register_writes_state::<assembly_module::AssemblyModule>();
    reg.register_writes_state::<drawing_module::DrawingModule>();
    materials::register(&mut reg);
    project_info::register(&mut reg);
    render_setup::register(&mut reg);
    annotations::register(&mut reg);
    reg
}

/// How the data of each kind of document builds, for a model cache of a project of [`registry`].
#[must_use]
pub fn kinds() -> model_cache::Kinds {
    model_cache::Kinds::new()
        .with(model_cache::PartKind)
        .with(model_cache::AssemblyKind)
        .with(model_cache::DrawingKind)
}
