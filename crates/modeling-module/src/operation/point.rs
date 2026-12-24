//! Points steps read from the model or from a sketch.

use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A point resolved against the model walked so far.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PointRef {
    Vertex(Box<TopoRef>),
    /// A point of an earlier sketch, also the center of a circle or arc drawn there.
    SketchPoint {
        sketch: Uuid,
        point: Uuid,
    },
    /// The center of a circular edge.
    CircleCenter(Box<TopoRef>),
    /// The point of a datum point step.
    Datum(Uuid),
}

impl PointRef {
    /// The part of the model the point lies on, `None` for a sketch or datum point.
    #[must_use]
    pub fn topology(&self) -> Option<&TopoRef> {
        match self {
            Self::Vertex(reference) | Self::CircleCenter(reference) => Some(reference),
            Self::SketchPoint { .. } | Self::Datum(_) => None,
        }
    }

    /// The step the point comes from.
    #[must_use]
    pub fn step(&self) -> Uuid {
        match self {
            Self::Vertex(reference) | Self::CircleCenter(reference) => reference.name.step,
            Self::SketchPoint { sketch: step, .. } | Self::Datum(step) => *step,
        }
    }

    /// Whether `other` names the same point, whatever the model around it was when picked.
    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Vertex(a), Self::Vertex(b)) | (Self::CircleCenter(a), Self::CircleCenter(b)) => {
                a.name == b.name && a.selector.chooses_like(&b.selector)
            }
            (a, b) => a == b,
        }
    }
}
