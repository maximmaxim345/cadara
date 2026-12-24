use crate::body::PartId;
use crate::section_view::{SectionChange, SectionView};
use module::DataSection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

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

/// A camera view: orbit, distance, the projection the user chose and the size of the view it was saved in.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SavedView {
    pub target: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    /// Distance from the target, of the perspective view showing as much as an orthographic one.
    pub distance: f32,
    pub orthographic: bool,
    /// Logical width and height of the view it was saved in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<[f32; 2]>,
    /// Shown orthographic until the next orbit, like a view cube face, while perspective is chosen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub face_view: bool,
}

impl SavedView {
    /// Whether both show the same view, ignoring the rounding a restored camera adds and the window.
    #[must_use]
    pub fn same_as(&self, other: &Self) -> bool {
        let length = self.distance.abs().max(other.distance.abs()) * 1e-4;
        let close = |a: f32, b: f32, tolerance: f32| (a - b).abs() <= tolerance;
        self.orthographic == other.orthographic
            && self.face_view == other.face_view
            && close(self.distance, other.distance, length)
            && close(self.yaw, other.yaw, 1e-5)
            && close(self.pitch, other.pitch, 1e-5)
            && close(self.roll, other.roll, 1e-5)
            && (0..3).all(|i| close(self.target[i], other.target[i], length))
    }
}

impl Hash for SavedView {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for value in self.target {
            value.to_bits().hash(state);
        }
        self.yaw.to_bits().hash(state);
        self.pitch.to_bits().hash(state);
        self.roll.to_bits().hash(state);
        self.distance.to_bits().hash(state);
        self.orthographic.hash(state);
        self.face_view.hash(state);
        self.window.map(|size| size.map(f32::to_bits)).hash(state);
    }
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
