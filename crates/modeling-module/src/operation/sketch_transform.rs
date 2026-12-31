//! Moving, turning, scaling and copying picked sketch geometry, written as plain [`SketchChange`]s.

use super::sketch::{
    axis_line, projection_points, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
    SketchPoint, ORIGIN,
};
use super::sketch_collapse::Collapse;
use super::sketch_commit::constraint_value;
use super::sketch_fillet::{FilletCorner, FilletSide, SketchFillet};
use super::sketch_pattern::{copy_id, PatternKind};
use super::sketch_polygon::{polygon_part, PolygonPart, SketchPolygon};
use super::sketch_scale::scaled;
use super::sketch_solve::{settle, unmet};
use super::sketch_spline::SplinePoint;
use super::sketch_text::{SketchText, TextChange};
use super::Operation;
use crate::free_curve::Chain;
use crate::inputs::ProjectInputs;
use crate::oval::OvalPart;
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::collections::{HashMap, HashSet};
use std::f64::consts::{FRAC_PI_2, TAU};
use uuid::Uuid;

/// Shortest way a point goes that counts as moving, in mm.
const STILL: f64 = 1e-9;
/// How far the ends of an arc may differ in their distance from its center.
const ROUND: f64 = 1e-7;
/// How far from the origin a sketch goes unless it does so already, in mm.
const REACH: f64 = 1e6;

/// A scaling and turn about `center` and then a shift.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub center: Point2D,
    pub shift: Point2D,
    /// Radians, counterclockwise.
    pub angle: f64,
    /// How many times as large, above 0.
    pub factor: f64,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            center: Point2D::default(),
            shift: Point2D::default(),
            angle: 0.0,
            factor: 1.0,
        }
    }
}

impl Transform {
    #[must_use]
    pub fn place(self, p: Point2D) -> Point2D {
        let p = if self.scales() {
            Point2D::new(
                math::mul_add(p.x - self.center.x, self.factor, self.center.x),
                math::mul_add(p.y - self.center.y, self.factor, self.center.y),
            )
        } else {
            p
        };
        let (x, y) = if self.angle == 0.0 {
            (p.x, p.y)
        } else {
            sketch_solver::transform::rotated(
                (p.x, p.y),
                (self.center.x, self.center.y),
                self.angle,
            )
        };
        Point2D::new(x + self.shift.x, y + self.shift.y)
    }

    fn scales(self) -> bool {
        (self.factor - 1.0).abs() > 1e-12
    }

    fn moves(self, p: Point2D) -> bool {
        self.place(p).distance(p) > STILL
    }
}

/// A number of the move dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TransformValue {
    X,
    Y,
    Angle,
    Scale,
}

impl TransformValue {
    pub const ALL: [Self; 4] = [Self::X, Self::Y, Self::Angle, Self::Scale];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::X => "X distance",
            Self::Y => "Y distance",
            Self::Angle => "Angle",
            Self::Scale => "Scale",
        }
    }
}

/// The move dialog's values, lengths in mm and the angle in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TransformValues {
    pub x: f64,
    pub y: f64,
    pub angle: f64,
    /// How many times as large, 1 for the same size.
    pub scale: f64,
}

impl Default for TransformValues {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            angle: 0.0,
            scale: 1.0,
        }
    }
}

impl Eq for TransformValues {}

impl std::hash::Hash for TransformValues {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        for v in [self.x, self.y, self.angle, self.scale] {
            v.to_bits().hash(state);
        }
    }
}

impl TransformValues {
    #[must_use]
    pub const fn get(&self, value: TransformValue) -> f64 {
        match value {
            TransformValue::X => self.x,
            TransformValue::Y => self.y,
            TransformValue::Angle => self.angle,
            TransformValue::Scale => self.scale,
        }
    }

    pub const fn set(&mut self, value: TransformValue, to: f64) {
        match value {
            TransformValue::X => self.x = to,
            TransformValue::Y => self.y = to,
            TransformValue::Angle => self.angle = to,
            TransformValue::Scale => self.scale = to,
        }
    }

    /// Whether they turn or scale, so that the center matters.
    #[must_use]
    pub fn turns(&self) -> bool {
        let still = Self::default();
        (self.angle - still.angle).abs() > 0. || (self.scale - still.scale).abs() > 0.
    }

    #[must_use]
    pub const fn about(&self, center: Point2D) -> Transform {
        Transform {
            center,
            shift: Point2D::new(self.x, self.y),
            angle: self.angle.to_radians(),
            factor: self.scale,
        }
    }
}

/// What the picked geometry turns about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TransformCenter {
    /// The middle of the box around the picks.
    Middle,
    Point(Uuid),
    At(Point2D),
}

/// Why a picked point or curve never moves on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PickError {
    #[error("The origin and the axes stay where they are.")]
    Origin,
    #[error("Projected edges follow the model.")]
    Projected,
    #[error("A pattern places its copies. Select what it copies.")]
    Copy,
}

/// Why the picked geometry does not move this way.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransformError {
    /// The point or curve that is fixed.
    #[error("Fixed geometry holds the selection.")]
    Fixed(Uuid),
    #[error("An arc outside the selection cannot follow.")]
    ArcStays(Uuid),
    #[error("Other geometry of the sketch needs a pattern copy the selection would take away.")]
    HeldByCopy(Uuid),
    #[error("The move would take geometry too far away.")]
    TooFar,
    #[error("The scale would take the sketch beyond 1 km.")]
    TooLarge,
    #[error("A dimension of the selection follows an expression.")]
    Expression(Uuid),
    #[error("The move would shrink a curve or a closed loop of the sketch to nothing.")]
    Collapses(Collapse),
}

/// What moving or copying picked geometry writes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transformed {
    pub changes: Vec<SketchChange>,
    /// Constraints and dimensions a move removes, or that the copy goes without, in sketch order.
    pub removed: Vec<Uuid>,
    /// Points that stay behind, which the moved curves no longer end on.
    pub let_go: Vec<Uuid>,
    /// Each copied constraint with its copy, without the dimensions the copy scaled.
    pub copied: Vec<(Uuid, Uuid)>,
}

impl Sketch {
    /// Whether a move or copy takes the point or curve `id`.
    ///
    /// # Errors
    ///
    /// A [`PickError`] for the origin, the axes, projected geometry and pattern copies.
    pub fn takes_transform(&self, id: Uuid) -> Result<(), PickError> {
        if id == ORIGIN || axis_line(id).is_some() {
            return Err(PickError::Origin);
        }
        if self.pattern_copy(id).is_some() {
            return Err(PickError::Copy);
        }
        if self.is_projected(id) || self.projects(id) {
            return Err(PickError::Projected);
        }
        Ok(())
    }

    /// Whether `point` belongs to a projected edge or vertex.
    fn projects(&self, point: Uuid) -> bool {
        self.entities
            .iter()
            .any(|(id, _)| projection_points(*id).contains(&point))
    }

    /// Whether `transform` leaves every point and radius of the `picks`, or of the copy it makes, where it is.
    #[must_use]
    pub fn stays_under(&self, picks: &[Uuid], transform: Transform, copy: bool) -> bool {
        let group = Group::new(self, picks, copy);
        let moves = |point: &Uuid| {
            self.point_position(*point)
                .is_some_and(|p| transform.moves(p))
        };
        let resized = |curve: &Uuid| {
            transform.scales()
                && self.polygon_of(*curve).is_none()
                && self
                    .entity(*curve)
                    .is_some_and(|entity| entity.saved_radius().is_some())
        };
        !group.points.iter().any(moves) && !group.curves.iter().any(resized)
    }

    /// The middle of the box around the picked curves and points, `None` when nothing is picked.
    #[must_use]
    pub fn middle_of(&self, picks: &[Uuid], inputs: &dyn ProjectInputs) -> Option<Point2D> {
        let group = Group::new(self, picks, true);
        let position = |id: Uuid| self.point_position(id);
        let mut bounds: Vec<Point2D> = picks.iter().filter_map(|id| position(*id)).collect();
        for (id, entity) in &self.entities {
            if !group.curves.contains(id) {
                continue;
            }
            let (center, radius, sweep) = match *entity {
                SketchEntity::Line { start, end } => {
                    bounds.extend([start, end].into_iter().filter_map(position));
                    continue;
                }
                SketchEntity::Circle { center, radius } => {
                    let Some(center) = position(center) else {
                        continue;
                    };
                    (center, radius, (0.0, TAU))
                }
                SketchEntity::Arc { center, start, end } => {
                    let (Some(c), Some(s), Some(e)) =
                        (position(center), position(start), position(end))
                    else {
                        continue;
                    };
                    bounds.extend([s, e]);
                    let angle = |p: Point2D| math::atan2(p.y - c.y, p.x - c.x);
                    (
                        c,
                        c.distance(s),
                        (angle(s), (angle(e) - angle(s)).rem_euclid(TAU)),
                    )
                }
                SketchEntity::Spline { .. } | SketchEntity::Curve(_) => {
                    if let Some(chain) = Chain::of(self, entity) {
                        let [left, low, right, high] = chain.bounds();
                        bounds.extend([Point2D::new(left, low), Point2D::new(right, high)]);
                    }
                    continue;
                }
                SketchEntity::Text(_) => {
                    bounds.extend(
                        self.placed_text(*id, inputs)
                            .into_iter()
                            .flat_map(|t| t.corners),
                    );
                    continue;
                }
                SketchEntity::Ellipse { .. } => {
                    if let Some(part) = OvalPart::of(self, entity) {
                        let [left, low, right, high] = part.oval.bounds();
                        bounds.extend([Point2D::new(left, low), Point2D::new(right, high)]);
                    }
                    continue;
                }
                SketchEntity::EllipticalArc { .. } => {
                    let part = OvalPart::of(self, entity);
                    bounds.extend(part.into_iter().flat_map(|part| part.points(256)));
                    continue;
                }
                SketchEntity::Projected { .. } => continue,
            };
            bounds.extend(
                [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)]
                    .into_iter()
                    .zip([0.0, 1.0, 2.0, 3.0])
                    .filter(|(_, quarter)| {
                        (quarter * FRAC_PI_2 - sweep.0).rem_euclid(TAU) <= sweep.1
                    })
                    .map(|((x, y), _)| {
                        Point2D::new(
                            math::mul_add(radius, x, center.x),
                            math::mul_add(radius, y, center.y),
                        )
                    }),
            );
        }
        let first = *bounds.first()?;
        let (low, high) = bounds.iter().fold((first, first), |(low, high), p| {
            (
                Point2D::new(low.x.min(p.x), low.y.min(p.y)),
                Point2D::new(high.x.max(p.x), high.y.max(p.y)),
            )
        });
        Some(Point2D::new(
            f64::midpoint(low.x, high.x),
            f64::midpoint(low.y, high.y),
        ))
    }
}

/// What goes along with the picked curves and points.
struct Group<'a> {
    sketch: &'a Sketch,
    /// Only what the picks stand for, without what a move of them carries.
    alone: bool,
    copies: HashSet<Uuid>,
    /// The picked curves, all of a polygon's when one of its parts is.
    curves: HashSet<Uuid>,
    polygons: HashSet<Uuid>,
    /// Every point of them, also those that stay behind.
    points: HashSet<Uuid>,
}

impl<'a> Group<'a> {
    fn new(sketch: &'a Sketch, picks: &[Uuid], alone: bool) -> Self {
        let picks: Vec<Uuid> = picks
            .iter()
            .copied()
            // A text goes where its line goes.
            .flat_map(|id| [Some(id), sketch.text(id).map(|text| text.on)])
            .flatten()
            .filter(|id| sketch.takes_transform(*id).is_ok())
            .collect();
        let mut group = Self {
            sketch,
            alone,
            copies: sketch
                .pattern_copies()
                .into_iter()
                .map(|(id, _)| id)
                .collect(),
            curves: HashSet::new(),
            polygons: picks
                .iter()
                .filter_map(|id| Some(sketch.polygon_of(*id)?.0))
                .collect(),
            points: HashSet::new(),
        };
        for id in &picks {
            if let Some(entity) = sketch.entity(*id) {
                group.curves.insert(*id);
                group.points.extend(entity.points());
            } else if sketch.point_position(*id).is_some() {
                group.points.insert(*id);
            }
        }
        loop {
            let size = (group.points.len(), group.polygons.len());
            if !alone {
                group.carry();
            }
            group.complete();
            if size == (group.points.len(), group.polygons.len()) {
                return group;
            }
        }
    }

    /// Whether `point` can take a new place, not held by the model, a pattern or a polygon that stays.
    fn free(&self, point: Uuid) -> bool {
        self.sketch
            .points
            .iter()
            .any(|(id, p)| *id == point && !p.fixed)
            && !self.copies.contains(&point)
            && self
                .sketch
                .polygon_of(point)
                .is_none_or(|(polygon, _)| self.polygons.contains(&polygon))
    }

    fn goes(&self, point: Uuid) -> bool {
        self.points.contains(&point) && self.free(point)
    }

    /// Whether `curve` goes along as a whole.
    fn whole(&self, curve: Uuid) -> bool {
        self.curves.contains(&curve)
            || !self.alone
                && match self.sketch.entity(curve) {
                    Some(
                        entity @ (SketchEntity::Line { .. }
                        | SketchEntity::Arc { .. }
                        | SketchEntity::Ellipse { .. }
                        | SketchEntity::EllipticalArc { .. }
                        | SketchEntity::Spline { .. }),
                    ) => entity.points().into_iter().all(|p| self.goes(p)),
                    _ => false,
                }
    }

    /// Adds the polygons and arcs that outside the picks would lose their shape.
    fn carry(&mut self) {
        let centered: Vec<Uuid> = self
            .sketch
            .polygons
            .iter()
            .filter(|(_, polygon)| self.goes(polygon.center))
            .map(|(id, _)| *id)
            .collect();
        self.polygons.extend(centered);
        let centers: Vec<Uuid> = self
            .sketch
            .entities
            .iter()
            .flat_map(|(_, entity)| match *entity {
                SketchEntity::Arc { center, start, end }
                    if self.goes(start) && self.goes(end) && self.free(center) =>
                {
                    vec![center]
                }
                // An ellipse whose center goes moves whole, as in a drag.
                SketchEntity::Ellipse { center, major, .. } if self.goes(center) => vec![major],
                SketchEntity::EllipticalArc {
                    center,
                    major,
                    start,
                    end,
                    ..
                } if self.goes(center) || self.goes(start) && self.goes(end) => {
                    vec![center, major, start, end]
                }
                _ => vec![],
            })
            .filter(|point| self.free(*point))
            .collect();
        self.points.extend(centers);
    }

    /// Adds the whole of every polygon, the virtual sharps of fillets and the points held in the middle of what goes along.
    fn complete(&mut self) {
        for (id, polygon) in &self.sketch.polygons {
            if self.polygons.contains(id) {
                self.curves.extend(self.sketch.polygon_curves(*id));
                self.points
                    .extend((0..polygon.sides).map(|k| polygon_part(*id, PolygonPart::Corner(k))));
                self.points.insert(polygon.center);
            }
        }
        let sharps: Vec<Uuid> = self
            .sketch
            .fillets
            .iter()
            .flat_map(|(_, fillet)| &fillet.corners)
            .filter(|corner| self.whole_corner(corner))
            .flat_map(corner_points)
            .filter(|point| self.unused(*point))
            .collect();
        self.points.extend(sharps);
        let middles: Vec<Uuid> = self
            .sketch
            .constraints
            .iter()
            .filter_map(|(id, constraint)| {
                let (point, whole) = match *constraint {
                    SketchConstraint::Midpoint { point, line } => (point, self.whole(line)),
                    SketchConstraint::MidpointBetween { point, a, b } => {
                        (point, self.goes(a) && self.goes(b))
                    }
                    _ => return None,
                };
                (whole && !self.sketch.is_driven(*id) && self.free(point) && self.unused(point))
                    .then_some(point)
            })
            .collect();
        self.points.extend(middles);
    }

    /// Whether one picked curve or polygon has all of `ids`.
    fn joins(&self, ids: &[Uuid]) -> bool {
        let curve = |curve: &Uuid| {
            self.sketch.entity(*curve).is_some_and(|entity| {
                let points = entity.points();
                ids.iter().all(|id| id == curve || points.contains(id))
            })
        };
        let polygon = |(polygon, shape): &(Uuid, SketchPolygon)| {
            self.polygons.contains(polygon)
                && ids.iter().all(|id| {
                    *id == shape.center
                        || self
                            .sketch
                            .polygon_of(*id)
                            .is_some_and(|(of, _)| of == *polygon)
                })
        };
        self.curves.iter().any(curve) || self.sketch.polygons.iter().any(polygon)
    }

    fn whole_corner(&self, corner: &FilletCorner) -> bool {
        self.whole(corner.curve) && corner.sides.iter().all(|side| self.whole(side.curve))
    }

    /// Whether no curve ends on or turns about `point`.
    fn unused(&self, point: Uuid) -> bool {
        !self
            .sketch
            .entities
            .iter()
            .any(|(_, entity)| entity.points().contains(&point))
    }
}

/// The virtual sharp of `corner` and the ends its sides had there.
const fn corner_points(corner: &FilletCorner) -> [Uuid; 3] {
    [corner.sharp, corner.sides[0].was, corner.sides[1].was]
}

/// `sketch` after `changes`, with every copy where committing them leaves it.
fn applied(sketch: &Sketch, changes: &[SketchChange]) -> Sketch {
    let applied = |mut after: Sketch| {
        for change in changes {
            after.apply_change(change.clone());
        }
        after
    };
    let after = applied(sketch.clone());
    let Some(settling) = after.settling_change(Some(sketch)) else {
        return after;
    };
    let mut settled = sketch.clone();
    settled.apply_change(settling);
    applied(settled)
}

/// `constraint` as the scaling of `transform` leaves it, `None` when it stays the same.
fn rescaled(constraint: &SketchConstraint, transform: Transform) -> Option<SketchConstraint> {
    let mut scaled = constraint.clone();
    let (SketchConstraint::Distance { value, .. }
    | SketchConstraint::PointLineDistance { value, .. }
    | SketchConstraint::Radius { value, .. }
    | SketchConstraint::ArmLength { value, .. }) = &mut scaled
    else {
        return None;
    };
    *value *= transform.factor;
    transform.scales().then_some(scaled)
}

/// The changes scaling the picked circles and ellipses, the texts on scaled lines and the dimensions among the picks with their labels.
///
/// A point in `let_go` stays with what else is drawn there, and so do the dimensions between such
/// points that measure no picked curve.
fn scale_changes(
    group: &Group<'_>,
    transform: Transform,
    expressions: &[Uuid],
    let_go: &[Uuid],
) -> Result<Vec<SketchChange>, TransformError> {
    let sketch = group.sketch;
    if !transform.scales() {
        return Ok(vec![]);
    }
    let mut changes: Vec<SketchChange> = sketch
        .entities
        .iter()
        .filter(|(id, _)| group.whole(*id) && sketch.polygon_of(*id).is_none())
        .filter_map(|(id, entity)| {
            Some(SketchChange::SetCircleRadius {
                id: *id,
                radius: entity.saved_radius()? * transform.factor,
            })
        })
        .collect();
    for (id, entity) in &sketch.entities {
        if let SketchEntity::Text(text) = entity {
            if group.whole(text.on) {
                if expressions.contains(id) {
                    return Err(TransformError::Expression(*id));
                }
                changes.push(SketchChange::SetText {
                    entity: *id,
                    change: TextChange::Height(text.height * transform.factor),
                });
            }
        }
        let SketchEntity::Spline { through, .. } = entity else {
            continue;
        };
        for p in through.iter().filter(|_| group.whole(*id)) {
            if let Some(back) = p.back {
                changes.push(SketchChange::SetSplineHandle {
                    entity: *id,
                    point: p.point,
                    handle: p.handle,
                    back: Some(back * transform.factor),
                });
            }
        }
    }
    for (id, constraint) in &sketch.constraints {
        let refs = constraint.refs();
        let inside = refs
            .iter()
            .all(|r| group.points.contains(r) || group.whole(*r));
        let stays = refs.iter().any(|r| let_go.contains(r)) && !group.joins(&refs);
        if !inside || stays {
            continue;
        }
        if let Some(at) = sketch.dimension_label(*id) {
            changes.push(SketchChange::PlaceDimension {
                id: *id,
                at: scaled(at, transform.factor),
            });
        }
        let Some(value) = rescaled(constraint, transform)
            .as_ref()
            .and_then(constraint_value)
        else {
            continue;
        };
        if expressions.contains(id) {
            return Err(TransformError::Expression(*id));
        }
        changes.push(SketchChange::SetConstraintValue { id: *id, value });
    }
    Ok(changes)
}

/// `entity` with its points replaced by `to`.
fn with_points(entity: &SketchEntity, to: impl Fn(Uuid) -> Uuid) -> SketchEntity {
    match *entity {
        SketchEntity::Line { start, end } => SketchEntity::Line {
            start: to(start),
            end: to(end),
        },
        SketchEntity::Circle { center, radius } => SketchEntity::Circle {
            center: to(center),
            radius,
        },
        SketchEntity::Arc { center, start, end } => SketchEntity::Arc {
            center: to(center),
            start: to(start),
            end: to(end),
        },
        SketchEntity::Ellipse {
            center,
            major,
            minor,
        } => SketchEntity::Ellipse {
            center: to(center),
            major: to(major),
            minor,
        },
        SketchEntity::EllipticalArc {
            center,
            major,
            minor,
            start,
            end,
        } => SketchEntity::EllipticalArc {
            center: to(center),
            major: to(major),
            minor,
            start: to(start),
            end: to(end),
        },
        SketchEntity::Spline {
            ref through,
            closed,
        } => SketchEntity::Spline {
            through: through
                .iter()
                .map(|p| SplinePoint {
                    point: to(p.point),
                    handle: p.handle.map(&to),
                    back: p.back,
                })
                .collect(),
            closed,
        },
        // Only the model moves these.
        SketchEntity::Curve(_) | SketchEntity::Projected { .. } => entity.clone(),
        SketchEntity::Text(ref text) => SketchEntity::Text(Box::new(SketchText {
            on: to(text.on),
            ..(**text).clone()
        })),
    }
}

/// `constraint` with every reference replaced by `to`, whose results are never references of it.
fn with_refs(constraint: &SketchConstraint, to: impl Fn(Uuid) -> Uuid) -> SketchConstraint {
    constraint
        .refs()
        .into_iter()
        .fold(constraint.clone(), |c, r| c.with_ref(r, to(r)))
}

/// The index of the ids of the lines [`Edit::switch`] draws for a moment. Corners of a polygon have ids
/// that differ in their last bits only, so a small one could name the new point of another corner.
const BRIDGE: u32 = 1 << 31;

/// Id of the line a move made with `id` draws at `from` and takes away again in the same changes.
#[must_use]
pub fn bridge_id(id: Uuid, from: Uuid) -> Uuid {
    copy_id(id, from, BRIDGE)
}

/// Changes to a sketch with the sketch they lead to.
struct Edit {
    sketch: Sketch,
    changes: Vec<SketchChange>,
    /// The dialog's id, which the new points get theirs from.
    id: Uuid,
}

impl Edit {
    fn push(&mut self, change: SketchChange) {
        self.sketch.apply_change(change.clone());
        self.changes.push(change);
    }

    /// Puts the ends of `curves` on point `from` onto point `to`, and what hangs on the copies that
    /// patterns make of `from` for them onto the copies of `to`. The circle of a polygon stands for the polygon.
    fn switch(&mut self, curves: &[Uuid], from: Uuid, to: Uuid) {
        let losing: Vec<Uuid> = self
            .sketch
            .patterns
            .iter()
            .filter(|(_, pattern)| {
                let mut others = pattern.clone();
                others.sources.retain(|source| !curves.contains(source));
                pattern.source_points(&self.sketch).contains(&from)
                    && !others.source_points(&self.sketch).contains(&from)
            })
            .map(|(id, _)| *id)
            .collect();
        // A line on both points keeps the copies of both while what hangs on one goes over to the other.
        let bridge = bridge_id(self.id, from);
        let bridged = !losing.is_empty();
        if bridged {
            let referred = self.referred();
            self.push(SketchChange::AddEntity {
                id: bridge,
                entity: SketchEntity::Line {
                    start: from,
                    end: to,
                },
            });
            for id in losing {
                let Some(mut pattern) = self.sketch.pattern(id).cloned() else {
                    continue;
                };
                let instances = pattern.kind.instances();
                pattern.sources.push(bridge);
                self.push(SketchChange::SetPattern {
                    id,
                    pattern: pattern.clone(),
                });
                for index in instances {
                    let copy = pattern.copy_id(id, from, index);
                    if referred.contains(&copy) {
                        self.carry_over(copy, pattern.copy_id(id, to, index));
                    }
                }
            }
        }
        for curve in curves {
            let polygon = self.sketch.polygon_of(*curve).map(|(id, _)| id);
            if let Some((id, shape)) = polygon.and_then(|id| Some((id, *self.sketch.polygon(id)?)))
            {
                self.push(SketchChange::SetPolygon {
                    id,
                    polygon: SketchPolygon {
                        center: to,
                        ..shape
                    },
                });
            } else if let Some(entity) = self.sketch.entity(*curve) {
                self.push(SketchChange::SetEntity {
                    id: *curve,
                    entity: with_points(&entity, |p| if p == from { to } else { p }),
                });
            }
        }
        if bridged {
            self.push(SketchChange::DeleteEntity { id: bridge });
        }
    }

    /// The pattern copies in the sketch.
    fn made(&self) -> HashSet<Uuid> {
        let copies = self.sketch.pattern_copies();
        copies.into_iter().map(|(id, _)| id).collect()
    }

    /// Every id that something drawn refers to.
    fn referred(&self) -> HashSet<Uuid> {
        let sketch = &self.sketch;
        let made = self.made();
        let curves = sketch.entities.iter().filter(|(id, _)| !made.contains(id));
        let corners = sketch.fillets.iter().flat_map(|(_, f)| &f.corners);
        curves
            .flat_map(|(_, entity)| entity.points())
            .chain(sketch.constraints.iter().flat_map(|(_, c)| c.refs()))
            .chain(corners.flat_map(corner_points))
            .chain(
                sketch
                    .patterns
                    .iter()
                    .flat_map(|(_, p)| p.kind.references()),
            )
            .collect()
    }

    /// Puts everything drawn on the copied point `from` onto the copied point `to`.
    fn carry_over(&mut self, from: Uuid, to: Uuid) {
        let made = self.made();
        let curves: Vec<Uuid> = self
            .sketch
            .entities
            .iter()
            .filter(|(id, entity)| !made.contains(id) && entity.points().contains(&from))
            .map(|(id, _)| *id)
            .collect();
        let fillets: Vec<(Uuid, SketchFillet)> = self
            .sketch
            .fillets
            .iter()
            .filter(|(_, fillet)| fillet.corners.iter().any(|c| on_corner(c, from)))
            .cloned()
            .collect();
        if !curves.is_empty() {
            self.switch(&curves, from, to);
        }
        let over = |p: Uuid| if p == from { to } else { p };
        for (id, constraint) in self.sketch.constraints.clone() {
            if !constraint.refs().contains(&from) {
                continue;
            }
            let snapped = self.sketch.snapped(id);
            self.push(SketchChange::SetConstraint {
                id,
                constraint: constraint.with_ref(from, to),
            });
            if snapped == Some(from) {
                self.push(SketchChange::SetAutomatic {
                    id,
                    snapped: Some(to),
                });
            }
        }
        for (id, mut pattern) in self.sketch.patterns.clone() {
            if let PatternKind::Circular { center, .. } = &mut pattern.kind {
                if *center == from {
                    *center = to;
                    self.push(SketchChange::SetPattern { id, pattern });
                }
            }
        }
        for (id, mut fillet) in fillets {
            for corner in &mut fillet.corners {
                corner.sharp = over(corner.sharp);
                for side in &mut corner.sides {
                    side.was = over(side.was);
                    side.end = over(side.end);
                }
            }
            self.push(SketchChange::SetFillet { id, fillet });
        }
    }
}

/// Whether `point` is the virtual sharp of `corner` or an end of its sides.
fn on_corner(corner: &FilletCorner, point: Uuid) -> bool {
    corner_points(corner).contains(&point) || corner.sides.iter().any(|side| side.end == point)
}

/// How many pattern copies deep `point` lies.
fn copy_depth(sketch: &Sketch, point: Uuid) -> usize {
    std::iter::successors(sketch.pattern_copy(point), |copy| {
        sketch.pattern_copy(copy.source)
    })
    .count()
}

/// Gives the picked curves and polygons in `edit` points of their own where one stays behind. The points left.
fn let_go(
    edit: &mut Edit,
    group: &Group<'_>,
    picks: &[Uuid],
    transform: Transform,
) -> Result<Vec<Uuid>, TransformError> {
    let sketch = group.sketch;
    let left = |point: Uuid| {
        !group.free(point)
            && sketch
                .point_position(point)
                .is_some_and(|p| transform.moves(p))
    };
    let fixed = |point: Uuid| {
        !sketch.projects(point) && sketch.points.iter().any(|(i, p)| *i == point && p.fixed)
    };
    // Each point left with the point taking its place and the curves going over to that.
    let mut behind: Vec<(Uuid, Uuid, Vec<Uuid>)> = vec![];
    for (curve, entity) in &sketch.entities {
        if !group.curves.contains(curve) || sketch.polygon_of(*curve).is_some() {
            continue;
        }
        for point in entity.points().into_iter().filter(|p| left(*p)) {
            let own = copy_id(edit.id, point, 1);
            match behind.iter_mut().find(|(_, to, _)| *to == own) {
                Some((_, _, curves)) if curves.contains(curve) => {}
                Some((_, _, curves)) => curves.push(*curve),
                None => behind.push((point, own, vec![*curve])),
            }
        }
    }
    for (polygon, shape) in &sketch.polygons {
        if group.polygons.contains(polygon) && left(shape.center) {
            behind.push((
                shape.center,
                polygon_part(*polygon, PolygonPart::Center),
                vec![polygon_part(*polygon, PolygonPart::Circle)],
            ));
        }
    }
    let mut points: Vec<Uuid> = vec![];
    for (point, ..) in &behind {
        if !points.contains(point) {
            points.push(*point);
        }
    }
    if let Some(point) = points.iter().chain(picks).find(|p| fixed(**p)) {
        return Err(TransformError::Fixed(*point));
    }
    // What is picked leaves a copy before the source of the copy takes that along.
    behind.sort_by_key(|(point, ..)| std::cmp::Reverse(copy_depth(sketch, *point)));
    for (point, own, curves) in behind {
        if let Some(p) = sketch.point_position(point) {
            edit.push(SketchChange::AddPoint {
                id: own,
                point: SketchPoint {
                    pos: transform.place(p),
                    fixed: false,
                },
            });
            edit.switch(&curves, point, own);
        }
    }
    Ok(points)
}

/// A curve, polygon, pattern or constraint of `before` that `after` lost without being in `named`.
fn lost(before: &Sketch, after: &Sketch, named: &[Uuid]) -> Option<Uuid> {
    fn ids<T>(items: &[(Uuid, T)]) -> impl Iterator<Item = Uuid> + '_ {
        items.iter().map(|(id, _)| *id)
    }
    let all = |sketch: &Sketch| -> Vec<Uuid> {
        ids(&sketch.patterns)
            .chain(ids(&sketch.polygons))
            .chain(ids(&sketch.entities))
            .chain(ids(&sketch.constraints))
            .collect()
    };
    let kept: HashSet<Uuid> = all(after)
        .into_iter()
        .chain(named.iter().copied())
        .collect();
    all(before).into_iter().find(|id| !kept.contains(id))
}

/// The changes moving the `picks` of `sketch`, whose projected edges are resolved.
///
/// What is not picked stays where it is, apart from curves that end on a moved point. Constraints
/// and dimensions the move breaks go. A scaling scales the dimensions among the picks. The ones in
/// `expressions` follow an expression and refuse it. New points get ids from `id`, the same on
/// every call.
///
/// # Errors
///
/// A [`TransformError`] when a Fix or a fixed point holds what would move, an arc cannot follow, a dimension
/// cannot scale, or a curve or loop would collapse.
pub fn move_changes(
    sketch: &Sketch,
    picks: &[Uuid],
    transform: Transform,
    expressions: &[Uuid],
    id: Uuid,
) -> Result<Transformed, TransformError> {
    let group = Group::new(sketch, picks, false);
    let mut edit = Edit {
        sketch: sketch.clone(),
        changes: vec![],
        id,
    };
    let let_go = let_go(&mut edit, &group, picks, transform)?;
    let mut changes = edit.changes;
    changes.extend(
        sketch
            .points
            .iter()
            .filter(|(point, p)| group.goes(*point) && transform.moves(p.pos))
            .map(|(point, p)| SketchChange::MovePoint {
                id: *point,
                pos: transform.place(p.pos),
            }),
    );
    changes.extend(scale_changes(&group, transform, expressions, &let_go)?);
    let broken_before: HashSet<Uuid> = unmet(sketch).into_iter().collect();
    let placed = applied(sketch, &changes);
    let held = |after: &Sketch| {
        moved_despite_fix(sketch, after).map_or(Ok(()), |id| Err(TransformError::Fixed(id)))
    };
    held(&placed)?;
    within_reach(sketch, &placed, transform)?;
    let followed = follow(&group, &placed, &broken_before)?;
    changes.extend(followed);
    let moved = applied(sketch, &changes);
    let newly_unmet = |after: &Sketch| -> Vec<Uuid> {
        unmet(after)
            .into_iter()
            .filter(|c| !broken_before.contains(c))
            .collect()
    };
    changes.extend(handed_over(
        &group,
        &moved,
        &newly_unmet(&moved),
        &let_go,
        id,
    ));
    let after = applied(sketch, &changes);
    let removed = newly_unmet(&after);
    changes.extend(
        removed
            .iter()
            .map(|id| SketchChange::DeleteConstraint { id: *id }),
    );
    let after = applied(sketch, &changes);
    held(&after)?;
    within_reach(sketch, &after, transform)?;
    if let Some(collapse) = after.new_collapse(sketch) {
        return Err(TransformError::Collapses(collapse));
    }
    let mut curves = after.entities.iter().map(|(id, _)| *id);
    if let Some(arc) = curves.find(|id| is_round(sketch, *id) && !is_round(&after, *id)) {
        return Err(TransformError::ArcStays(arc));
    }
    if let Some(held) = lost(sketch, &after, &removed) {
        return Err(TransformError::HeldByCopy(held));
    }
    Ok(Transformed {
        changes,
        removed,
        let_go,
        copied: vec![],
    })
}

/// The geometry a Fix of `before` holds that lies elsewhere or has another radius in `after`.
fn moved_despite_fix(before: &Sketch, after: &Sketch) -> Option<Uuid> {
    let moved = |a: Uuid, b: Uuid| match (before.point_position(a), after.point_position(b)) {
        (Some(a), Some(b)) => a.distance(b) > STILL,
        _ => false,
    };
    let radius = |sketch: &Sketch, curve: Uuid| {
        let entity = sketch.entity(curve);
        entity.and_then(|e| e.saved_radius()).unwrap_or(0.0)
    };
    let held = |geometry: Uuid| {
        // A curve may have let go of a point that stayed, so its own points count before and after.
        let own = before.entity(geometry).zip(after.entity(geometry));
        own.is_some_and(|(was, is)| {
            was.points()
                .into_iter()
                .zip(is.points())
                .any(|(a, b)| moved(a, b))
        }) || (radius(before, geometry) - radius(after, geometry)).abs() > STILL
            || before.fixed_points(geometry).iter().any(|p| moved(*p, *p))
    };
    before
        .constraints
        .iter()
        .find_map(|(_, constraint)| match *constraint {
            SketchConstraint::Fix { geometry } if held(geometry) => Some(geometry),
            _ => None,
        })
}

/// Refuses an `after` that goes beyond [`REACH`], or beyond any number if `before` does so already.
fn within_reach(
    before: &Sketch,
    after: &Sketch,
    transform: Transform,
) -> Result<(), TransformError> {
    let limit = if within(before, REACH) {
        REACH
    } else {
        f64::MAX
    };
    if within(after, limit) {
        Ok(())
    } else if transform.scales() {
        Err(TransformError::TooLarge)
    } else {
        Err(TransformError::TooFar)
    }
}

/// Whether every place and radius of `sketch` is a number of at most `limit` from the origin, and
/// its dimensions are numbers a project can store.
fn within(sketch: &Sketch, limit: f64) -> bool {
    let places = sketch
        .points
        .iter()
        .map(|(_, p)| p.pos.distance(Point2D::default()));
    let radii = sketch
        .entities
        .iter()
        .filter_map(|(_, entity)| match *entity {
            SketchEntity::Text(ref text) => Some(text.height),
            ref entity => entity.saved_radius(),
        });
    let mut dimensions = sketch.constraints.iter().flat_map(|(id, constraint)| {
        let label = sketch.dimension_label(*id);
        [
            constraint_value(constraint),
            label.and_then(|at| at.along),
            label.map(|at| at.across),
        ]
        .into_iter()
        .flatten()
    });
    places.chain(radii).all(|reach| reach <= limit) && dimensions.all(f64::is_finite)
}

/// Changes putting the `unmet` constraints between moved geometry and a point it left onto the new point there.
fn handed_over(
    group: &Group<'_>,
    moved: &Sketch,
    unmet: &[Uuid],
    let_go: &[Uuid],
    id: Uuid,
) -> Vec<SketchChange> {
    let mut changes = vec![];
    for (constraint_id, constraint) in &moved.constraints {
        let refs = constraint.refs();
        if !unmet.contains(constraint_id)
            || !refs.iter().any(|r| let_go.contains(r))
            || !refs
                .iter()
                .all(|r| let_go.contains(r) || group.goes(*r) || group.whole(*r))
        {
            continue;
        }
        let to = |r: Uuid| {
            if !let_go.contains(&r) {
                return r;
            }
            // A polygon that left its center has a center of its own, which other curves then share no more.
            let shared = copy_id(id, r, 1);
            if moved.point_position(shared).is_some() {
                return shared;
            }
            group
                .sketch
                .polygons
                .iter()
                .find(|(polygon, p)| p.center == r && group.polygons.contains(polygon))
                .map_or(r, |(polygon, _)| {
                    polygon_part(*polygon, PolygonPart::Center)
                })
        };
        changes.push(SketchChange::SetConstraint {
            id: *constraint_id,
            constraint: with_refs(constraint, to),
        });
        if let Some(snapped) = moved.snapped(*constraint_id) {
            changes.push(SketchChange::SetAutomatic {
                id: *constraint_id,
                snapped: Some(to(snapped)),
            });
        }
    }
    changes
}

/// Whether both ends of `arc` lie equally far from its center, or on the ellipse of an elliptical one.
fn is_round(sketch: &Sketch, arc: Uuid) -> bool {
    if let Some((entity, ends)) = sketch
        .entity(arc)
        .and_then(|entity| Some((entity.clone(), entity.oval()?.ends?)))
    {
        return OvalPart::of(sketch, &entity).is_some_and(|part| {
            ends.into_iter()
                .filter_map(|end| sketch.point_position(end))
                .all(|end| part.oval.at(part.oval.nearest(end)).distance(end) <= ROUND)
        });
    }
    let Some(SketchEntity::Arc { center, start, end }) = sketch.entity(arc) else {
        return true;
    };
    let radius = |end| {
        sketch
            .point_position(center)
            .zip(sketch.point_position(end))
            .map(|(c, e)| c.distance(e))
    };
    radius(start)
        .zip(radius(end))
        .is_none_or(|(a, b)| (a - b).abs() <= ROUND)
}

/// Moves of the points that keep arcs round and fillet corners sharp where only a part of them went along in `moved`.
fn follow(
    group: &Group<'_>,
    moved: &Sketch,
    broken_before: &HashSet<Uuid>,
) -> Result<Vec<SketchChange>, TransformError> {
    let sketch = group.sketch;
    let mut arcs = vec![];
    let mut loose: HashSet<Uuid> = HashSet::new();
    // Copies move without being picked, and so does what is centered on them.
    let went = |point: Uuid| {
        group.goes(point)
            || moved.point_position(point).is_some_and(|now| {
                sketch
                    .point_position(point)
                    .is_none_or(|p| p.distance(now) > STILL)
            })
    };
    let can_follow = |point: Uuid| {
        !group.points.contains(&point) && group.free(point) && sketch.polygon_of(point).is_none()
    };
    for (id, entity) in &moved.entities {
        if !matches!(
            entity,
            SketchEntity::Arc { .. } | SketchEntity::EllipticalArc { .. }
        ) {
            continue;
        }
        let points = entity.points();
        if group.curves.contains(id)
            || group.copies.contains(id)
            || !points.iter().any(|p| went(*p))
        {
            continue;
        }
        arcs.push(*id);
        loose.extend(points.into_iter().filter(|p| can_follow(*p)));
    }
    for corner in sketch.fillets.iter().flat_map(|(_, f)| &f.corners) {
        let touched = corner
            .sides
            .iter()
            .map(|side| side.curve)
            .chain([corner.curve])
            .filter_map(|curve| moved.entity(curve))
            .any(|entity| {
                entity
                    .points()
                    .iter()
                    .any(|p| went(*p) || loose.contains(p))
            });
        if touched && !group.whole_corner(corner) {
            loose.extend(
                corner_points(corner)
                    .into_iter()
                    .filter(|p| can_follow(*p) && group.unused(*p)),
            );
        }
    }
    if loose.is_empty() {
        return arcs
            .into_iter()
            .find(|arc| !is_round(moved, *arc))
            .map_or(Ok(vec![]), |arc| Err(TransformError::ArcStays(arc)));
    }
    let reads_loose = |constraint: &SketchConstraint| {
        constraint.refs().iter().any(|r| {
            loose.contains(r)
                || moved
                    .entity(*r)
                    .is_some_and(|e| e.points().iter().any(|p| loose.contains(p)))
        })
    };
    let holding: Vec<Uuid> = moved
        .constraints
        .iter()
        .filter(|(id, c)| !moved.is_driven(*id) && !broken_before.contains(id) && reads_loose(c))
        .map(|(id, _)| *id)
        .collect();
    let settled = |kept: &[Uuid]| {
        let mut trial = moved.clone();
        trial.constraints.retain(|(id, _)| kept.contains(id));
        settle(&trial, &loose)
    };
    let places = settled(&holding).or_else(|| {
        let mut kept = vec![];
        let mut places = settled(&kept)?;
        for id in holding {
            kept.push(id);
            if let Some(better) = settled(&kept) {
                places = better;
            } else {
                kept.pop();
            }
        }
        Some(places)
    });
    let Some(places) = places else {
        return Err(TransformError::ArcStays(
            arcs.first().copied().unwrap_or_default(),
        ));
    };
    Ok(places
        .into_iter()
        .map(|(id, pos)| SketchChange::MovePoint { id, pos })
        .collect())
}

/// The changes adding a copy of the `picks` of `sketch`, whose projected edges are resolved, at their moved place.
///
/// The copy gets the constraints and dimensions among the picks that still hold there and shares
/// nothing with the original. Its ids come from `id`, the same on every call.
///
/// # Errors
///
/// A [`TransformError`] when the copy would lie too far away, or a curve or loop of it would
/// collapse, which the error names by the original.
#[allow(clippy::too_many_lines)]
pub fn copy_changes(
    sketch: &Sketch,
    picks: &[Uuid],
    transform: Transform,
    id: Uuid,
) -> Result<Transformed, TransformError> {
    let group = Group::new(sketch, picks, true);
    let copy = |source: Uuid| copy_id(id, source, 1);
    let mut copies: HashMap<Uuid, Uuid> = group
        .points
        .iter()
        .chain(&group.curves)
        .map(|source| (*source, copy(*source)))
        .collect();
    let polygons: Vec<(Uuid, SketchPolygon)> = sketch
        .polygons
        .iter()
        .filter(|(polygon, _)| group.polygons.contains(polygon))
        .copied()
        .collect();
    for (polygon, shape) in &polygons {
        copies.extend(
            shape
                .parts(*polygon)
                .into_iter()
                .map(|(source, part)| (source, polygon_part(copy(*polygon), part))),
        );
    }
    let to = |source: Uuid| copies.get(&source).copied().unwrap_or(source);
    let mut sources: Vec<Uuid> = group.points.iter().copied().collect();
    sources.sort_by_key(|source| sketch.points.iter().position(|(id, _)| id == source));
    let mut changes: Vec<SketchChange> = sources
        .into_iter()
        // A copied polygon places its other corners itself.
        .filter(|source| {
            !matches!(
                sketch.polygon_of(*source),
                Some((polygon, PolygonPart::Corner(k))) if k > 0 && group.polygons.contains(&polygon)
            )
        })
        .filter_map(|source| {
            Some(SketchChange::AddPoint {
                id: to(source),
                point: SketchPoint {
                    pos: transform.place(sketch.point_position(source)?),
                    fixed: false,
                },
            })
        })
        .collect();
    changes.extend(
        polygons
            .iter()
            .map(|(polygon, shape)| SketchChange::SetPolygon {
                id: copy(*polygon),
                polygon: SketchPolygon {
                    center: to(shape.center),
                    ..*shape
                },
            }),
    );
    for (curve, entity) in &sketch.entities {
        if !group.curves.contains(curve) {
            continue;
        }
        if sketch.polygon_of(*curve).is_none() {
            changes.push(SketchChange::AddEntity {
                id: to(*curve),
                entity: match with_points(entity, to) {
                    SketchEntity::Spline {
                        mut through,
                        closed,
                    } => {
                        for p in &mut through {
                            p.back = p.back.map(|back| back * transform.factor);
                        }
                        SketchEntity::Spline { through, closed }
                    }
                    SketchEntity::Text(mut text) => {
                        text.height *= transform.factor;
                        SketchEntity::Text(text)
                    }
                    mut entity => {
                        if let Some(minor) = entity.saved_radius_mut() {
                            *minor *= transform.factor;
                        }
                        entity
                    }
                },
            });
        }
        if sketch.construction.contains(curve) {
            changes.push(SketchChange::SetConstruction {
                id: to(*curve),
                construction: true,
            });
        }
    }
    let placed = applied(sketch, &changes);
    within_reach(sketch, &placed, transform)?;
    let mut held = copied_constraints(&group, &placed, &copies, transform, id);
    changes.append(&mut held.changes);
    changes.extend(copied_fillets(&group, &held.copied, copy, to));
    let mut originals: HashMap<Uuid, Uuid> = copies.iter().map(|(s, c)| (*c, *s)).collect();
    originals.extend(sketch.fillets.iter().map(|(f, _)| (copy(*f), *f)));
    let after = applied(sketch, &changes);
    within_reach(sketch, &after, transform)?;
    if let Some(collapse) = copy_collapse(sketch, &after, &originals) {
        return Err(TransformError::Collapses(collapse));
    }
    held.copied.retain(|(source, _)| {
        sketch
            .constraints
            .iter()
            .any(|(id, c)| id == source && rescaled(c, transform).is_none())
    });
    Ok(Transformed { changes, ..held })
}

/// The first collapse in `after` that `sketch` does not have, each copy named by its original in `originals`.
fn copy_collapse(
    sketch: &Sketch,
    after: &Sketch,
    originals: &HashMap<Uuid, Uuid>,
) -> Option<Collapse> {
    let original = |id: Uuid| originals.get(&id).copied().unwrap_or(id);
    let had = sketch.collapses();
    after
        .collapses()
        .into_iter()
        .map(|collapse| match collapse {
            Collapse::Curve(id) => Collapse::Curve(original(id)),
            Collapse::Region(lines) => Collapse::Region(lines.into_iter().map(original).collect()),
            Collapse::Folded { curve, fillet } => Collapse::Folded {
                curve: original(curve),
                fillet: original(fillet),
            },
        })
        .find(|collapse| !had.contains(collapse))
}

/// Copies of the constraints among the copied geometry that hold in `placed`, the sketch with only the geometry copied.
fn copied_constraints(
    group: &Group<'_>,
    placed: &Sketch,
    copies: &HashMap<Uuid, Uuid>,
    transform: Transform,
    id: Uuid,
) -> Transformed {
    let sketch = group.sketch;
    let copy = |source: Uuid| copy_id(id, source, 1);
    let to = |source: Uuid| copies.get(&source).copied().unwrap_or(source);
    let mut changes = vec![];
    let inside: Vec<(Uuid, SketchConstraint)> = sketch
        .constraints
        .iter()
        .filter(|(_, c)| c.refs().iter().all(|r| copies.contains_key(r)))
        .map(|(id, c)| {
            let c = with_refs(c, to);
            (*id, rescaled(&c, transform).unwrap_or(c))
        })
        .collect();
    let mut trial = placed.clone();
    trial.constraints = inside
        .iter()
        .map(|(source, c)| (copy(*source), c.clone()))
        .collect();
    trial.driven = sketch.driven.iter().map(|source| copy(*source)).collect();
    let lost = unmet(&trial);
    let broken_before = unmet(sketch);
    let mut removed = vec![];
    let mut kept = vec![];
    for (source, constraint) in inside {
        if lost.contains(&copy(source)) {
            if !broken_before.contains(&source) {
                removed.push(source);
            }
            continue;
        }
        let id = copy(source);
        changes.push(SketchChange::AddConstraint { id, constraint });
        if let Some(at) = sketch.dimension_label(source) {
            changes.push(SketchChange::PlaceDimension {
                id,
                at: scaled(at, transform.factor),
            });
        }
        if sketch.is_driven(source) {
            changes.push(SketchChange::SetDriven { id, driven: true });
        }
        if let Some(snapped) = sketch.snapped(source) {
            changes.push(SketchChange::SetAutomatic {
                id,
                snapped: Some(to(snapped)),
            });
        }
        kept.push((source, id));
    }
    Transformed {
        changes,
        removed,
        let_go: vec![],
        copied: kept,
    }
}

/// Changes recording copies of the fillets whose every corner was copied.
fn copied_fillets(
    group: &Group<'_>,
    copied: &[(Uuid, Uuid)],
    copy: impl Fn(Uuid) -> Uuid,
    to: impl Fn(Uuid) -> Uuid,
) -> Vec<SketchChange> {
    group
        .sketch
        .fillets
        .iter()
        .filter(|(_, fillet)| fillet.corners.iter().all(|c| group.whole_corner(c)))
        .map(|(id, fillet)| SketchChange::SetFillet {
            id: copy(*id),
            fillet: SketchFillet {
                shape: fillet.shape,
                corners: fillet
                    .corners
                    .iter()
                    .map(|corner| FilletCorner {
                        sharp: to(corner.sharp),
                        sides: corner.sides.map(|side| FilletSide {
                            curve: to(side.curve),
                            was: to(side.was),
                            end: to(side.end),
                        }),
                        curve: to(corner.curve),
                        constraints: corner
                            .constraints
                            .iter()
                            .filter_map(|c| {
                                copied
                                    .iter()
                                    .find(|(source, _)| source == c)
                                    .map(|(_, c)| *c)
                            })
                            .collect(),
                    })
                    .collect(),
            },
        })
        .collect()
}
