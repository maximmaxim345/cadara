//! The axis a Datum makes in place of a plane.

use super::datum::{line_running, running, MIDWAY_PARALLEL, SAME_POINT};
use super::pattern::Axis;
use super::point::PointRef;
use super::sketch::{ResolvedFrame, SketchPlane};
use nalgebra::{Point3, Vector3};
use serde::{Deserialize, Serialize};
use sketch_solver::math;

/// How a datum axis follows from what it is made of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DatumAxis {
    /// Along an edge, a sketch line or the axis of a round or flat face.
    Line {
        line: Option<Axis>,
        /// The way the line ran when picked, see [`super::datum::DatumKind::LineAndPoint`].
        along: Option<[f64; 3]>,
    },
    /// From one point to another.
    Points {
        /// At most [`AXIS_POINTS`], built once there are as many.
        points: Vec<PointRef>,
        /// Runs from the second point to the first.
        flip: bool,
    },
    /// Where the base plane and `second` meet.
    Planes {
        second: Option<SketchPlane>,
        /// The way the line ran before Flip when the planes were picked.
        along: Option<[f64; 3]>,
        /// Runs the axis the other way.
        flip: bool,
    },
}

/// The points an axis goes through.
pub const AXIS_POINTS: usize = 2;

impl Eq for DatumAxis {}

impl std::hash::Hash for DatumAxis {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            Self::Line { line, along } => {
                0u8.hash(state);
                line.hash(state);
                along.map(|along| along.map(f64::to_bits)).hash(state);
            }
            Self::Points { points, flip } => {
                1u8.hash(state);
                points.hash(state);
                flip.hash(state);
            }
            Self::Planes {
                second,
                along,
                flip,
            } => {
                2u8.hash(state);
                second.hash(state);
                along.map(|along| along.map(f64::to_bits)).hash(state);
                flip.hash(state);
            }
        }
    }
}

/// A line in the world with the way it runs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WorldLine {
    pub origin: Point3<f64>,
    /// Of length 1.
    pub direction: Vector3<f64>,
}

impl WorldLine {
    /// `None` when `direction` has no length.
    #[must_use]
    pub fn new(origin: Point3<f64>, direction: Vector3<f64>) -> Option<Self> {
        let direction = direction.try_normalize(1e-12)?;
        Some(Self { origin, direction })
    }

    /// The axis of `line`, which runs `direction` through `origin`, with the line running like `along`.
    #[must_use]
    pub fn along(
        origin: Point3<f64>,
        direction: Vector3<f64>,
        line: &Axis,
        along: Option<[f64; 3]>,
    ) -> Option<Self> {
        Self::new(origin, line_running(direction, line, along))
    }

    /// From `from` to `to`, `None` when both are at one place.
    #[must_use]
    pub fn between(from: Point3<f64>, to: Point3<f64>) -> Option<Self> {
        ((to - from).norm() > SAME_POINT)
            .then(|| Self::new(from, to - from))
            .flatten()
    }

    /// Where `first` and `second` meet, running like `along` and starting level with the origin
    /// of `first`, `None` when they are parallel.
    #[must_use]
    pub fn meeting(
        first: &ResolvedFrame,
        second: &ResolvedFrame,
        along: Option<[f64; 3]>,
    ) -> Option<Self> {
        let line = first.normal.cross(&second.normal);
        if line.norm() <= math::sin(MIDWAY_PARALLEL) {
            return None;
        }
        let direction = line.normalize();
        let across = direction.cross(&first.normal);
        let distance =
            second.normal.dot(&(second.origin - first.origin)) / second.normal.dot(&across);
        Self::new(first.origin + across * distance, running(direction, along))
    }

    #[must_use]
    pub fn flipped(self, flip: bool) -> Self {
        Self {
            direction: if flip {
                -self.direction
            } else {
                self.direction
            },
            ..self
        }
    }
}
