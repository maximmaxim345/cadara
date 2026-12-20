use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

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
    /// Whether every number can be written as JSON.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        let numbers = [self.yaw, self.pitch, self.roll, self.distance];
        self.target
            .iter()
            .chain(&numbers)
            .chain(self.window.iter().flatten())
            .all(|n| n.is_finite())
    }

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
