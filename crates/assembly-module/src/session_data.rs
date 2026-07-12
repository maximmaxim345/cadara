//! Per-session assembly editing context.

use module::DataSection;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Per-session state, not persisted and not undo-tracked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionData {
    /// Instance selected in the assembly panel.
    pub selected: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SessionChange {
    Select(Option<Uuid>),
}

impl DataSection for SessionData {
    type Args = SessionChange;

    fn apply(&mut self, args: Self::Args) {
        match args {
            SessionChange::Select(id) => self.selected = id,
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            SessionChange::Select(_) => "Select instance",
        }
        .into()
    }
}
