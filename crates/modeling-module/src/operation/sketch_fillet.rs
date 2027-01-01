//! Fillets and chamfers of sketch corners: plain geometry and constraints a fillet owns as one unit.

use super::sketch::{
    projected_point_ids, DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint,
    SketchEntity, SketchPoint,
};
use super::sketch_edit::replaced;
use super::sketch_offset::JOIN_DISTANCE;
use crate::operation::Operation;
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::collections::{HashMap, HashSet};
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SketchFillet {
    pub shape: CornerShape,
    pub corners: Vec<FilletCorner>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CornerShape {
    Fillet,
    Chamfer(ChamferKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChamferKind {
    Equal,
    TwoDistances,
    DistanceAngle,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FilletCorner {
    /// The point where the curves met, kept as the virtual sharp.
    pub sharp: Uuid,
    pub sides: [FilletSide; 2],
    /// The arc or chamfer line between the new ends.
    pub curve: Uuid,
    /// Constraints the corner added.
    pub constraints: Vec<Uuid>,
}

/// A trimmed curve, with the end it had at the corner and the end it has now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FilletSide {
    pub curve: Uuid,
    pub was: Uuid,
    pub end: Uuid,
}

/// The size of a fillet or chamfer, lengths in mm and angles in radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CornerSize {
    Radius(f64),
    Equal(f64),
    TwoDistances(f64, f64),
    /// The distance along the first line and the angle between it and the chamfer.
    DistanceAngle(f64, f64),
}

impl CornerSize {
    #[must_use]
    pub const fn shape(self) -> CornerShape {
        match self {
            Self::Radius(_) => CornerShape::Fillet,
            Self::Equal(_) => CornerShape::Chamfer(ChamferKind::Equal),
            Self::TwoDistances(..) => CornerShape::Chamfer(ChamferKind::TwoDistances),
            Self::DistanceAngle(..) => CornerShape::Chamfer(ChamferKind::DistanceAngle),
        }
    }
}

/// A number of the fillet dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FilletValue {
    Radius,
    Distance,
    SecondDistance,
    Angle,
}

impl FilletValue {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Radius => "Radius",
            Self::Distance => "Distance",
            Self::SecondDistance => "Distance 2",
            Self::Angle => "Angle",
        }
    }

    /// The values the dialog of `shape` shows.
    #[must_use]
    pub const fn of(shape: CornerShape) -> &'static [Self] {
        match shape {
            CornerShape::Fillet => &[Self::Radius],
            CornerShape::Chamfer(ChamferKind::Equal) => &[Self::Distance],
            CornerShape::Chamfer(ChamferKind::TwoDistances) => {
                &[Self::Distance, Self::SecondDistance]
            }
            CornerShape::Chamfer(ChamferKind::DistanceAngle) => &[Self::Distance, Self::Angle],
        }
    }
}

/// The dialog's values, lengths in mm and the angle in radians.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FilletValues {
    pub radius: f64,
    pub distance: f64,
    pub second_distance: f64,
    pub angle: f64,
}

impl Default for FilletValues {
    fn default() -> Self {
        Self {
            radius: 2.0,
            distance: 2.0,
            second_distance: 2.0,
            angle: PI / 4.0,
        }
    }
}

impl Eq for FilletValues {}

impl std::hash::Hash for FilletValues {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        for v in [self.radius, self.distance, self.second_distance, self.angle] {
            v.to_bits().hash(state);
        }
    }
}

impl FilletValues {
    #[must_use]
    pub const fn get(&self, value: FilletValue) -> f64 {
        match value {
            FilletValue::Radius => self.radius,
            FilletValue::Distance => self.distance,
            FilletValue::SecondDistance => self.second_distance,
            FilletValue::Angle => self.angle,
        }
    }

    pub const fn set(&mut self, value: FilletValue, to: f64) {
        match value {
            FilletValue::Radius => self.radius = to,
            FilletValue::Distance => self.distance = to,
            FilletValue::SecondDistance => self.second_distance = to,
            FilletValue::Angle => self.angle = to,
        }
    }

    /// The size these values give a corner of `shape`.
    #[must_use]
    pub const fn size(&self, shape: CornerShape) -> CornerSize {
        match shape {
            CornerShape::Fillet => CornerSize::Radius(self.radius),
            CornerShape::Chamfer(ChamferKind::Equal) => CornerSize::Equal(self.distance),
            CornerShape::Chamfer(ChamferKind::TwoDistances) => {
                CornerSize::TwoDistances(self.distance, self.second_distance)
            }
            CornerShape::Chamfer(ChamferKind::DistanceAngle) => {
                CornerSize::DistanceAngle(self.distance, self.angle)
            }
        }
    }
}

/// Two curves ending at one point, in the order they get the chamfer's first and second value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Corner {
    pub sharp: Uuid,
    /// Each curve with its end at the corner.
    pub sides: [(Uuid, Uuid); 2],
}

impl Corner {
    /// This corner when a corner of `shape` can round it.
    ///
    /// # Errors
    ///
    /// [`CornerError::NotLines`] for a chamfer on a corner with an arc.
    pub fn for_shape(self, sketch: &Sketch, shape: CornerShape) -> Result<Self, CornerError> {
        let lines = self
            .sides
            .iter()
            .all(|(curve, _)| matches!(sketch.entity(*curve), Some(SketchEntity::Line { .. })));
        if matches!(shape, CornerShape::Chamfer(_)) && !lines {
            return Err(CornerError::NotLines);
        }
        Ok(self)
    }
}

/// Why a point or two curves make no corner to round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CornerError {
    #[error("Pick a point where two curves meet.")]
    NotACorner,
    #[error("More than two curves end here.")]
    Branch,
    #[error("These curves meet tangent, there is no corner.")]
    Tangent,
    #[error("Projected edges and curves a pattern copies can't be rounded.")]
    Fixed,
    #[error("Chamfers take two lines.")]
    NotLines,
    #[error("Another fillet owns this corner.")]
    Owned(Uuid),
    #[error("A polygon keeps its corners sharp.")]
    Polygon(Uuid),
    #[error("A pattern owns the curves of this corner.")]
    Pattern(Uuid),
    #[error("A pattern of projected edges owns the curves of this corner.")]
    ProjectedPattern(Uuid),
}

/// Why a fillet does not fit its corners.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FilletError {
    #[error("The size is too large for a curve of the corner.")]
    TooLarge(Uuid),
    #[error("No fillet of this size fits the corner.")]
    NoFit,
}

const PART_SALT: u128 = 0x5be0_cd19_137e_2179_1f83_d9ab_fb41_bd6b;

/// Id of one part of the corner at `sharp` of `fillet`, the same every time it is built while the sketch lacks it.
fn part_id(fillet: Uuid, sharp: Uuid, role: u32) -> Uuid {
    Uuid::from_u128(
        fillet.as_u128() ^ sharp.as_u128().rotate_left(64) ^ PART_SALT ^ u128::from(role),
    )
}

/// Roles of [`part_id`].
const CURVE: u32 = 1;
const FIRST_END: u32 = 2;
const CENTER: u32 = 4;
const CONSTRAINTS: u32 = 8;

/// The point a chamfer of `fillet` at `sharp` gets as the center of its arc when it becomes a
/// fillet.
pub(crate) fn corner_center(fillet: Uuid, sharp: Uuid) -> Uuid {
    part_id(fillet, sharp, CENTER)
}

/// More roles than the constraints of a corner use, those an edit skips included.
const CONSTRAINT_ROLES: u32 = 24;

/// `base`, then where it moves on while `held` still has it. The last one is free.
fn free_ids(base: Uuid, held: impl Fn(Uuid) -> bool) -> impl Iterator<Item = Uuid> {
    let moved = move |n: u128| Uuid::from_u128(base.as_u128() ^ (n << 32));
    std::iter::successors(Some(0), move |n| held(moved(*n)).then_some(n + 1)).map(moved)
}

/// The ids [`fillet_changes`] can give what it adds at one corner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CornerIds {
    /// Both ends and the center of the arc.
    pub points: Vec<Uuid>,
    pub curve: Vec<Uuid>,
    pub constraints: Vec<Uuid>,
}

type Vec2 = (f64, f64);

fn sub(a: Point2D, b: Point2D) -> Vec2 {
    (a.x - b.x, a.y - b.y)
}

fn unit(v: Vec2) -> Option<Vec2> {
    let length = math::hypot(v.0, v.1);
    (length > 1e-12).then_some((v.0 / length, v.1 / length))
}

/// Both ends of a line or an arc, `None` for curves without ends.
const fn curve_ends(entity: &SketchEntity) -> Option<[Uuid; 2]> {
    match entity {
        SketchEntity::Line { start, end } | SketchEntity::Arc { start, end, .. } => {
            Some([*start, *end])
        }
        _ => None,
    }
}

const fn along(p: Point2D, v: Vec2, t: f64) -> Point2D {
    Point2D::new(math::mul_add(v.0, t, p.x), math::mul_add(v.1, t, p.y))
}

fn cross(a: Vec2, b: Vec2) -> f64 {
    math::mul_add(a.0, b.1, -(a.1 * b.0))
}

fn dot(a: Vec2, b: Vec2) -> f64 {
    math::mul_add(a.0, b.0, a.1 * b.1)
}

/// What one side of a corner is near it.
#[derive(Clone, Copy)]
enum SideCurve {
    /// Through the corner, `direction` running into the line.
    Line { direction: Vec2 },
    Circle {
        center: Point2D,
        radius: f64,
        /// The tangent at the corner running into the arc.
        direction: Vec2,
    },
}

impl SideCurve {
    const fn direction(self) -> Vec2 {
        match self {
            Self::Line { direction } | Self::Circle { direction, .. } => direction,
        }
    }
}

impl Sketch {
    #[must_use]
    pub fn fillet(&self, id: Uuid) -> Option<&SketchFillet> {
        self.fillets.iter().find(|(i, _)| *i == id).map(|(_, f)| f)
    }

    /// The fillet owning point, curve or constraint `id`: its arcs or lines, their new ends and centers, its constraints.
    #[must_use]
    pub fn fillet_owning(&self, id: Uuid) -> Option<Uuid> {
        self.fillets.iter().find_map(|(fillet, f)| {
            f.corners
                .iter()
                .any(|c| {
                    c.curve == id
                        || c.constraints.contains(&id)
                        || c.sides.iter().any(|s| s.end == id)
                        || self.center_of(c.curve) == Some(id)
                })
                .then_some(*fillet)
        })
    }

    /// The fillet whose corner has the virtual sharp `id`.
    #[must_use]
    pub fn sharp_fillet(&self, id: Uuid) -> Option<Uuid> {
        self.fillets
            .iter()
            .find(|(_, f)| f.corners.iter().any(|c| c.sharp == id))
            .map(|(fillet, _)| *fillet)
    }

    /// Whether `id` is the virtual sharp of a fillet corner.
    #[must_use]
    pub fn is_sharp(&self, id: Uuid) -> bool {
        self.fillets
            .iter()
            .any(|(_, f)| f.corners.iter().any(|c| c.sharp == id))
    }

    fn center_of(&self, curve: Uuid) -> Option<Uuid> {
        match self.entity(curve)? {
            SketchEntity::Arc { center, .. } => Some(center),
            _ => None,
        }
    }

    /// Whether a curve ends or is centered on `point`.
    fn ends_or_centers_on(&self, point: Uuid) -> bool {
        self.entities
            .iter()
            .any(|(_, e)| e.points().contains(&point))
    }

    fn holds(&self, id: Uuid) -> bool {
        self.point_position(id).is_some() || self.entity(id).is_some()
    }

    /// What fillet `id` can add at its corner `sharp` in this sketch.
    #[must_use]
    pub fn corner_ids(&self, id: Uuid, sharp: Uuid) -> CornerIds {
        let parts = |role| free_ids(part_id(id, sharp, role), |part| self.holds(part));
        CornerIds {
            points: [FIRST_END, FIRST_END + 1, CENTER]
                .into_iter()
                .flat_map(parts)
                .collect(),
            curve: parts(CURVE).collect(),
            constraints: (CONSTRAINTS..CONSTRAINTS + CONSTRAINT_ROLES)
                .map(|role| part_id(id, sharp, role))
                .collect(),
        }
    }

    /// Points joined to `id` by Coincident, `id` included.
    #[must_use]
    pub fn coincident_with(&self, id: Uuid) -> Vec<Uuid> {
        let mut class = vec![id];
        let mut grew = true;
        while grew {
            grew = false;
            for (cid, c) in &self.constraints {
                let SketchConstraint::Coincident { a, b } = *c else {
                    continue;
                };
                if self.is_driven(*cid) {
                    continue;
                }
                for (from, to) in [(a, b), (b, a)] {
                    if class.contains(&from) && !class.contains(&to) {
                        class.push(to);
                        grew = true;
                    }
                }
            }
        }
        class
    }

    /// The points where curves meet at `id`: the ones joined to it by Coincident, and for the
    /// copy of a projected edge the ends of the pattern's other copies there, which share no
    /// point with it.
    fn meeting_at(&self, id: Uuid) -> Vec<Uuid> {
        let mut class = self.coincident_with(id);
        let Some((copy, at)) = self.pattern_copy(id).zip(self.point_position(id)) else {
            return class;
        };
        for (curve, entity) in &self.entities {
            let ends = curve_ends(entity);
            let meets = |end: &Uuid| {
                !class.contains(end)
                    && self
                        .point_position(*end)
                        .is_some_and(|p| p.distance(at) <= JOIN_DISTANCE)
            };
            let Some(end) = ends.into_iter().flatten().find(meets) else {
                continue;
            };
            let beside = self
                .pattern_copy(*curve)
                .is_some_and(|c| c.pattern == copy.pattern && c.index == copy.index);
            if beside {
                class.push(end);
            }
        }
        class
    }

    /// The corner at point `id`, leaving out construction curves when more than two curves end there.
    ///
    /// # Errors
    /// [`CornerError`] when no two curves make a corner there that a fillet may round.
    pub fn corner_at(&self, id: Uuid) -> Result<Corner, CornerError> {
        if let Some((owner, _)) = self
            .fillets
            .iter()
            .find(|(_, f)| f.corners.iter().any(|c| c.sharp == id))
        {
            return Err(CornerError::Owned(*owner));
        }
        let class = self.meeting_at(id);
        let mut sides: Vec<(Uuid, Uuid)> = Vec::new();
        for (curve, entity) in &self.entities {
            for end in curve_ends(entity).into_iter().flatten() {
                if class.contains(&end) {
                    sides.push((*curve, end));
                }
            }
        }
        if sides.len() > 2 {
            sides.retain(|(curve, _)| !self.construction.contains(curve));
        }
        let [first, second] = sides[..] else {
            return Err(if sides.len() > 2 {
                CornerError::Branch
            } else {
                CornerError::NotACorner
            });
        };
        if first.0 == second.0 {
            return Err(CornerError::NotACorner);
        }
        let corner = Corner {
            sharp: first.1,
            sides: [first, second],
        };
        self.check_corner(&corner)?;
        Ok(self.ordered(corner))
    }

    /// `corner` with the side running nearer the sketch's X axis first, of two as near the one running up.
    fn ordered(&self, mut corner: Corner) -> Corner {
        if let Some([a, b]) = self.side_curves(&corner) {
            let ((ax, ay), (bx, by)) = (a.direction(), b.direction());
            let tie = (ax.abs() - bx.abs()).abs() < 1e-9;
            if (!tie && bx.abs() > ax.abs()) || (tie && by > ay) {
                corner.sides.swap(0, 1);
            }
        }
        corner
    }

    /// This sketch with the corners of fillet `id` sharp again and its record gone, its other parts left in place.
    #[must_use]
    pub fn without_fillet(&self, id: Uuid) -> Self {
        let mut base = self.clone();
        let Some(at) = base.fillets.iter().position(|(i, _)| *i == id) else {
            return base;
        };
        let (_, fillet) = base.fillets.remove(at);
        for side in fillet.corners.iter().flat_map(|c| &c.sides) {
            if let Some((_, entity)) = base.entities.iter_mut().find(|(i, _)| *i == side.curve) {
                *entity = with_end(entity, side.end, side.was);
            }
        }
        base
    }

    /// The corner at `sharp` that fillet `id` rounds, its sides in the order the fillet stores them.
    #[must_use]
    pub fn stored_corner(&self, id: Uuid, sharp: Uuid) -> Option<Corner> {
        let corner = self.fillet(id)?.corners.iter().find(|c| c.sharp == sharp)?;
        Some(Corner {
            sharp,
            sides: corner.sides.map(|side| (side.curve, side.was)),
        })
    }

    /// The corner where curves `a` and `b` end together.
    ///
    /// # Errors
    /// [`CornerError`] when they share no end or make no corner a fillet may round.
    pub fn corner_of(&self, a: Uuid, b: Uuid) -> Result<Corner, CornerError> {
        let ends = |id: Uuid| {
            self.entity(id)
                .and_then(|entity| curve_ends(&entity))
                .map_or_default(Vec::from)
        };
        let b_ends = ends(b);
        ends(a)
            .into_iter()
            .find(|end| {
                let class = self.meeting_at(*end);
                b_ends.iter().any(|e| class.contains(e))
            })
            .ok_or(CornerError::NotACorner)
            .and_then(|end| self.corner_at(end))
            .and_then(|corner| {
                let curves = [corner.sides[0].0, corner.sides[1].0];
                if curves.contains(&a) && curves.contains(&b) {
                    Ok(corner)
                } else {
                    Err(CornerError::NotACorner)
                }
            })
    }

    fn check_corner(&self, corner: &Corner) -> Result<(), CornerError> {
        if let Some((polygon, _)) = self.polygon_of(corner.sharp) {
            return Err(CornerError::Polygon(polygon));
        }
        for (curve, end) in corner.sides {
            if let Some((polygon, _)) = self.polygon_of(curve) {
                return Err(CornerError::Polygon(polygon));
            }
            if let Some(copy) = self.pattern_copy(curve) {
                let projected = corner.sides.iter().any(|(side, _)| {
                    self.pattern_copy(*side)
                        .is_some_and(|c| self.is_projection(c.source))
                });
                return Err(if projected {
                    CornerError::ProjectedPattern(copy.pattern)
                } else {
                    CornerError::Pattern(copy.pattern)
                });
            }
            let pattern = self
                .patterns
                .iter()
                .any(|(_, p)| p.sources.contains(&curve));
            if pattern || projected_point_ids(curve).contains(&end) {
                return Err(CornerError::Fixed);
            }
            if let Some(owner) = self
                .fillet_owning(curve)
                .or_else(|| self.fillet_owning(end))
            {
                return Err(CornerError::Owned(owner));
            }
        }
        if let Some(owner) = self.fillets.iter().find_map(|(id, f)| {
            f.corners
                .iter()
                .any(|c| c.sharp == corner.sharp)
                .then_some(*id)
        }) {
            return Err(CornerError::Owned(owner));
        }
        let [a, b] = self.side_curves(corner).ok_or(CornerError::NotACorner)?;
        let (u, v) = (a.direction(), b.direction());
        if cross(u, v).abs() < 1e-3 {
            return Err(CornerError::Tangent);
        }
        Ok(())
    }

    fn side_curves(&self, corner: &Corner) -> Option<[SideCurve; 2]> {
        let sharp = self.point_position(corner.sharp)?;
        let side = |(curve, end): (Uuid, Uuid)| -> Option<SideCurve> {
            match self.entity(curve)? {
                SketchEntity::Line { start, end: last } => {
                    let far = if start == end { last } else { start };
                    Some(SideCurve::Line {
                        direction: unit(sub(self.point_position(far)?, sharp))?,
                    })
                }
                SketchEntity::Arc { center, start, .. } => {
                    let o = self.point_position(center)?;
                    let radius = o.distance(self.point_position(start)?);
                    let r = unit(sub(sharp, o))?;
                    // Counterclockwise from start: the start runs on counterclockwise, the end back.
                    let ccw = (-r.1, r.0);
                    let direction = if start == end { ccw } else { (-ccw.0, -ccw.1) };
                    Some(SideCurve::Circle {
                        center: o,
                        radius,
                        direction,
                    })
                }
                _ => None,
            }
        };
        Some([side(corner.sides[0])?, side(corner.sides[1])?])
    }
}

/// Where a side's fillet centers lie: a line offset toward the corner, or a circle grown or shrunk by the radius.
enum Locus {
    Line { through: Point2D, direction: Vec2 },
    Circle { center: Point2D, radius: f64 },
}

/// The center of the fillet of `radius` in the corner at `sharp`, and for each side whether it lies inside the side's circle.
fn fillet_center(
    sharp: Point2D,
    sides: [SideCurve; 2],
    radius: f64,
) -> Option<(Point2D, [bool; 2])> {
    let (first, second) = (sides[0].direction(), sides[1].direction());
    let bisector = unit((first.0 + second.0, first.1 + second.1))?;
    let half = math::acos(dot(first, second).clamp(-1.0, 1.0)) / 2.0;
    let guess = along(sharp, bisector, radius / math::sin(half));
    let mut inside = [false; 2];
    let loci: Vec<Locus> = sides
        .iter()
        .zip(&mut inside)
        .map(|(side, inside)| match *side {
            SideCurve::Line { direction } => {
                let mut normal = (-direction.1, direction.0);
                if dot(normal, bisector) < 0.0 {
                    normal = (-normal.0, -normal.1);
                }
                Locus::Line {
                    through: along(sharp, normal, radius),
                    direction,
                }
            }
            SideCurve::Circle {
                center,
                radius: around,
                ..
            } => {
                *inside = dot(bisector, sub(center, sharp)) > 0.0;
                Locus::Circle {
                    center,
                    radius: if *inside {
                        around - radius
                    } else {
                        around + radius
                    },
                }
            }
        })
        .collect();
    let candidates = match (&loci[0], &loci[1]) {
        (
            Locus::Line {
                through: p1,
                direction: d1,
            },
            Locus::Line {
                through: p2,
                direction: d2,
            },
        ) => {
            let denominator = cross(*d1, *d2);
            if denominator.abs() < 1e-12 {
                return None;
            }
            vec![along(*p1, *d1, cross(sub(*p2, *p1), *d2) / denominator)]
        }
        (Locus::Line { through, direction }, Locus::Circle { center, radius })
        | (Locus::Circle { center, radius }, Locus::Line { through, direction }) => {
            line_circle(*through, *direction, *center, *radius)
        }
        (
            Locus::Circle {
                center: c1,
                radius: r1,
            },
            Locus::Circle {
                center: c2,
                radius: r2,
            },
        ) => circle_circle(*c1, *r1, *c2, *r2),
    };
    candidates
        .into_iter()
        .min_by(|a, b| a.distance(guess).total_cmp(&b.distance(guess)))
        .map(|center| (center, inside))
}

/// Where the line through `through` along unit `direction` crosses a circle.
fn line_circle(through: Point2D, direction: Vec2, center: Point2D, radius: f64) -> Vec<Point2D> {
    let offset = sub(through, center);
    let half_b = dot(offset, direction);
    let discriminant = math::mul_add(
        half_b,
        half_b,
        math::mul_add(radius, radius, -dot(offset, offset)),
    );
    if discriminant < 0.0 || radius <= 0.0 {
        return vec![];
    }
    let root = discriminant.sqrt();
    vec![
        along(through, direction, -half_b + root),
        along(through, direction, -half_b - root),
    ]
}

/// Where two circles cross.
fn circle_circle(c1: Point2D, r1: f64, c2: Point2D, r2: f64) -> Vec<Point2D> {
    let span = sub(c2, c1);
    let gap = math::hypot(span.0, span.1);
    if gap < 1e-12 || r1 <= 0.0 || r2 <= 0.0 {
        return vec![];
    }
    let to_chord = math::mul_add(gap, gap, math::mul_add(r2, -r2, r1 * r1)) / (2.0 * gap);
    let height2 = math::mul_add(to_chord, -to_chord, r1 * r1);
    if height2 < 0.0 {
        return vec![];
    }
    let height = height2.sqrt();
    let toward = (span.0 / gap, span.1 / gap);
    let mid = along(c1, toward, to_chord);
    let normal = (-toward.1, toward.0);
    vec![along(mid, normal, height), along(mid, normal, -height)]
}

/// Where a side's curve touches a fillet centered at `center`.
fn touch(sharp: Point2D, side: SideCurve, center: Point2D) -> Point2D {
    match side {
        SideCurve::Line { direction } => {
            along(sharp, direction, dot(sub(center, sharp), direction))
        }
        SideCurve::Circle {
            center: o, radius, ..
        } => {
            let toward = unit(sub(center, o)).unwrap_or((1.0, 0.0));
            along(o, toward, radius)
        }
    }
}

fn with_end(entity: &SketchEntity, was: Uuid, end: Uuid) -> SketchEntity {
    let swap = |id: Uuid| if id == was { end } else { id };
    match *entity {
        SketchEntity::Line { start, end: last } => SketchEntity::Line {
            start: swap(start),
            end: swap(last),
        },
        SketchEntity::Arc {
            center,
            start,
            end: last,
        } => SketchEntity::Arc {
            center,
            start: swap(start),
            end: swap(last),
        },
        ref other => other.clone(),
    }
}

/// Counterclockwise sweep of an arc from its start to its end.
fn sweep(sketch: &Sketch, curve: Uuid) -> Option<f64> {
    let SketchEntity::Arc { center, start, end } = sketch.entity(curve)? else {
        return None;
    };
    let o = sketch.point_position(center)?;
    let angle = |id: Uuid| {
        let p = sketch.point_position(id)?;
        Some(math::atan2(p.y - o.y, p.x - o.x))
    };
    Some((angle(end)? - angle(start)?).rem_euclid(TAU))
}

/// Whether trimming kept `curve` running the way it did in `before`.
fn kept_course(before: &Sketch, after: &Sketch, curve: Uuid) -> bool {
    match (before.entity(curve), after.entity(curve)) {
        (
            Some(SketchEntity::Line { start, end }),
            Some(SketchEntity::Line {
                start: new_start,
                end: new_end,
            }),
        ) => {
            let span = |sketch: &Sketch, from, to| {
                Some((sketch.point_position(from)?, sketch.point_position(to)?))
            };
            let (Some((from, to)), Some((new_from, new_to))) =
                (span(before, start, end), span(after, new_start, new_end))
            else {
                return false;
            };
            let length = from.distance(to);
            let Some(direction) = unit(sub(to, from)) else {
                return false;
            };
            let at = |p: Point2D| dot(sub(p, from), direction);
            let (start_at, end_at) = (at(new_from), at(new_to));
            start_at > -1e-6 && start_at + 1e-6 < end_at && end_at < length + 1e-6
        }
        (Some(SketchEntity::Arc { .. }), Some(SketchEntity::Arc { .. })) => {
            match (sweep(before, curve), sweep(after, curve)) {
                (Some(old), Some(new)) => new > 1e-6 && new < old + 1e-9,
                _ => false,
            }
        }
        _ => false,
    }
}

/// The changes rounding or cutting `corners` of `sketch` as fillet `id`, changing a stored one in place.
///
/// # Errors
/// [`FilletError`] when the size does not fit a corner.
pub fn fillet_changes(
    sketch: &Sketch,
    id: Uuid,
    corners: &[Corner],
    size: CornerSize,
) -> Result<Vec<SketchChange>, FilletError> {
    let base = sketch.without_fillet(id);
    let stored = sketch.fillet(id).cloned();
    let stored_corners = stored.as_ref().map_or(&[][..], |f| &f.corners[..]);
    let mut build = Build {
        base: &base,
        work: sketch.clone(),
        changes: Vec::new(),
        id,
        size,
        leader: None,
        old_leader: stored_corners
            .first()
            .filter(|first| corners.first().map(|c| c.sharp) != Some(first.sharp))
            .cloned(),
        handed: HashSet::new(),
    };
    let mut recorded: Vec<FilletCorner> = Vec::new();
    for corner in corners {
        let done = match stored_corners.iter().find(|c| c.sharp == corner.sharp) {
            Some(kept) => build.update_corner(corner, kept)?,
            None => build.new_corner(corner)?,
        };
        build.leader.get_or_insert(Leader {
            sharp: done.sharp,
            curve: done.curve,
            ends: [done.sides[0].end, done.sides[1].end],
        });
        recorded.push(done);
    }
    let owned: HashSet<Uuid> = recorded
        .iter()
        .flat_map(|c| c.constraints.iter().copied())
        .collect();
    build.push(SketchChange::SetFillet {
        id,
        fillet: SketchFillet {
            shape: size.shape(),
            corners: recorded.clone(),
        },
    });
    for gone in stored_corners
        .iter()
        .filter(|c| corners.iter().all(|k| k.sharp != c.sharp))
    {
        for change in corner_removal(&build.work, gone, &owned) {
            build.push(change);
        }
    }
    for side in recorded.iter().flat_map(|c| &c.sides) {
        if !kept_course(&base, &build.work, side.curve) {
            return Err(FilletError::TooLarge(side.curve));
        }
    }
    Ok(build.changes)
}

/// The first corner of a fillet, whose size the other corners follow.
#[derive(Clone, Copy)]
struct Leader {
    sharp: Uuid,
    curve: Uuid,
    ends: [Uuid; 2],
}

/// The fillet being built: the sketch it changes, the changes so far and its leading corner.
struct Build<'a> {
    /// The sketch with the fillet's corners sharp, where its corners are placed.
    base: &'a Sketch,
    work: Sketch,
    changes: Vec<SketchChange>,
    id: Uuid,
    size: CornerSize,
    leader: Option<Leader>,
    /// The stored first corner when it is first no more, whose size constraints the new first corner takes over.
    old_leader: Option<FilletCorner>,
    /// The size constraints of `old_leader` the new first corner took over.
    handed: HashSet<Uuid>,
}

/// What a constraint of a corner does, so an edit keeps its id: holds the sharp on a side,
/// touches a side, sets the size along side `i` (the radius is side 0), or the chamfer's angle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    On(Uuid),
    Tangent(Uuid),
    Size(usize),
    Angle,
}

/// The slot of `constraint` in a corner with new `ends`, in the corner's side order.
fn slot(constraint: &SketchConstraint, ends: [Uuid; 2]) -> Option<Slot> {
    let side = |end: Uuid| ends.iter().position(|e| *e == end);
    match *constraint {
        SketchConstraint::PointOnEntity { entity, .. } => Some(Slot::On(entity)),
        SketchConstraint::Tangent { b, .. } => Some(Slot::Tangent(b)),
        SketchConstraint::Radius { .. } | SketchConstraint::EqualRadius { .. } => {
            Some(Slot::Size(0))
        }
        SketchConstraint::Distance { b, .. } => side(b).map(Slot::Size),
        SketchConstraint::EqualDistance { b: [_, end], .. } => side(end).map(Slot::Size),
        SketchConstraint::Angle { .. } => Some(Slot::Angle),
        _ => None,
    }
}

/// The number a dimension holds.
const fn value_of(constraint: &SketchConstraint) -> Option<f64> {
    match *constraint {
        SketchConstraint::Distance { value, .. } | SketchConstraint::Radius { value, .. } => {
            Some(value)
        }
        SketchConstraint::Angle { radians, .. } => Some(radians),
        _ => None,
    }
}

/// Whether `old` becomes `new` by its number alone.
fn only_value_differs(old: &SketchConstraint, new: &SketchConstraint) -> bool {
    let Some(value) = value_of(new) else {
        return false;
    };
    let mut changed = old.clone();
    match &mut changed {
        SketchConstraint::Distance { value: v, .. } | SketchConstraint::Radius { value: v, .. } => {
            *v = value;
        }
        SketchConstraint::Angle { radians, .. } => *radians = value,
        _ => return false,
    }
    changed == *new
}

impl Build<'_> {
    fn push(&mut self, change: SketchChange) {
        self.work.apply_change(change.clone());
        self.changes.push(change);
    }

    fn part(&self, sharp: Uuid, role: u32) -> Uuid {
        part_id(self.id, sharp, role)
    }

    /// [`Self::part`], moved on while the sketch still holds that id from an earlier build of the corner.
    fn free_part(&self, sharp: Uuid, role: u32) -> Uuid {
        free_ids(self.part(sharp, role), |id| self.work.holds(id))
            .last()
            .expect("the first id always comes")
    }

    /// Where `corner`'s new ends and arc center go in the sharp corner.
    fn place(&self, corner: &Corner) -> Result<Placed, FilletError> {
        let sharp = self
            .base
            .point_position(corner.sharp)
            .ok_or(FilletError::NoFit)?;
        let curves = self.base.side_curves(corner).ok_or(FilletError::NoFit)?;
        place(sharp, curves, self.size)
    }

    /// Rounds or cuts the sharp `corner`, its parts getting ids derived from the fillet and the corner.
    fn new_corner(&mut self, corner: &Corner) -> Result<FilletCorner, FilletError> {
        let placed = self.place(corner)?;
        let ends = [
            self.free_part(corner.sharp, FIRST_END),
            self.free_part(corner.sharp, FIRST_END + 1),
        ];
        let curve = self.free_part(corner.sharp, CURVE);
        let center = self.free_part(corner.sharp, CENTER);
        let entity = corner_entity(&placed, ends, center);
        let mut points: Vec<(Uuid, Point2D)> = ends.into_iter().zip(placed.ends).collect();
        points.extend(placed.center.map(|(c, _)| (center, c)));
        for (point, pos) in points {
            self.push(SketchChange::AddPoint {
                id: point,
                point: SketchPoint { pos, fixed: false },
            });
        }
        let mut sides = Vec::new();
        for ((side_curve, was), end) in corner.sides.into_iter().zip(ends) {
            let trimmed = with_end(
                &self.work.entity(side_curve).ok_or(FilletError::NoFit)?,
                was,
                end,
            );
            for change in self.work.redefined(side_curve, trimmed) {
                self.push(change);
            }
            sides.push(FilletSide {
                curve: side_curve,
                was,
                end,
            });
        }
        self.push(SketchChange::AddEntity { id: curve, entity });
        if corner
            .sides
            .iter()
            .all(|(c, _)| self.work.construction.contains(c))
        {
            self.push(SketchChange::SetConstruction {
                id: curve,
                construction: true,
            });
        }
        let constraints = self.set_constraints(corner, curve, ends, &placed, None)?;
        Ok(FilletCorner {
            sharp: corner.sharp,
            sides: [sides[0], sides[1]],
            curve,
            constraints,
        })
    }

    /// Changes the stored corner `kept` to the fillet's size and `corner`'s side order, keeping the ids of its parts.
    fn update_corner(
        &mut self,
        corner: &Corner,
        kept: &FilletCorner,
    ) -> Result<FilletCorner, FilletError> {
        let placed = self.place(corner)?;
        let end_on = |curve: Uuid| {
            kept.sides
                .iter()
                .find(|s| s.curve == curve)
                .copied()
                .ok_or(FilletError::NoFit)
        };
        let sides = [end_on(corner.sides[0].0)?, end_on(corner.sides[1].0)?];
        let ends = sides.map(|s| s.end);
        let curve = kept.curve;
        let old_center = self.work.center_of(curve);
        let center = old_center.unwrap_or_else(|| self.free_part(corner.sharp, CENTER));
        let mut points: Vec<(Uuid, Point2D)> = ends.into_iter().zip(placed.ends).collect();
        points.extend(placed.center.map(|(c, _)| (center, c)));
        for (point, pos) in points {
            match self.work.point_position(point) {
                Some(at) if at == pos => {}
                Some(_) => self.push(SketchChange::MovePoint { id: point, pos }),
                // A chamfer has no center, nor has an arc an earlier version turned one into.
                None => self.push(SketchChange::AddPoint {
                    id: point,
                    point: SketchPoint { pos, fixed: false },
                }),
            }
        }
        let entity = corner_entity(&placed, ends, center);
        let same_line = matches!(
            (self.work.entity(curve), &entity),
            (Some(SketchEntity::Line { start, end }), SketchEntity::Line { .. })
                if ends.contains(&start) && ends.contains(&end)
        );
        if !same_line && self.work.entity(curve).as_ref() != Some(&entity) {
            self.push(SketchChange::SetEntity { id: curve, entity });
        }
        let constraints = self.set_constraints(corner, curve, ends, &placed, Some(kept))?;
        if let Some(left) = old_center.filter(|c| {
            placed.center.is_none() && self.work.point_position(*c).is_some() && self.is_unused(*c)
        }) {
            self.push(SketchChange::DeletePoint { id: left });
        }
        Ok(FilletCorner {
            sharp: corner.sharp,
            sides,
            curve,
            constraints,
        })
    }

    /// Whether no curve, pattern or polygon stands on `point`.
    fn is_unused(&self, point: Uuid) -> bool {
        let work = &self.work;
        !work
            .entities
            .iter()
            .any(|(_, e)| e.points().contains(&point))
            && !work
                .patterns
                .iter()
                .any(|(_, p)| p.kind.references().contains(&point))
            && !work.polygons.iter().any(|(_, p)| p.center == point)
    }

    /// Puts the constraints holding a corner's new geometry in place, reusing the ids of the stored corner `kept`.
    fn set_constraints(
        &mut self,
        corner: &Corner,
        curve: Uuid,
        ends: [Uuid; 2],
        placed: &Placed,
        kept: Option<&FilletCorner>,
    ) -> Result<Vec<Uuid>, FilletError> {
        let target = corner_constraints(
            &self.work,
            corner,
            curve,
            ends,
            placed,
            self.size,
            self.leader,
        );
        let stored_slots = |owner: &FilletCorner| -> Vec<(Slot, Uuid)> {
            let ends = owner.sides.map(|s| s.end);
            owner
                .constraints
                .iter()
                .filter_map(|cid| {
                    let (_, c) = self.work.constraints.iter().find(|(i, _)| i == cid)?;
                    Some((slot(c, ends)?, *cid))
                })
                .collect()
        };
        let mut slots = kept.map_or_else(Vec::new, stored_slots);
        slots.retain(|(_, id)| !self.handed.contains(id));
        if self.leader.is_none() {
            if let Some(old) = &self.old_leader {
                // The new first corner sizes the fillet with the dimensions of the one it replaces.
                let sizes = stored_slots(old);
                slots.retain(|(s, _)| !matches!(s, Slot::Size(_)));
                slots.extend(
                    sizes
                        .into_iter()
                        .filter(|(s, _)| matches!(s, Slot::Size(_))),
                );
            }
        }
        let mut ids: Vec<Option<Uuid>> = target
            .iter()
            .map(|c| {
                let wanted = slot(c, ends);
                slots
                    .iter()
                    .find(|(s, _)| Some(*s) == wanted)
                    .map(|(_, id)| *id)
            })
            .collect();
        let taken: HashSet<Uuid> = ids.iter().flatten().chain(&self.handed).copied().collect();
        let mut role = CONSTRAINTS;
        for id in &mut ids {
            if id.is_none() {
                let mut fresh = self.part(corner.sharp, role);
                while taken.contains(&fresh) {
                    role += 1;
                    fresh = self.part(corner.sharp, role);
                }
                role += 1;
                *id = Some(fresh);
            }
        }
        let ids: Vec<Uuid> = ids.into_iter().flatten().collect();
        if self.leader.is_none() {
            if let Some(old) = &self.old_leader {
                self.handed = ids
                    .iter()
                    .copied()
                    .filter(|id| old.constraints.contains(id))
                    .collect();
            }
        }
        for (cid, constraint) in ids.iter().copied().zip(target) {
            let existing = self
                .work
                .constraints
                .iter()
                .find(|(i, _)| *i == cid)
                .map(|(_, c)| c.clone());
            match existing {
                Some(old) if old == constraint => {}
                Some(old) if only_value_differs(&old, &constraint) => {
                    let value = value_of(&constraint).ok_or(FilletError::NoFit)?;
                    self.push(SketchChange::SetConstraintValue { id: cid, value });
                }
                Some(_) => {
                    for change in replaced(&self.work, cid, constraint, |s| s) {
                        self.push(change);
                    }
                }
                None => self.push(SketchChange::AddConstraint {
                    id: cid,
                    constraint,
                }),
            }
        }
        for stale in kept.map_or(&[][..], |k| &k.constraints[..]) {
            if !ids.contains(stale) && !self.handed.contains(stale) {
                self.push(SketchChange::DeleteConstraint { id: *stale });
            }
        }
        Ok(ids)
    }
}

/// The arc or chamfer line joining a corner's new `ends`, an arc counterclockwise about `center`.
fn corner_entity(placed: &Placed, ends: [Uuid; 2], center: Uuid) -> SketchEntity {
    match placed.center {
        Some((c, _)) => {
            let ccw = cross(sub(placed.ends[0], c), sub(placed.ends[1], c)) > 0.0;
            let [start, end] = if ccw { ends } else { [ends[1], ends[0]] };
            SketchEntity::Arc { center, start, end }
        }
        None => SketchEntity::Line {
            start: ends[0],
            end: ends[1],
        },
    }
}

/// The changes putting fillet corner `corner` back sharp in `sketch`, keeping constraints in `keep`.
#[must_use]
pub fn corner_removal<S: std::hash::BuildHasher>(
    sketch: &Sketch,
    corner: &FilletCorner,
    keep: &HashSet<Uuid, S>,
) -> Vec<SketchChange> {
    let mut work = sketch.clone();
    let mut changes = Vec::new();
    let mut push = |work: &mut Sketch, change: SketchChange| {
        work.apply_change(change.clone());
        changes.push(change);
    };
    for side in &corner.sides {
        if let Some(entity) = work
            .entity(side.curve)
            .filter(|e| e.points().contains(&side.end))
        {
            for change in work.redefined(side.curve, with_end(&entity, side.end, side.was)) {
                push(&mut work, change);
            }
        }
    }
    for cid in &corner.constraints {
        if !keep.contains(cid) && work.constraints.iter().any(|(i, _)| i == cid) {
            push(&mut work, SketchChange::DeleteConstraint { id: *cid });
        }
    }
    let center = work.center_of(corner.curve);
    if work.entity(corner.curve).is_some() {
        push(&mut work, SketchChange::DeleteEntity { id: corner.curve });
    }
    let ends = corner.sides.iter().map(|s| (s.end, Some(s.was)));
    for (point, heir) in ends.chain(center.map(|c| (c, None))) {
        if work.ends_or_centers_on(point) || work.point_position(point).is_none() {
            continue;
        }
        if let Some(heir) = heir {
            let handed: Vec<(Uuid, SketchConstraint)> = work
                .constraints
                .iter()
                .filter(|(_, c)| {
                    let refs = c.refs();
                    refs.contains(&point) && !refs.contains(&heir)
                })
                .map(|(id, c)| (*id, c.with_ref(point, heir)))
                .collect();
            for (cid, constraint) in handed {
                for change in replaced(
                    &work,
                    cid,
                    constraint,
                    |s| {
                        if s == point {
                            heir
                        } else {
                            s
                        }
                    },
                ) {
                    push(&mut work, change);
                }
            }
        }
        push(&mut work, SketchChange::DeletePoint { id: point });
    }
    changes
}

/// Where the corner's new ends go, and its arc center for a fillet.
struct Placed {
    ends: [Point2D; 2],
    center: Option<(Point2D, [bool; 2])>,
}

fn place(sharp: Point2D, curves: [SideCurve; 2], size: CornerSize) -> Result<Placed, FilletError> {
    if let CornerSize::Radius(radius) = size {
        if radius <= 0.0 {
            return Err(FilletError::NoFit);
        }
        let (c, inside) = fillet_center(sharp, curves, radius).ok_or(FilletError::NoFit)?;
        return Ok(Placed {
            ends: [touch(sharp, curves[0], c), touch(sharp, curves[1], c)],
            center: Some((c, inside)),
        });
    }
    let [SideCurve::Line { direction: u }, SideCurve::Line { direction: v }] = curves else {
        return Err(FilletError::NoFit);
    };
    let (d1, d2) = match size {
        CornerSize::Equal(d) => (d, d),
        CornerSize::TwoDistances(d1, d2) => (d1, d2),
        CornerSize::DistanceAngle(d, angle) => {
            let corner_angle = math::acos(dot(u, v).clamp(-1.0, 1.0));
            if angle <= 0.0 || corner_angle + angle >= PI - 1e-9 {
                return Err(FilletError::NoFit);
            }
            (d, d * math::sin(angle) / math::sin(corner_angle + angle))
        }
        CornerSize::Radius(_) => unreachable!("a fillet returned above"),
    };
    if d1 <= 0.0 || d2 <= 0.0 {
        return Err(FilletError::NoFit);
    }
    Ok(Placed {
        ends: [along(sharp, u, d1), along(sharp, v, d2)],
        center: None,
    })
}

/// The Angle dimension of `angle` radians between `line` and `chamfer`, measuring the corner they show at their shared point.
fn chamfer_angle(work: &Sketch, line: Uuid, chamfer: Uuid, angle: f64) -> SketchConstraint {
    let measured = |reversed| {
        SketchConstraint::Angle {
            a: line,
            b: chamfer,
            radians: 0.0,
            reversed,
        }
        .measured(work)
    };
    let radians = |c: &SketchConstraint| match c {
        SketchConstraint::Angle { radians, .. } => *radians,
        _ => 0.0,
    };
    [measured(false), measured(true)]
        .into_iter()
        .flatten()
        .min_by(|a, b| {
            (radians(a).abs() - angle)
                .abs()
                .total_cmp(&(radians(b).abs() - angle).abs())
        })
        .map_or(
            SketchConstraint::Angle {
                a: line,
                b: chamfer,
                radians: angle,
                reversed: false,
            },
            |c| match c {
                SketchConstraint::Angle {
                    a,
                    b,
                    radians,
                    reversed,
                } => SketchConstraint::Angle {
                    a,
                    b,
                    radians: angle.copysign(radians),
                    reversed,
                },
                other => other,
            },
        )
}

/// The constraints holding one corner's new geometry, sized like `leader` when there is one.
fn corner_constraints(
    work: &Sketch,
    corner: &Corner,
    curve: Uuid,
    ends: [Uuid; 2],
    placed: &Placed,
    size: CornerSize,
    leader: Option<Leader>,
) -> Vec<SketchConstraint> {
    let mut added: Vec<SketchConstraint> = corner
        .sides
        .iter()
        .map(|(side_curve, _)| SketchConstraint::PointOnEntity {
            point: corner.sharp,
            entity: *side_curve,
        })
        .collect();
    let own = |i: usize| [corner.sharp, ends[i]];
    let distance = |i: usize, value: f64| {
        leader.map_or(
            SketchConstraint::Distance {
                a: corner.sharp,
                b: ends[i],
                value,
                axis: DistanceAxis::Aligned,
            },
            |l| SketchConstraint::EqualDistance {
                a: [l.sharp, l.ends[i]],
                b: own(i),
            },
        )
    };
    match size {
        CornerSize::Radius(radius) => {
            let inside = placed.center.map_or([false; 2], |(_, inside)| inside);
            for ((side_curve, _), internal) in corner.sides.iter().zip(inside) {
                added.push(SketchConstraint::Tangent {
                    a: curve,
                    b: *side_curve,
                    internal,
                });
            }
            added.push(leader.map_or(
                SketchConstraint::Radius {
                    entity: curve,
                    value: radius,
                },
                |l| SketchConstraint::EqualRadius {
                    a: l.curve,
                    b: curve,
                },
            ));
        }
        CornerSize::Equal(d) => {
            added.push(distance(0, d));
            added.push(SketchConstraint::EqualDistance {
                a: leader.map_or_else(|| own(0), |l| [l.sharp, l.ends[0]]),
                b: own(1),
            });
        }
        CornerSize::TwoDistances(d1, d2) => {
            added.push(distance(0, d1));
            added.push(distance(1, d2));
        }
        CornerSize::DistanceAngle(d, angle) => {
            added.push(distance(0, d));
            added.push(chamfer_angle(work, corner.sides[0].0, curve, angle));
        }
    }
    added
}

impl Sketch {
    /// Puts the corners of fillet `id` back sharp, as [`corner_removal`] does for each.
    pub(crate) fn delete_fillet(&mut self, id: Uuid) {
        let Some(at) = self.fillets.iter().position(|(i, _)| *i == id) else {
            return;
        };
        let (_, fillet) = self.fillets.remove(at);
        for corner in fillet.corners.iter().rev() {
            for change in corner_removal(self, corner, &HashSet::new()) {
                self.apply_change(change);
            }
        }
    }

    /// Drops the record of fillet `id`, keeping its geometry and constraints as plain ones.
    pub(crate) fn release_fillet(&mut self, id: Uuid) {
        let Some(at) = self.fillets.iter().position(|(i, _)| *i == id) else {
            return;
        };
        let (_, fillet) = self.fillets.remove(at);
        for corner in &fillet.corners {
            self.drop_lone_sharp(corner, false);
        }
    }

    /// Deletes a dropped corner's sharp and its sides' old ends when only the corner uses them, all its constraints counting once its geometry is `gone`.
    fn drop_lone_sharp(&mut self, corner: &FilletCorner, gone: bool) {
        let mut class = vec![corner.sharp];
        for side in &corner.sides {
            if !class.contains(&side.was) {
                class.push(side.was);
            }
        }
        let lone = class.iter().all(|point| {
            !self
                .entities
                .iter()
                .any(|(_, e)| e.points().contains(point))
                && !self.points.iter().any(|(i, p)| i == point && p.fixed)
                && !self.is_sharp(*point)
        }) && self.constraints.iter().all(|(cid, c)| {
            !class.iter().any(|point| c.refs().contains(point))
                || (corner.constraints.contains(cid)
                    && (gone || matches!(c, SketchConstraint::PointOnEntity { .. })))
                || (gone && matches!(c, SketchConstraint::EqualDistance { .. }))
                || matches!(c, SketchConstraint::Coincident { a, b }
                    if class.contains(a) && class.contains(b))
        });
        if !lone {
            return;
        }
        for point in class {
            if self.points.iter().any(|(i, _)| *i == point) {
                self.apply_change(SketchChange::DeletePoint { id: point });
            }
        }
    }

    /// Drops the corners whose geometry is gone or no longer meets, and fillets without corners.
    pub(crate) fn reconcile_fillets(&mut self) {
        if self.fillets.is_empty() {
            return;
        }
        let points: HashSet<Uuid> = self.points.iter().map(|(i, _)| *i).collect();
        let entities: HashMap<Uuid, &SketchEntity> =
            self.entities.iter().map(|(i, e)| (*i, e)).collect();
        let constraints: HashSet<Uuid> = self.constraints.iter().map(|(i, _)| *i).collect();
        let keeps = |corner: &FilletCorner| {
            points.contains(&corner.sharp)
                && entities.contains_key(&corner.curve)
                && corner.sides.iter().all(|side| {
                    points.contains(&side.was)
                        && entities
                            .get(&side.curve)
                            .is_some_and(|e| e.points().contains(&side.end))
                })
        };
        let mut handovers = Vec::new();
        let mut dropped = Vec::new();
        for (id, fillet) in &mut self.fillets {
            if let Some(first) = fillet.corners.first().filter(|c| !keeps(c)) {
                if fillet.corners.iter().any(keeps) {
                    handovers.push((*id, first.clone()));
                }
            }
            dropped.extend(fillet.corners.iter().filter(|c| !keeps(c)).cloned());
            fillet.corners.retain(keeps);
            for corner in &mut fillet.corners {
                corner.constraints.retain(|c| constraints.contains(c));
            }
        }
        self.fillets.retain(|(_, f)| !f.corners.is_empty());
        for (id, gone) in handovers {
            self.hand_over(id, &gone);
        }
        for corner in &dropped {
            self.drop_lone_sharp(corner, true);
        }
    }

    /// Before Trim deletes a fillet's first arc, save the radius and the links to the
    /// other arcs. Deletion drops every constraint on the arc before `hand_over` runs.
    pub(super) fn before_trimming_arc(&self, arc: Uuid) -> Vec<SketchChange> {
        let Some((_, fillet)) = self.fillets.iter().find(|(_, f)| {
            f.shape == CornerShape::Fillet && f.corners.first().is_some_and(|c| c.curve == arc)
        }) else {
            return vec![];
        };
        let [_, next, ..] = fillet.corners.as_slice() else {
            return vec![];
        };
        let owned = fillet
            .corners
            .iter()
            .flat_map(|c| &c.constraints)
            .collect::<HashSet<_>>();
        let map = HashMap::from([(arc, next.curve)]);
        self.constraints
            .iter()
            .filter_map(|(id, c)| {
                if !owned.contains(id) {
                    return None;
                }
                let constraint = remapped(c, &map)?;
                if matches!(constraint, SketchConstraint::EqualRadius { a, b } if a == b) {
                    return None;
                }
                Some(SketchChange::SetConstraint {
                    id: *id,
                    constraint,
                })
            })
            .collect()
    }

    /// Moves the size dimensions of fillet `id`'s dropped first corner `gone` onto its new first corner, keeping their ids.
    ///
    /// The new first corner's link to `gone` stays as a plain constraint, so a released arc keeps its radius.
    fn hand_over(&mut self, id: Uuid, gone: &FilletCorner) {
        let Some(next) = self.fillet(id).map(|f| f.corners[0].clone()) else {
            return;
        };
        let mut map = HashMap::from([(gone.sharp, next.sharp), (gone.curve, next.curve)]);
        for (old, new) in gone.sides.iter().zip(&next.sides) {
            map.insert(old.end, new.end);
        }
        let moved: Vec<Uuid> = gone
            .constraints
            .iter()
            .copied()
            .filter(|cid| {
                self.constraints.iter().any(|(i, c)| {
                    i == cid
                        && matches!(
                            c,
                            SketchConstraint::Radius { .. } | SketchConstraint::Distance { .. }
                        )
                })
            })
            .collect();
        let owned: Vec<Uuid> = self
            .fillet(id)
            .into_iter()
            .flat_map(|f| f.corners.iter().flat_map(|c| c.constraints.iter().copied()))
            .collect();
        let mut plain = Vec::new();
        for cid in moved.iter().chain(&owned) {
            let Some((_, constraint)) = self.constraints.iter_mut().find(|(i, _)| i == cid) else {
                continue;
            };
            match remapped(constraint, &map) {
                Some(SketchConstraint::EqualRadius { a, b }) if a == b => plain.push(*cid),
                Some(SketchConstraint::EqualDistance { a, b }) if a == b => plain.push(*cid),
                Some(handed) => *constraint = handed,
                None => {}
            }
        }
        if let Some((_, fillet)) = self.fillets.iter_mut().find(|(i, _)| *i == id) {
            for corner in &mut fillet.corners {
                corner.constraints.retain(|c| !plain.contains(c));
            }
            fillet.corners[0].constraints.extend(moved);
        }
    }
}

/// `constraint` with the ids in `map` replaced, for the constraints that size a corner.
fn remapped(constraint: &SketchConstraint, map: &HashMap<Uuid, Uuid>) -> Option<SketchConstraint> {
    if !constraint.refs().iter().any(|r| map.contains_key(r)) {
        return None;
    }
    let m = |id: &Uuid| map.get(id).copied().unwrap_or(*id);
    match constraint {
        SketchConstraint::Radius { entity, value } => Some(SketchConstraint::Radius {
            entity: m(entity),
            value: *value,
        }),
        SketchConstraint::Distance { a, b, value, axis } => Some(SketchConstraint::Distance {
            a: m(a),
            b: m(b),
            value: *value,
            axis: *axis,
        }),
        SketchConstraint::EqualRadius { a, b } => {
            Some(SketchConstraint::EqualRadius { a: m(a), b: m(b) })
        }
        SketchConstraint::EqualDistance { a, b } => Some(SketchConstraint::EqualDistance {
            a: a.map(|p| m(&p)),
            b: b.map(|p| m(&p)),
        }),
        _ => None,
    }
}
