//! Pattern steps: mirror, linear, and circular copies of earlier steps.
//!
//! A pattern replays the material its source steps added and removed at
//! transformed locations. Copied topology is tagged
//! [`NameTag::PatternInstance`] with the source subshape's name as parent.
//!
//! [`NameTag::PatternInstance`]: crate::topo::name::NameTag::PatternInstance

use super::sketch::SketchPlane;
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// A world coordinate axis through the origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorldAxis {
    X,
    Y,
    Z,
}

/// A rotation axis resolved against the model walked so far.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AxisRef {
    World(WorldAxis),
    /// Normal of a datum plane step, through its origin.
    Datum(Uuid),
    SketchLine {
        sketch: Uuid,
        entity: Uuid,
    },
    Edge(Box<TopoRef>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Pattern {
    Mirror {
        source_steps: Vec<Uuid>,
        plane: SketchPlane,
    },
    Linear {
        source_steps: Vec<Uuid>,
        direction: [f64; 3],
        count: u32,
        spacing: f64,
    },
    Circular {
        source_steps: Vec<Uuid>,
        axis: AxisRef,
        count: u32,
        /// Total sweep in radians, divided evenly over `count` instances.
        angle: f64,
    },
}

impl Eq for Pattern {}

impl Hash for Pattern {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Mirror {
                source_steps,
                plane,
            } => {
                0u8.hash(state);
                source_steps.hash(state);
                plane.hash(state);
            }
            Self::Linear {
                source_steps,
                direction,
                count,
                spacing,
            } => {
                1u8.hash(state);
                source_steps.hash(state);
                for c in direction {
                    c.to_bits().hash(state);
                }
                count.hash(state);
                spacing.to_bits().hash(state);
            }
            Self::Circular {
                source_steps,
                axis,
                count,
                angle,
            } => {
                2u8.hash(state);
                source_steps.hash(state);
                axis.hash(state);
                count.hash(state);
                angle.to_bits().hash(state);
            }
        }
    }
}

impl Default for Pattern {
    fn default() -> Self {
        Self::Mirror {
            source_steps: Vec::new(),
            plane: SketchPlane::default(),
        }
    }
}

impl Pattern {
    #[must_use]
    pub fn source_steps(&self) -> &[Uuid] {
        match self {
            Self::Mirror { source_steps, .. }
            | Self::Linear { source_steps, .. }
            | Self::Circular { source_steps, .. } => source_steps,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PatternChange {
    Set(Pattern),
}

impl crate::operation::Operation for Pattern {
    type Change = PatternChange;

    fn apply_change(&mut self, change: PatternChange) {
        match change {
            PatternChange::Set(p) => *self = p,
        }
    }
}
