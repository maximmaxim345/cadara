//! 3D path steps: points in space joined by straight legs, with a round bend at each turn.

use super::point::PointRef;
use super::sweep::is_default;
use crate::step_error::{Length, PathShapeError};
use nalgebra::Vector3;
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::f64::consts::PI;
use std::hash::{Hash, Hasher};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Path3d {
    pub points: Vec<PathPoint>,
    /// Radius of every bend without its own, 0 for sharp corners.
    pub radius: f64,
    /// Whether a leg runs from the last point back to the first.
    pub closed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathPoint {
    /// Names the leg starting here and the bend here, see [`Path3d::curves`].
    pub id: Uuid,
    pub from: PathBase,
    /// Distance from the base along the part's X, Y and Z.
    pub offset: [f64; 3],
    /// Radius of the bend here, `None` for the path's.
    #[serde(default, skip_serializing_if = "is_default")]
    pub radius: Option<f64>,
}

/// What the offset of a path point is measured from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PathBase {
    /// The point before, the part's origin for the first.
    Previous,
    Origin,
    /// A picked point of the model or a sketch.
    Point(PointRef),
}

impl PathBase {
    #[must_use]
    pub const fn picked(&self) -> Option<&PointRef> {
        match self {
            Self::Point(point) => Some(point),
            Self::Previous | Self::Origin => None,
        }
    }
}

/// Where a picked point lies in the part, `None` once it is gone.
pub type PointAt<'a> = &'a dyn Fn(&PointRef) -> Option<[f64; 3]>;

/// One number of a path point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PointValue {
    X,
    Y,
    Z,
    /// The point's own bend radius.
    Radius,
}

impl PointValue {
    /// The offsets along the part's axes, in their order.
    pub const OFFSETS: [Self; 3] = [Self::X, Self::Y, Self::Z];

    /// The numbers `point` has, its radius only with a bend radius of its own.
    #[must_use]
    pub const fn of(point: &PathPoint) -> &'static [Self] {
        match point.radius {
            Some(_) => &[Self::X, Self::Y, Self::Z, Self::Radius],
            None => &Self::OFFSETS,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::Radius => "Radius",
        }
    }

    #[must_use]
    pub const fn get(self, point: &PathPoint) -> Option<f64> {
        match self {
            Self::X => Some(point.offset[0]),
            Self::Y => Some(point.offset[1]),
            Self::Z => Some(point.offset[2]),
            Self::Radius => point.radius,
        }
    }

    /// Writes `value` into `point`, a radius only into a point with its own.
    pub const fn set(self, point: &mut PathPoint, value: f64) {
        match self {
            Self::X => point.offset[0] = value,
            Self::Y => point.offset[1] = value,
            Self::Z => point.offset[2] = value,
            Self::Radius => {
                if point.radius.is_some() {
                    point.radius = Some(value);
                }
            }
        }
    }
}

/// One curve of a 3D path as built.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PathSegment {
    /// Names the faces swept along it, the same while its point stays in the path.
    pub id: Uuid,
    pub curve: SegmentCurve,
}

impl PathSegment {
    /// The radius of a bend, `None` for a leg.
    #[must_use]
    pub fn radius(&self) -> Option<f64> {
        let SegmentCurve::Arc { start, middle, end } = self.curve else {
            return None;
        };
        let [a, b, c] = [start, middle, end].map(Vector3::from);
        let doubled_area = (b - a).cross(&(c - a)).norm();
        Some((b - a).norm() * (c - b).norm() * (a - c).norm() / (2.0 * doubled_area))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SegmentCurve {
    Line {
        start: [f64; 3],
        end: [f64; 3],
    },
    /// The arc from `start` over `middle` to `end`.
    Arc {
        start: [f64; 3],
        middle: [f64; 3],
        end: [f64; 3],
    },
}

/// A 3D path step as built.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuiltPath {
    /// Every point with its id and where it lies in the part.
    pub points: Vec<(Uuid, [f64; 3])>,
    /// The picked points some of them are measured from and where those lie.
    pub picked: Vec<(PointRef, [f64; 3])>,
    /// The legs and bends in order, none when the path failed.
    pub curves: Vec<PathSegment>,
}

/// Smallest distance between two points of a path that counts as a leg.
const SHORTEST_LEG: f64 = 1e-6;
/// Largest angle in radians a path turns by at a point it runs straight through, and nearest it
/// comes to turning back on itself. A sweep takes the same angle for no corner.
const STRAIGHT: f64 = 0.1_f64.to_radians();
/// Part of a bend's id beside its point's, which names the leg. Part of the saved format.
const BEND: u128 = 0x5be0_cd19_137e_2179_1f83_d9ab_fb41_bd6b;

/// The id naming the bend at the path point `point`.
const fn bend_id(point: Uuid) -> Uuid {
    Uuid::from_u128(point.as_u128() ^ BEND)
}

/// A bend of the path at a point.
struct Turn {
    /// Unit directions of the legs before and after.
    before: Vector3<f64>,
    after: Vector3<f64>,
    /// How far the bend reaches along both legs for each millimeter of its radius.
    reach: f64,
    /// How far the bend's middle lies from the point for each millimeter of its radius.
    apex: f64,
    radius: f64,
}

impl Turn {
    fn length(&self) -> f64 {
        self.reach * self.radius
    }
}

impl Path3d {
    #[must_use]
    pub fn point(&self, id: Uuid) -> Option<&PathPoint> {
        self.points.iter().find(|point| point.id == id)
    }

    pub fn point_mut(&mut self, id: Uuid) -> Option<&mut PathPoint> {
        self.points.iter_mut().find(|point| point.id == id)
    }

    /// The place of a point in the path, counting from 0.
    #[must_use]
    pub fn index(&self, id: Uuid) -> Option<usize> {
        self.points.iter().position(|point| point.id == id)
    }

    /// Where the points lie in the part, measuring from the picked ones where `picked` says.
    /// A point whose picked one is gone is measured from the point before.
    #[must_use]
    pub fn positions(&self, picked: PointAt<'_>) -> Vec<[f64; 3]> {
        let mut at = [0.0; 3];
        self.points
            .iter()
            .map(|point| {
                let base = match &point.from {
                    PathBase::Previous => at,
                    PathBase::Origin => [0.0; 3],
                    PathBase::Point(point) => picked(point).unwrap_or(at),
                };
                at = std::array::from_fn(|i| base[i] + point.offset[i]);
                at
            })
            .collect()
    }

    /// The legs and bends of the path through its points `at`, see [`Path3d::positions`], in
    /// order, none before it has two points.
    ///
    /// # Errors
    /// Returns [`PathShapeError`] when two neighboring points share a place, the path turns back
    /// on itself or a bend is larger than its legs.
    pub fn curves(&self, at: &[[f64; 3]]) -> Result<Vec<PathSegment>, PathShapeError> {
        let at: Vec<Vector3<f64>> = at.iter().copied().map(Vector3::from).collect();
        let count = at.len();
        if count < 2 {
            return Ok(Vec::new());
        }
        if self.closed && count == 2 {
            return Err(PathShapeError::ClosesOnTwoPoints);
        }
        let legs = if self.closed { count } else { count - 1 };
        let mut lengths = Vec::with_capacity(legs);
        let mut directions = Vec::with_capacity(legs);
        for i in 0..legs {
            let next = (i + 1) % count;
            let leg = at[next] - at[i];
            let length = leg.norm();
            if length < SHORTEST_LEG {
                return Err(if next == 0 {
                    PathShapeError::EndsOnStart(count)
                } else {
                    PathShapeError::SamePlace(i + 1, next + 1)
                });
            }
            lengths.push(length);
            directions.push(leg / length);
        }
        let turns = (0..count)
            .map(|i| {
                if !self.closed && (i == 0 || i == count - 1) {
                    return Ok(None);
                }
                let (before, after) = (directions[(i + legs - 1) % legs], directions[i % legs]);
                let turn = math::atan2(before.cross(&after).norm(), before.dot(&after));
                if turn > PI - STRAIGHT {
                    return Err(PathShapeError::TurnsBack(i + 1));
                }
                let radius = self.points[i].radius.unwrap_or(self.radius).max(0.0);
                let (sin, cos) = math::sin_cos(turn / 2.0);
                Ok((turn > STRAIGHT && radius > 0.0).then_some(Turn {
                    before,
                    after,
                    reach: sin / cos,
                    apex: 1.0 / cos - 1.0,
                    radius,
                }))
            })
            .collect::<Result<Vec<Option<Turn>>, _>>()?;
        fits(&lengths, &turns)?;

        let mut curves = Vec::with_capacity(2 * legs);
        for i in 0..legs {
            let next = (i + 1) % count;
            let start = turns[i]
                .as_ref()
                .map_or(at[i], |turn| at[i] + turn.after * turn.length());
            let end = turns[next]
                .as_ref()
                .map_or(at[next], |turn| at[next] - turn.before * turn.length());
            // Bends that just fill the leg leave nothing of it.
            if (end - start).norm() >= SHORTEST_LEG {
                curves.push(PathSegment {
                    id: self.points[i].id,
                    curve: SegmentCurve::Line {
                        start: start.into(),
                        end: end.into(),
                    },
                });
            }
            if let Some(turn) = &turns[next] {
                let inward = (turn.after - turn.before).normalize();
                curves.push(PathSegment {
                    id: bend_id(self.points[next].id),
                    curve: SegmentCurve::Arc {
                        start: end.into(),
                        middle: (at[next] + inward * (turn.apex * turn.radius)).into(),
                        end: (at[next] + turn.after * turn.length()).into(),
                    },
                });
            }
        }
        Ok(curves)
    }
}

/// Whether the bends at the ends of each leg fit on it, else the error of the leg that allows
/// the smallest radius.
fn fits(lengths: &[f64], turns: &[Option<Turn>]) -> Result<(), PathShapeError> {
    let count = turns.len();
    let mut tightest: Option<(f64, PathShapeError)> = None;
    for (i, length) in lengths.iter().enumerate() {
        let next = (i + 1) % count;
        let taken = |turn: &Option<Turn>| turn.as_ref().map_or(0.0, Turn::length);
        if taken(&turns[i]) + taken(&turns[next]) <= length + SHORTEST_LEG {
            continue;
        }
        let reach = |turn: &Option<Turn>| turn.as_ref().map_or(0.0, |turn| turn.reach);
        let largest = length / (reach(&turns[i]) + reach(&turns[next]));
        if tightest
            .as_ref()
            .is_some_and(|(least, _)| *least <= largest)
        {
            continue;
        }
        let largest_shown = Length::up_to(largest);
        let (first, second) = (i.min(next) + 1, i.max(next) + 1);
        let error = if turns[i].is_some() && turns[next].is_some() {
            PathShapeError::BendsTooLarge {
                first,
                second,
                largest: largest_shown,
            }
        } else {
            PathShapeError::BendTooLarge {
                point: if turns[i].is_some() { i } else { next } + 1,
                first,
                second,
                largest: largest_shown,
            }
        };
        tightest = Some((largest, error));
    }
    tightest.map_or(Ok(()), |(_, error)| Err(error))
}

impl Default for Path3d {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            radius: 5.0,
            closed: false,
        }
    }
}

impl Eq for Path3d {}

impl Hash for Path3d {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.points.hash(state);
        self.radius.to_bits().hash(state);
        self.closed.hash(state);
    }
}

impl Eq for PathPoint {}

impl Hash for PathPoint {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.from.hash(state);
        self.offset.map(f64::to_bits).hash(state);
        self.radius.map(f64::to_bits).hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Path3dChange {
    SetPoints(Vec<PathPoint>),
    SetRadius(f64),
    SetClosed(bool),
}

impl Eq for Path3dChange {}

impl Hash for Path3dChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetPoints(points) => points.hash(state),
            Self::SetRadius(radius) => radius.to_bits().hash(state),
            Self::SetClosed(closed) => closed.hash(state),
        }
    }
}

impl crate::operation::Operation for Path3d {
    type Change = Path3dChange;

    fn apply_change(&mut self, change: Path3dChange) {
        match change {
            Path3dChange::SetPoints(points) => self.points = points,
            Path3dChange::SetRadius(radius) => self.radius = radius,
            Path3dChange::SetClosed(closed) => self.closed = closed,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<Path3dChange> {
        let mut changes = vec![];
        if self.points != target.points {
            changes.push(Path3dChange::SetPoints(target.points.clone()));
        }
        if self.radius.to_bits() != target.radius.to_bits() {
            changes.push(Path3dChange::SetRadius(target.radius));
        }
        if self.closed != target.closed {
            changes.push(Path3dChange::SetClosed(target.closed));
        }
        changes
    }
}

impl Path3dChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetPoints(_) => "Set path points",
            Self::SetRadius(_) => "Set bend radius",
            Self::SetClosed(_) => "Set closed path",
        }
    }
}
