use serde::{Deserialize, Serialize};
use std::{fmt::Debug, hash::Hash};

pub mod chamfer;
pub mod datum;
pub mod extrude;
pub mod fillet;
pub mod hole;
pub mod insert;
pub mod joint;
pub mod loft;
pub mod pattern;
pub mod revolve;
pub mod shell;
pub mod sketch;
pub mod sketch_edit;
pub mod sketch_solve;
pub mod sweep;

pub trait Operation:
    Clone + Debug + Eq + Hash + Serialize + for<'de> Deserialize<'de> + Send + Sync
{
    type Change: Clone + Debug + Eq + Hash + Serialize + for<'de> Deserialize<'de> + Send + Sync;
    fn apply_change(&mut self, change: Self::Change);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum ModelingOperation {
    Sketch(sketch::Sketch),
    Extrude(extrude::Extrude),
    Fillet(fillet::Fillet),
    Chamfer(chamfer::Chamfer),
    Datum(datum::DatumPlane),
    Hole(hole::Hole),
    Shell(shell::Shell),
    Revolve(revolve::Revolve),
    Sweep(sweep::Sweep),
    Loft(loft::Loft),
    Pattern(pattern::Pattern),
    Insert(insert::Insert),
    Joint(joint::Joint),
}

impl ModelingOperation {
    /// How the operation combines with the part, for operations that offer a choice.
    #[must_use]
    pub const fn mode(&self) -> Option<extrude::ExtrudeMode> {
        match self {
            Self::Extrude(e) => Some(e.mode),
            Self::Revolve(r) => Some(r.mode),
            Self::Sweep(s) => Some(s.mode),
            Self::Loft(l) => Some(l.mode),
            _ => None,
        }
    }
}
