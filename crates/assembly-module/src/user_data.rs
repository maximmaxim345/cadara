use modeling_module::persistent_user_data::SavedView;
use module::DataSection;
use serde::{Deserialize, Serialize};

/// Per-user state of an assembly, saved with the project but never undone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AssemblyUserData {
    /// The camera as the user last left the assembly.
    pub view: Option<SavedView>,
}

#[derive(Debug, Clone, PartialEq, Hash, Serialize, Deserialize)]
pub enum UserChange {
    SetView(SavedView),
}

impl DataSection for AssemblyUserData {
    type Args = UserChange;

    fn apply(&mut self, args: Self::Args) {
        match args {
            UserChange::SetView(view) => self.view = Some(view),
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            UserChange::SetView(_) => "Save view",
        }
        .into()
    }
}
