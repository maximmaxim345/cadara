#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The comments of a document: threads its users pin to a face, an edge, a placed part or the
//! whole document (`docs/specs/comments.md`).
//!
//! Each document holds at most one annotations data, at the id fixed by its purpose and the
//! document, created with the first comment. It reads the names of the design and never changes
//! it. Where a pin sits is looked up in the finished model by [`PartPins`] or [`AssemblyPins`] and
//! never saved.

mod about;
mod data;
mod elsewhere;
mod look_up;
mod placed;
mod writing;

pub use about::{lost_with, open_counts, threads_about, Listed};
pub use data::{Annotations, AnnotationsChange, Comment, NoState, Pin, Siblings, Target, Thread};
pub use elsewhere::{answers_elsewhere, OtherAnswer};
pub use look_up::{NoCounterpart, PartPins, PinState};
pub use placed::{accepted_on_part, on_pattern_copy, pin_on_part, placements, AssemblyPins};
pub use writing::{
    annotations, annotations_id, plan_change, plan_change_in, write_change, PlannedChange,
    WriteCommentError,
};

/// The module of a document's comments.
#[derive(Debug, Clone, Default)]
pub struct AnnotationsModule;

impl module::Module for AnnotationsModule {
    type PersistentData = Annotations;
    type PersistentUserData = NoState;
    type SessionData = NoState;
    type SharedData = NoState;

    fn name() -> String {
        "Annotations".to_string()
    }

    fn uuid() -> uuid::Uuid {
        project::fixed::ANNOTATIONS_MODULE.uuid()
    }

    fn version() -> u32 {
        1
    }
}

impl project::RemapReferences for AnnotationsModule {
    fn remap(
        data: &mut Annotations,
        map: &std::collections::HashMap<project::DataId, project::DataId>,
    ) {
        data.remap(map);
    }
}

/// Registers the annotations module in `reg` with the remap a copy of a document needs.
pub fn register(reg: &mut project::ModuleRegistry) {
    reg.register::<AnnotationsModule>();
    reg.register_remap::<AnnotationsModule>();
}
