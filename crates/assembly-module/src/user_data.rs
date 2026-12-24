use modeling_module::persistent_user_data::SavedView;
use modeling_module::section_view::{SectionChange, SectionView};
use module::DataSection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

/// Per-user state of an assembly, saved with the project but never undone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AssemblyUserData {
    /// The camera as the user last left the assembly.
    pub view: Option<SavedView>,
    pub sections: Vec<SectionView>,
    /// Instances the user hid.
    pub hidden: BTreeSet<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Hash, Serialize, Deserialize)]
pub enum UserChange {
    SetView(SavedView),
    Section(SectionChange),
    SetHidden(Uuid, bool),
}

impl AssemblyUserData {
    /// The changes that make this user state from none, as a copy of the assembly starts with it.
    #[must_use]
    pub fn changes(&self) -> Vec<UserChange> {
        // Named field by field, so a new field can't be left out of the copy.
        let Self {
            view,
            sections,
            hidden,
        } = self;
        let sections = sections
            .iter()
            .map(|section| UserChange::Section(SectionChange::Set(section.clone())));
        let hidden = hidden.iter().map(|id| UserChange::SetHidden(*id, true));
        view.map(UserChange::SetView)
            .into_iter()
            .chain(sections)
            .chain(hidden)
            .collect()
    }
}

impl DataSection for AssemblyUserData {
    type Args = UserChange;

    fn apply(&mut self, args: Self::Args) {
        match args {
            UserChange::SetView(view) => self.view = Some(view),
            UserChange::Section(change) => change.apply(&mut self.sections),
            UserChange::SetHidden(id, true) => {
                self.hidden.insert(id);
            }
            UserChange::SetHidden(id, false) => {
                self.hidden.remove(&id);
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            UserChange::SetView(_) => "Save view",
            UserChange::Section(change) => change.history_name(),
            UserChange::SetHidden(..) => "Toggle part visibility",
        }
        .into()
    }
}
