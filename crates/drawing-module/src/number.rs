//! Numbers a saved file can hold.

use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// A number that is neither infinite nor NaN, which JSON would write as `null` and not read back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct Finite(f64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("The number is not finite.")]
pub struct NotFinite;

impl Finite {
    pub const ZERO: Self = Self(0.0);

    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Finite {
    type Error = NotFinite;

    fn try_from(number: f64) -> Result<Self, NotFinite> {
        // Adding zero turns -0 into 0, so equal numbers hash alike.
        number
            .is_finite()
            .then_some(Self(number + 0.0))
            .ok_or(NotFinite)
    }
}

impl From<Finite> for f64 {
    fn from(number: Finite) -> Self {
        number.0
    }
}

impl Eq for Finite {}

impl Hash for Finite {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_bits().hash(state);
    }
}
