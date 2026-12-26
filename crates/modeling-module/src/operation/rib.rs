//! Rib steps: a wall from an open sketch curve to the body.

use super::sweep::CurveChain;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// Where a rib's thickness goes from its sketch's plane.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RibSide {
    /// Half to each side.
    #[default]
    Both,
    /// Along the plane's normal.
    One,
    /// Against the plane's normal.
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rib {
    /// The free edge of the rib. Empty until picked.
    pub curve: CurveChain,
    /// Whether the rib grows to the right of its first curve, a line walked from its start and an
    /// arc counterclockwise, seen against the plane's normal. Else it grows to the left.
    pub flipped: bool,
    pub side: RibSide,
    /// In mm.
    pub thickness: f64,
}

impl Rib {
    /// The lower and upper end of the thickness along the sketch plane's normal.
    #[must_use]
    pub fn range(&self) -> (f64, f64) {
        match self.side {
            RibSide::Both => (-self.thickness / 2.0, self.thickness / 2.0),
            RibSide::One => (0.0, self.thickness),
            RibSide::Other => (-self.thickness, 0.0),
        }
    }
}

impl Default for Rib {
    fn default() -> Self {
        Self {
            curve: CurveChain::default(),
            flipped: false,
            side: RibSide::Both,
            thickness: 2.0,
        }
    }
}

impl Eq for Rib {}

impl Hash for Rib {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.curve.hash(state);
        self.flipped.hash(state);
        self.side.hash(state);
        self.thickness.to_bits().hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RibChange {
    SetCurve(CurveChain),
    SetFlipped(bool),
    SetSide(RibSide),
    SetThickness(f64),
}

impl Eq for RibChange {}

impl Hash for RibChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetCurve(curve) => curve.hash(state),
            Self::SetFlipped(flipped) => flipped.hash(state),
            Self::SetSide(side) => side.hash(state),
            Self::SetThickness(t) => t.to_bits().hash(state),
        }
    }
}

impl crate::operation::Operation for Rib {
    type Change = RibChange;

    fn apply_change(&mut self, change: RibChange) {
        match change {
            RibChange::SetCurve(curve) => self.curve = curve,
            RibChange::SetFlipped(flipped) => self.flipped = flipped,
            RibChange::SetSide(side) => self.side = side,
            RibChange::SetThickness(t) => self.thickness = t,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<RibChange> {
        let mut changes = vec![];
        if self.curve != target.curve {
            changes.push(RibChange::SetCurve(target.curve.clone()));
        }
        if self.flipped != target.flipped {
            changes.push(RibChange::SetFlipped(target.flipped));
        }
        if self.side != target.side {
            changes.push(RibChange::SetSide(target.side));
        }
        if self.thickness.to_bits() != target.thickness.to_bits() {
            changes.push(RibChange::SetThickness(target.thickness));
        }
        changes
    }
}

impl RibChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetCurve(_) => "Set curve",
            Self::SetFlipped(_) => "Flip rib",
            Self::SetSide(_) => "Set thickness side",
            Self::SetThickness(_) => "Set thickness",
        }
    }
}
