#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The render setup of a document: the views its users save under a name and recall
//! (`docs/specs/named-views.md`).
//!
//! Each document holds at most one render setup data, at the id fixed by its purpose and the
//! document, created on the first saved view. The module of the document's primary data writes
//! and applies what a view shows through [`ViewKind`].

mod data;
mod fields;
mod kind;
mod saved_view;
mod stored;
mod writing;

pub use data::{
    KindState, KindView, NamedView, NoState, RenderSetup, RenderSetupChange, ViewContent, ViewField,
};
pub use kind::{
    kind_view, recall_changes, section_copy_id, NotFinite, RecallError, Recalled, SessionArgs,
    UserArgs, ViewKind,
};
pub use saved_view::SavedView;
pub use writing::{
    change_view, plan_change, plan_save, save_view, setup, setup_id, ChangeViewError, PlannedSave,
    SaveError,
};

/// The module of a document's render setup.
#[derive(Debug, Clone, Default)]
pub struct RenderSetupModule;

impl module::Module for RenderSetupModule {
    type PersistentData = RenderSetup;
    type PersistentUserData = NoState;
    type SessionData = NoState;
    type SharedData = NoState;

    fn name() -> String {
        "Render setup".to_string()
    }

    fn uuid() -> uuid::Uuid {
        project::fixed::RENDER_SETUP_MODULE.uuid()
    }

    fn version() -> u32 {
        1
    }
}

/// A copy in another project holds the views that are not deleted.
impl project::WritesState for RenderSetupModule {
    fn settle(data: &mut RenderSetup, _own: &[project::DataId]) -> Result<(), String> {
        data.forget_deleted();
        Ok(())
    }

    fn writes(data: &RenderSetup) -> Vec<RenderSetupChange> {
        data.writes()
    }
}

/// Registers the render setup module in `reg` with its field writes and what a copy holds.
pub fn register(reg: &mut project::ModuleRegistry) {
    reg.register::<RenderSetupModule>();
    reg.register_field_writes::<RenderSetupModule>();
    reg.register_writes_state::<RenderSetupModule>();
}
