//! How a body made of bent sheet is laid flat.

use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// The choices a flat pattern is made with. Thickness and radii are read from the body.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FlatPattern {
    /// The face that stays where it is, `None` for the largest flat one.
    pub base: Option<TopoRef>,
    pub bend: BendAllowance,
}

/// How much of the flat sheet a bend takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BendAllowance {
    KFactor(KFactor),
}

impl BendAllowance {
    #[must_use]
    pub const fn k_factor(self) -> f64 {
        let Self::KFactor(k_factor) = self;
        k_factor.0
    }
}

impl Default for BendAllowance {
    /// What bending programs start with for mild steel.
    fn default() -> Self {
        Self::KFactor(KFactor(0.44))
    }
}

/// How far from the inside of a bend the material keeps its length, as a share of its thickness.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct KFactor(f64);

impl KFactor {
    /// `None` for a share outside of the sheet, and for one that is no number, which a saved
    /// project can't hold.
    #[must_use]
    pub fn new(share: f64) -> Option<Self> {
        (0.0..=1.0).contains(&share).then_some(Self(share))
    }

    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl PartialEq for KFactor {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for KFactor {}

impl Hash for KFactor {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_bits().hash(state);
    }
}
