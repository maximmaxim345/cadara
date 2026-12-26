//! Pattern steps: mirror, linear, and circular copies of earlier steps.

use super::sketch::SketchPlane;
use crate::body::BodyId;
use crate::tool::sizes::Rounding;
use crate::topo::name::TopoRef;
use nalgebra::Vector3;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// The most instances a pattern step builds.
pub const MAX_COUNT: u32 = 10_000;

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

/// An axis resolved against the model walked so far.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AxisRef {
    World(WorldAxis),
    /// Normal of a datum plane step, through its origin.
    Datum(Uuid),
    /// The axis of a datum axis step.
    DatumAxis(Uuid),
    SketchLine {
        sketch: Uuid,
        entity: Uuid,
    },
    /// A straight edge, or the axis of a circular one.
    Edge(Box<TopoRef>),
    /// The normal of a flat face through its center, which [`Axis::oriented`]
    /// turns out of the material, or the axis of a cylindrical or conical face.
    Face(Box<TopoRef>),
}

impl AxisRef {
    /// The edge or face the axis comes from.
    #[must_use]
    pub fn topology(&self) -> Option<&TopoRef> {
        match self {
            Self::Edge(reference) | Self::Face(reference) => Some(reference),
            Self::World(_) | Self::Datum(_) | Self::DatumAxis(_) | Self::SketchLine { .. } => None,
        }
    }
}

/// An axis a step turns about or moves along.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Axis {
    pub reference: AxisRef,
    /// Runs the axis the other way.
    pub flip: bool,
    /// Reads a flat face's normal out of the material, which axes picked before it read from
    /// the face's plane axis, into the material on some revolved, mirrored and chamfered faces.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub oriented: bool,
}

impl Axis {
    /// The axis a new pick of `reference` makes.
    #[must_use]
    pub const fn picked(reference: AxisRef) -> Self {
        Self {
            oriented: matches!(reference, AxisRef::Face(_)),
            reference,
            flip: false,
        }
    }

    #[must_use]
    pub const fn world(axis: WorldAxis) -> Self {
        Self::picked(AxisRef::World(axis))
    }
}

/// What a pattern copies.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PatternSource {
    /// The material these steps added and removed.
    Features(Vec<Uuid>),
    /// Whole bodies, whose copies stay bodies of their own when `new_body`
    /// and are fused into the model otherwise.
    Bodies { bodies: Vec<BodyId>, new_body: bool },
}

impl Default for PatternSource {
    fn default() -> Self {
        Self::Features(Vec::new())
    }
}

/// The rows a linear pattern repeats its first row of instances in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SecondDirection {
    pub direction: Axis,
    /// How many rows, the first one included.
    pub count: u32,
    pub spacing: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Pattern {
    Mirror {
        source: PatternSource,
        plane: SketchPlane,
    },
    Linear {
        source: PatternSource,
        direction: Axis,
        count: u32,
        spacing: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        second: Option<SecondDirection>,
    },
    Circular {
        source: PatternSource,
        axis: Axis,
        count: u32,
        /// Total sweep in radians, divided evenly over `count` instances, the last on its end below a full turn.
        angle: f64,
    },
}

impl Eq for Pattern {}

impl Hash for Pattern {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Mirror { source, plane } => {
                0u8.hash(state);
                source.hash(state);
                plane.hash(state);
            }
            Self::Linear {
                source,
                direction,
                count,
                spacing,
                second,
            } => {
                1u8.hash(state);
                source.hash(state);
                direction.hash(state);
                count.hash(state);
                spacing.to_bits().hash(state);
                if let Some(second) = second {
                    second.direction.hash(state);
                    second.count.hash(state);
                    second.spacing.to_bits().hash(state);
                }
            }
            Self::Circular {
                source,
                axis,
                count,
                angle,
            } => {
                2u8.hash(state);
                source.hash(state);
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
            source: PatternSource::default(),
            plane: SketchPlane::default(),
        }
    }
}

impl Pattern {
    /// How many instances a linear or circular pattern makes, the original included.
    #[must_use]
    pub const fn count(&self) -> Option<u32> {
        match self {
            Self::Mirror { .. } => None,
            Self::Linear { count, .. } | Self::Circular { count, .. } => Some(*count),
        }
    }

    /// How many instances the pattern makes over all its rows, the original included.
    #[must_use]
    pub fn instances(&self) -> u64 {
        let rows = self.second().map_or(1, |second| second.count);
        u64::from(self.count().unwrap_or(2)) * u64::from(rows)
    }

    #[must_use]
    pub const fn source(&self) -> &PatternSource {
        match self {
            Self::Mirror { source, .. }
            | Self::Linear { source, .. }
            | Self::Circular { source, .. } => source,
        }
    }

    pub const fn source_mut(&mut self) -> &mut PatternSource {
        match self {
            Self::Mirror { source, .. }
            | Self::Linear { source, .. }
            | Self::Circular { source, .. } => source,
        }
    }

    /// The second direction of a linear pattern.
    #[must_use]
    pub const fn second(&self) -> Option<&SecondDirection> {
        match self {
            Self::Linear { second, .. } => second.as_ref(),
            Self::Mirror { .. } | Self::Circular { .. } => None,
        }
    }

    pub const fn second_mut(&mut self) -> Option<&mut SecondDirection> {
        match self {
            Self::Linear { second, .. } => second.as_mut(),
            Self::Mirror { .. } | Self::Circular { .. } => None,
        }
    }

    /// The direction of a linear pattern, or its second one.
    pub const fn direction_mut(&mut self, second: bool) -> Option<&mut Axis> {
        match self {
            Self::Linear {
                direction,
                second: rows,
                ..
            } => match (second, rows) {
                (false, _) => Some(direction),
                (true, Some(rows)) => Some(&mut rows.direction),
                (true, None) => None,
            },
            Self::Mirror { .. } | Self::Circular { .. } => None,
        }
    }

    /// The steps whose features the pattern copies.
    #[must_use]
    pub fn source_steps(&self) -> &[Uuid] {
        match self.source() {
            PatternSource::Features(steps) => steps,
            PatternSource::Bodies { .. } => &[],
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

/// How far apart `count` copies of a feature reach the body's far margin in the direction `along`.
#[must_use]
pub fn fitted_spacing(
    body: ([f64; 3], [f64; 3]),
    feature: ([f64; 3], [f64; 3]),
    along: [f64; 3],
    count: u32,
    rounding: Rounding,
) -> f64 {
    let run = |(min, max): ([f64; 3], [f64; 3])| {
        (0..3).fold((0.0, 0.0), |(low, high), i| {
            let (a, b) = (min[i] * along[i], max[i] * along[i]);
            (low + a.min(b), high + a.max(b))
        })
    };
    let ((body_low, body_high), (low, high)) = (run(body), run(feature));
    let usable = (body_high - high) - (low - body_low);
    spread(usable, high - low, count, rounding)
}

/// The spacing of `count` copies of a feature `size` long over `usable`, half a feature apart at least.
fn spread(usable: f64, size: f64, count: u32, rounding: Rounding) -> f64 {
    let gaps = f64::from(count.max(2) - 1);
    let spacing = (usable / gaps).max(size * 1.5).max(1e-3);
    // Whole millimeters or twentieths of an inch, with slack for bounding boxes padded by tolerance.
    let whole = rounding.size(1.0, 0.05);
    if spacing >= whole {
        ((spacing + 1e-3) / whole).floor() * whole
    } else {
        spacing
    }
}

/// Spreads `count` copies of a feature to the body's far margin, within the plane of `normal`.
#[must_use]
pub fn fitted_linear(
    body: ([f64; 3], [f64; 3]),
    feature: ([f64; 3], [f64; 3]),
    normal: Option<[f64; 3]>,
    count: u32,
    rounding: Rounding,
) -> (Axis, f64) {
    fitted(body, feature, &[normal.map(main_axis)], count, rounding)
}

/// Spreads `count` rows of a feature across the direction `first` of its first row, like [`fitted_linear`].
#[must_use]
pub fn fitted_second(
    body: ([f64; 3], [f64; 3]),
    feature: ([f64; 3], [f64; 3]),
    normal: Option<[f64; 3]>,
    first: [f64; 3],
    count: u32,
    rounding: Rounding,
) -> (Axis, f64) {
    let along = main_axis(first);
    // A first direction out of the feature's plane leaves both others.
    let normal = normal.map(main_axis).filter(|axis| *axis != along);
    fitted(body, feature, &[Some(along), normal], count, rounding)
}

/// The world axis `direction` runs along the most.
fn main_axis(direction: [f64; 3]) -> usize {
    (0..3)
        .max_by(|a, b| direction[*a].abs().total_cmp(&direction[*b].abs()))
        .expect("there are three axes")
}

/// The world axis with the most room for `count` copies of `feature`, none of `skipped`, and their spacing.
fn fitted(
    body: ([f64; 3], [f64; 3]),
    feature: ([f64; 3], [f64; 3]),
    skipped: &[Option<usize>],
    count: u32,
    rounding: Rounding,
) -> (Axis, f64) {
    let (body_min, body_max) = body;
    let (feature_min, feature_max) = feature;
    let (usable, axis, sign, size) = (0..3)
        .filter(|axis| !skipped.contains(&Some(*axis)))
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
    let spacing = spread(usable, size, count, rounding);
    let world = [WorldAxis::X, WorldAxis::Y, WorldAxis::Z][axis];
    (
        Axis {
            flip: sign < 0.0,
            ..Axis::world(world)
        },
        spacing,
    )
}
