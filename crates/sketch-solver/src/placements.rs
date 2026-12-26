//! What a system remembers of a curve, so points held on it share the work of placing it and searching it.
//!
//! It only saves time: every answer is the one working it out again would give.

use crate::curve::PlacedCurve;
use std::fmt::{self, Debug, Formatter};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// `None` where the points make no curve.
pub type Placed = Option<Arc<dyn PlacedCurve>>;

/// The last placements of one curve and the places found on it.
#[derive(Default)]
pub struct Placements(Mutex<Known>);

#[derive(Clone, Default)]
struct Known {
    /// With the values they were worked out from, the last used first. Two, since a derivative goes back and forth between two values of a variable.
    placed: [Option<(Vec<f64>, Placed)>; 2],
    /// The parameter last found nearest to a point, by the point's place in the system. No number for a point not asked for yet.
    nearest: Vec<f64>,
}

impl Placements {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The curve at `values`, worked out by `place` unless it was for one of the last two.
    pub fn at(&self, values: Vec<f64>, place: impl FnOnce(&[f64]) -> Placed) -> Placed {
        let mut known = self.known();
        for index in 0..known.placed.len() {
            let found = known.placed[index]
                .as_ref()
                .filter(|(from, _)| same(from, &values))
                .map(|(_, placed)| placed.clone());
            if let Some(placed) = found {
                known.placed.swap(0, index);
                return placed;
            }
        }
        // Placing may take long, and others can go on with what is known.
        drop(known);
        let placed = place(&values);
        let mut known = self.known();
        known.placed.swap(0, 1);
        known.placed[0] = Some((values, placed.clone()));
        placed
    }

    /// The parameter found before for the point at `index`.
    pub fn nearest(&self, index: usize) -> Option<f64> {
        let found = self.known().nearest.get(index).copied();
        found.filter(|param| !param.is_nan())
    }

    pub fn found(&self, index: usize, param: f64) {
        let nearest = &mut self.known().nearest;
        if nearest.len() <= index {
            nearest.resize(index + 1, f64::NAN);
        }
        nearest[index] = param;
    }
}

/// Whether these are the same bits, as a zero of the other sign may give another curve.
fn same(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits())
}

impl Clone for Placements {
    fn clone(&self) -> Self {
        Self(Mutex::new(self.known().clone()))
    }
}

impl Debug for Placements {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("Placements").finish_non_exhaustive()
    }
}
