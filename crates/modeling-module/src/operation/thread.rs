//! The thread cut into a hole, shown on its wall without changing the shape.

use super::hole_size::HoleStandard;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// A screw thread with the numbers it had when it was picked, in mm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Thread {
    pub standard: HoleStandard,
    /// The designation of the screw in its standard, like `M5`.
    pub designation: String,
    /// The outer diameter of the thread.
    pub diameter: f64,
    pub pitch: f64,
}

impl Thread {
    /// The diameter between the crests of the thread in the hole, ISO 68-1.
    #[must_use]
    pub fn minor_diameter(&self) -> f64 {
        let depth = 1.25 * sketch_solver::math::cos(std::f64::consts::FRAC_PI_6) * self.pitch;
        self.diameter - depth
    }

    /// Why a hole of `diameter` can't hold the thread, `None` when it can.
    #[must_use]
    pub fn misfit(&self, diameter: f64) -> Option<String> {
        let [size, other] = if diameter >= self.diameter {
            ["wide", "smaller"]
        } else if diameter < self.minor_diameter() {
            ["narrow", "larger"]
        } else {
            return None;
        };
        Some(format!(
            "The hole is too {size} for its {self} thread. Enter a {other} diameter or turn Threaded off."
        ))
    }
}

impl Eq for Thread {}

impl Hash for Thread {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.standard.hash(state);
        self.designation.hash(state);
        self.diameter.to_bits().hash(state);
        self.pitch.to_bits().hash(state);
    }
}

/// The screw and the pitch, like `M5 x 0.8`.
impl std::fmt::Display for Thread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} x {}", self.designation, self.pitch)
    }
}
