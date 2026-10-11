use module::DataSection;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// Per-user state of a document, saved with the project but never undone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PersistentUserData {
    /// The camera as the user last left the document.
    pub view: Option<SavedView>,
}

/// A camera view independent of the window: orbit, distance and the projection the user chose.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SavedView {
    pub target: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// Distance from the target, of the perspective view showing as much as an orthographic one.
    pub distance: f32,
    pub orthographic: bool,
}

impl SavedView {
    /// Whether both show the same view, ignoring the rounding a restored camera adds.
    #[must_use]
    pub fn same_as(&self, other: &Self) -> bool {
        let length = self.distance.abs().max(other.distance.abs()) * 1e-4;
        let close = |a: f32, b: f32, tolerance: f32| (a - b).abs() <= tolerance;
        self.orthographic == other.orthographic
            && close(self.distance, other.distance, length)
            && close(self.yaw, other.yaw, 1e-5)
            && close(self.pitch, other.pitch, 1e-5)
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
        self.distance.to_bits().hash(state);
        self.orthographic.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Hash, Serialize, Deserialize)]
pub enum UserChange {
    SetView(SavedView),
}

impl DataSection for PersistentUserData {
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
