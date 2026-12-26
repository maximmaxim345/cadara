//! What the sketch solve of a change settled on when it was made, stored in the change so replay
//! applies it without solving (`docs/specs/saved-format.md` section 13).

use crate::operation::sketch::{Point2D, SketchChange};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// The points and circles a solve moved, with their settled positions and radii.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Settled {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<SettledPoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub radii: Vec<SettledRadius>,
}

/// What the solve of the sketch `step` settled on.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SettledStep {
    pub step: Uuid,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<SettledPoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub radii: Vec<SettledRadius>,
    /// The sketch did not solve and keeps its plain expressions, so the walk still reports it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsolved: bool,
}

/// A point's id and its settled x and y.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SettledPoint(pub Uuid, pub f64, pub f64);

/// A circle's id and its settled radius.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SettledRadius(pub Uuid, pub f64);

impl Eq for SettledPoint {}

impl Hash for SettledPoint {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
        self.1.to_bits().hash(state);
        self.2.to_bits().hash(state);
    }
}

impl Eq for SettledRadius {}

impl Hash for SettledRadius {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
        self.1.to_bits().hash(state);
    }
}

impl Settled {
    /// Whether the solve moved nothing.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.points.is_empty() && self.radii.is_empty()
    }

    /// The `MovePoint` and `SetCircleRadius` changes of a solve, in their order.
    pub(crate) fn of(moves: &[SketchChange]) -> Self {
        let mut settled = Self::default();
        for change in moves {
            match change {
                SketchChange::MovePoint { id, pos } => {
                    settled.points.push(SettledPoint(*id, pos.x, pos.y));
                }
                SketchChange::SetCircleRadius { id, radius } => {
                    settled.radii.push(SettledRadius(*id, *radius));
                }
                _ => {}
            }
        }
        settled
    }

    /// The changes that move the sketch where the solve settled, points first like the solve gives them.
    pub(crate) fn moves(&self) -> impl Iterator<Item = SketchChange> + '_ {
        let points = self
            .points
            .iter()
            .map(|&SettledPoint(id, x, y)| SketchChange::MovePoint {
                id,
                pos: Point2D { x, y },
            });
        let radii = self
            .radii
            .iter()
            .map(|&SettledRadius(id, radius)| SketchChange::SetCircleRadius { id, radius });
        points.chain(radii)
    }
}

impl SettledStep {
    pub(crate) fn new(step: Uuid, settled: Settled) -> Self {
        let Settled { points, radii } = settled;
        Self {
            step,
            points,
            radii,
            unsolved: false,
        }
    }

    pub(crate) const fn unsolved(step: Uuid) -> Self {
        Self {
            step,
            points: Vec::new(),
            radii: Vec::new(),
            unsolved: true,
        }
    }

    pub(crate) fn settled(&self) -> Settled {
        Settled {
            points: self.points.clone(),
            radii: self.radii.clone(),
        }
    }
}
