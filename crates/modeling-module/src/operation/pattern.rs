//! Pattern steps: mirror, linear, and circular copies of earlier steps.
//!
//! A pattern replays the material its source steps added and removed at
//! transformed locations. Copied topology is tagged
//! [`NameTag::PatternInstance`] with the source subshape's name as parent.
//!
//! [`NameTag::PatternInstance`]: crate::topo::name::NameTag::PatternInstance

use super::sketch::SketchPlane;
use crate::topo::name::TopoRef;
use nalgebra::Vector3;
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

impl WorldAxis {
    #[must_use]
    pub fn direction(self) -> Vector3<f64> {
        match self {
            Self::X => Vector3::x(),
            Self::Y => Vector3::y(),
            Self::Z => Vector3::z(),
        }
    }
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
        along: Option<AxisRef>,
        /// Reverses the direction `along` gives.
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

    fn changes_to(&self, target: &Self) -> Vec<PatternChange> {
        if self == target {
            vec![]
        } else {
            vec![PatternChange::Set(target.clone())]
        }
    }
}

impl PatternChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::Set(_) => "Set pattern",
        }
    }
}

/// Spreads `count` copies of a feature to the body's far margin, within the plane of `normal`.
#[must_use]
pub fn fitted_linear(
    body: ([f64; 3], [f64; 3]),
    feature: ([f64; 3], [f64; 3]),
    normal: Option<[f64; 3]>,
    count: u32,
) -> ([f64; 3], f64) {
    let (body_min, body_max) = body;
    let (feature_min, feature_max) = feature;
    let gaps = f64::from(count.max(2) - 1);
    let depth_axis = normal.and_then(|n| (0..3).max_by(|a, b| n[*a].abs().total_cmp(&n[*b].abs())));
    let (usable, axis, sign, size) = (0..3)
        .filter(|axis| Some(*axis) != depth_axis)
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
