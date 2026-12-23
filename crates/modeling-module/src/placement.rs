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

/// The numbers of a [`Placement`] a move changed, the others left as they are.
///
/// The angles only mean something together, so a turn holds all three.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct MovedNumbers {
    pub translation: [Option<f64>; 3],
    pub rotation_deg: Option<[f64; 3]>,
}

impl Eq for MovedNumbers {}

impl Hash for MovedNumbers {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.translation.map(|c| c.map(f64::to_bits)).hash(state);
        self.rotation_deg.map(|r| r.map(f64::to_bits)).hash(state);
    }
}

/// Whether a dialog or drag that leads from `a` to `b` moved a number, in millimeters or degrees.
/// Less is the rounding of its math. Only writers ask, applying a move never does.
#[must_use]
pub fn differs(a: f64, b: f64) -> bool {
    let apart = (a - b).abs();
    // Not a number differs from everything.
    apart > 1e-9 || apart.is_nan()
}

impl MovedNumbers {
    /// What leads from `from` to `to`.
    #[must_use]
    pub fn between(from: &Placement, to: &Placement) -> Self {
        let turns = (0..3).any(|i| differs(from.rotation_deg[i], to.rotation_deg[i]));
        Self {
            translation: [0, 1, 2].map(|i| {
                let (from, to) = (from.translation[i], to.translation[i]);
                differs(from, to).then_some(to)
            }),
            rotation_deg: turns.then_some(to.rotation_deg),
        }
    }

    pub fn apply(&self, placement: &mut Placement) {
        for (at, moved) in placement.translation.iter_mut().zip(self.translation) {
            if let Some(moved) = moved {
                *at = moved;
            }
        }
        if let Some(turned) = self.rotation_deg {
            placement.rotation_deg = turned;
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.translation.iter().all(Option::is_none) && self.rotation_deg.is_none()
    }

    /// Whether this sets every number `earlier` sets.
    #[must_use]
    pub fn covers(&self, earlier: &Self) -> bool {
        let mut shifts = self.translation.iter().zip(&earlier.translation);
        shifts.all(|(own, earlier)| own.is_some() || earlier.is_none())
            && (self.rotation_deg.is_some() || earlier.rotation_deg.is_none())
    }

    /// Leaves in the moves of one draft, given in their order, each number only once, in the last
    /// move that sets it, and no number for which `stays` holds. Numbers count X, Y, Z, then the
    /// angles about them, which only go together.
    pub fn settle<'a>(
        moves: impl DoubleEndedIterator<Item = &'a mut Self>,
        stays: impl Fn(usize) -> bool,
    ) {
        let mut shifted = [0, 1, 2].map(&stays);
        let mut turned = (3..6).all(stays);
        for moved in moves.rev() {
            for (value, done) in moved.translation.iter_mut().zip(&mut shifted) {
                keep_last(value, done);
            }
            keep_last(&mut moved.rotation_deg, &mut turned);
        }
    }
}

/// Empties `value` when `done` says a later move set it, else notes whether it is set.
pub(crate) const fn keep_last<T: Copy>(value: &mut Option<T>, done: &mut bool) {
    let set = value.is_some();
    if *done {
        *value = None;
    }
    *done |= set;
}
