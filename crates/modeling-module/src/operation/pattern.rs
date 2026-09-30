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
    /// Normal of a world plane, datum, or planar face, through its origin.
    PlaneNormal(Box<SketchPlane>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Pattern {
    Mirror {
        source_steps: Vec<Uuid>,
        plane: SketchPlane,
    },
    Linear {
        source_steps: Vec<Uuid>,
        /// The copies' direction while `along` is unset.
        direction: [f64; 3],
        /// Model geometry the copies follow.
        #[serde(default)]
        along: Option<AxisRef>,
        /// Reverses the direction `along` gives.
        #[serde(default)]
        flip: bool,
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
                along,
                flip,
                count,
                spacing,
            } => {
                1u8.hash(state);
                source_steps.hash(state);
                for c in direction {
                    c.to_bits().hash(state);
                }
                along.hash(state);
                flip.hash(state);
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

/// Direction and spacing that spread `count` copies of a feature across a body.
///
/// Both boxes are minimum and maximum corners. The copies keep the original's
/// margin to the body edge at the far end, along the axis and side with the most room.
#[must_use]
pub fn fitted_linear(
    body: ([f64; 3], [f64; 3]),
    feature: ([f64; 3], [f64; 3]),
    count: u32,
) -> ([f64; 3], f64) {
    let (body_min, body_max) = body;
    let (feature_min, feature_max) = feature;
    let gaps = f64::from(count.max(2) - 1);
    // (usable length, axis, sign, feature size) per axis and side.
    let (usable, axis, sign, size) = (0..3)
        .flat_map(|axis| {
            let ahead = body_max[axis] - feature_max[axis];
            let behind = feature_min[axis] - body_min[axis];
            let size = feature_max[axis] - feature_min[axis];
            [
                (ahead - behind, axis, 1.0, size),
                (behind - ahead, axis, -1.0, size),
            ]
        })
        .fold((f64::NEG_INFINITY, 0, 1.0, 0.0), |best, candidate| {
            if candidate.0 > best.0 + 1e-9 {
                candidate
            } else {
                best
            }
        });
    let spacing = (usable / gaps).max(size * 1.5).max(1e-3);
    // Whole millimetres, with slack for bounding boxes padded by tolerance.
    let spacing = if spacing >= 1.0 {
        (spacing + 1e-3).floor()
    } else {
        spacing
    };
    let mut direction = [0.0; 3];
    direction[axis] = sign;
    (direction, spacing)
}
