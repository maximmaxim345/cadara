#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The modules of every project the app opens, registered in one place.

/// The registry of every module a project may hold data of.
#[must_use]
pub fn registry() -> project::ModuleRegistry {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    reg.register_references::<assembly_module::AssemblyModule>();
    reg
}
