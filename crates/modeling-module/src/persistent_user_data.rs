use crate::body::PartId;
use crate::section_view::{SectionChange, SectionView};
use module::DataSection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub use render_setup::SavedView;

/// Per-user state of a document, saved with the project but never undone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PersistentUserData {
    /// The camera as the user last left the document.
    pub view: Option<SavedView>,
    pub sections: Vec<SectionView>,
    /// Whether the user showed a step, absent steps follow the default.
    pub step_visibility: BTreeMap<Uuid, bool>,
    pub hidden_parts: BTreeSet<PartId>,
}

#[derive(Debug, Clone, PartialEq, Hash, Serialize, Deserialize)]
pub enum UserChange {
    SetView(SavedView),
    Section(SectionChange),
    /// Shows (`Some(true)`) or hides a step, `None` follows the default.
    SetStepVisibility(Uuid, Option<bool>),
    SetPartHidden(PartId, bool),
}

impl PersistentUserData {
    /// The changes that make this user state from none, as a copy of the document starts with it.
    #[must_use]
    pub fn changes(&self) -> Vec<UserChange> {
        // Named field by field, so a new field can't be left out of the copy.
        let Self {
            view,
            sections,
            step_visibility,
            hidden_parts,
        } = self;
        let view = view.map(UserChange::SetView);
        let sections = sections
            .iter()
            .map(|section| UserChange::Section(SectionChange::Set(section.clone())));
        let steps = step_visibility
            .iter()
            .map(|(step, shown)| UserChange::SetStepVisibility(*step, Some(*shown)));
        let parts = hidden_parts
            .iter()
            .map(|part| UserChange::SetPartHidden(part.clone(), true));
        view.into_iter()
            .chain(sections)
            .chain(steps)
            .chain(parts)
            .collect()
    }
}

impl DataSection for PersistentUserData {
    type Args = UserChange;

    fn apply(&mut self, args: Self::Args) {
        match args {
            UserChange::SetView(view) => self.view = Some(view),
            UserChange::Section(change) => change.apply(&mut self.sections),
            UserChange::SetStepVisibility(id, Some(shown)) => {
                self.step_visibility.insert(id, shown);
            }
            UserChange::SetStepVisibility(id, None) => {
                self.step_visibility.remove(&id);
            }
            UserChange::SetPartHidden(part, true) => {
                self.hidden_parts.insert(part);
            }
            UserChange::SetPartHidden(part, false) => {
                self.hidden_parts.remove(&part);
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            UserChange::SetView(_) => "Save view",
            UserChange::Section(change) => change.history_name(),
            UserChange::SetStepVisibility(..) | UserChange::SetPartHidden(..) => {
                "Toggle visibility"
            }
        }
        .into()
    }
}
