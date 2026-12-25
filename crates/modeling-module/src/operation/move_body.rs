//! Move steps: one body of the document turned and shifted in place.
//!
//! The body keeps its identity and the names of its faces and edges, so
//! later steps picked on it follow it.

use crate::body::BodyId;
use crate::placement::{MovedNumbers, Placement};
use occara::shape::Shape;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MoveBody {
    /// The body that moves, `None` until one is picked.
    pub body: Option<BodyId>,
    /// The point the rotations turn about, picked with the body.
    pub pivot: [f64; 3],
    /// Rotations about the pivot, then the shift.
    pub placement: Placement,
}

impl Eq for MoveBody {}

impl Hash for MoveBody {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.body.hash(state);
        for c in self.pivot {
            c.to_bits().hash(state);
        }
        self.placement.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MoveBodyChange {
    SetBody {
        body: Option<BodyId>,
        pivot: [f64; 3],
    },
    /// The whole placement, which builds before [`Self::MoveNumbers`] wrote for every move.
    SetPlacement(Placement),
    /// Only the numbers that moved, so moves along other axes made apart both stay.
    MoveNumbers(MovedNumbers),
}

impl Eq for MoveBodyChange {}

impl Hash for MoveBodyChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetBody { body, pivot } => {
                0u8.hash(state);
                body.hash(state);
                for c in pivot {
                    c.to_bits().hash(state);
                }
            }
            Self::SetPlacement(placement) => {
                1u8.hash(state);
                placement.hash(state);
            }
            Self::MoveNumbers(moved) => {
                2u8.hash(state);
                moved.hash(state);
            }
        }
    }
}

impl crate::operation::Operation for MoveBody {
    type Change = MoveBodyChange;

    fn apply_change(&mut self, change: MoveBodyChange) {
        match change {
            MoveBodyChange::SetBody { body, pivot } => {
                self.body = body;
                self.pivot = pivot;
            }
            MoveBodyChange::SetPlacement(placement) => self.placement = placement,
            MoveBodyChange::MoveNumbers(moved) => moved.apply(&mut self.placement),
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<MoveBodyChange> {
        let mut changes = vec![];
        if self.body != target.body
            || self.pivot.map(f64::to_bits) != target.pivot.map(f64::to_bits)
        {
            changes.push(MoveBodyChange::SetBody {
                body: target.body.clone(),
                pivot: target.pivot,
            });
        }
        let moved = MovedNumbers::between(&self.placement, &target.placement);
        if !moved.is_empty() {
            changes.push(MoveBodyChange::MoveNumbers(moved));
        }
        changes
    }
}

impl MoveBodyChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetBody { .. } => "Set moved body",
            Self::SetPlacement(_) | Self::MoveNumbers(_) => "Move body",
        }
    }

    /// Whether this sets all that `earlier` set.
    #[must_use]
    pub fn covers(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::SetPlacement(_), Self::SetPlacement(_) | Self::MoveNumbers(_))
            | (Self::SetBody { .. }, Self::SetBody { .. }) => true,
            (Self::MoveNumbers(own), Self::MoveNumbers(earlier)) => own.covers(earlier),
            _ => false,
        }
    }
}

/// The world point a body's rotations turn about by default: its bounding box center.
#[must_use]
pub fn default_pivot(shape: &Shape) -> Option<[f64; 3]> {
    let (min, max) = shape.bounding_box()?;
    Some([0, 1, 2].map(|i| f64::midpoint(min[i], max[i])))
}
