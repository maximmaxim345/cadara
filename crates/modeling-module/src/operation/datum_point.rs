//! The point a Datum makes in place of a plane.

use super::datum_axis::WorldLine;
use super::pattern::Axis;
use super::point::PointRef;
use super::sketch::ResolvedFrame;
use crate::step_error::DatumError;
use nalgebra::Point3;
use serde::{Deserialize, Serialize};

/// How a datum point follows from what it is made of.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DatumPoint {
    /// On a corner, a sketch point or the center of a circle.
    At { point: Option<PointRef> },
    /// Where two lines cross, also past their ends.
    Lines {
        first: Option<Axis>,
        second: Option<Axis>,
    },
    /// Where a line crosses the base plane.
    LineAndPlane { line: Option<Axis> },
}

/// Lines passing each other nearer than this (mm) cross.
const CROSSING: f64 = 1e-4;

/// Directions closer to parallel than this, as the sine of the angle between them, never cross.
const PARALLEL: f64 = 1e-6;

/// Where `first` and `second` cross.
///
/// # Errors
/// Returns [`DatumError`] when they run parallel or pass each other.
pub fn crossing(first: &WorldLine, second: &WorldLine) -> Result<Point3<f64>, DatumError> {
    let across = first.direction.cross(&second.direction);
    if across.norm() <= PARALLEL {
        return Err(DatumError::LinesParallel);
    }
    let between = second.origin - first.origin;
    let along = |other: &WorldLine| between.cross(&other.direction).dot(&across);
    let on_first = first.origin + first.direction * (along(second) / across.norm_squared());
    let on_second = second.origin + second.direction * (along(first) / across.norm_squared());
    if (on_second - on_first).norm() > CROSSING {
        return Err(DatumError::LinesApart);
    }
    Ok(nalgebra::center(&on_first, &on_second))
}

/// Where `line` crosses `plane`.
///
/// # Errors
/// Returns [`DatumError`] when the line runs along the plane.
pub fn through_plane(line: &WorldLine, plane: &ResolvedFrame) -> Result<Point3<f64>, DatumError> {
    let steep = line.direction.dot(&plane.normal);
    if steep.abs() <= PARALLEL {
        return Err(DatumError::LineAlongPlane);
    }
    let distance = (plane.origin - line.origin).dot(&plane.normal) / steep;
    Ok(line.origin + line.direction * distance)
}
