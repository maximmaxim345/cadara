use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// Where a body or instance sits: rotations about the X, Y and Z axes
/// through the origin, then a translation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub translation: [f64; 3],
    pub rotation_deg: [f64; 3],
}

impl Eq for Placement {}

impl Hash for Placement {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for c in self.translation.iter().chain(&self.rotation_deg) {
            c.to_bits().hash(state);
        }
    }
}
