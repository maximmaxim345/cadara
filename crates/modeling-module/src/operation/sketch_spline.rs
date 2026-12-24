//! Splines of a sketch: their points, arms and the changes that edit them.

use super::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use super::sketch_pattern::PatternCopy;
use super::sketch_solve::{arms_tied, is_met};
use super::Operation;
use crate::free_curve::{usable_length, Chain, Cubic};
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// A point a spline runs through.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SplinePoint {
    pub point: Uuid,
    /// The end of the arm toward the next point, `None` while nobody used it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<Uuid>,
    /// How far the other end of the arm lies from the point, in millimeters. It lies opposite, so the arm keeps one direction. `None` at a free end of the curve, where both sides are as long.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<f64>,
}

impl Eq for SplinePoint {}

impl std::hash::Hash for SplinePoint {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.point.hash(state);
        self.handle.hash(state);
        self.back.map(f64::to_bits).hash(state);
    }
}

impl SplinePoint {
    #[must_use]
    pub const fn new(point: Uuid) -> Self {
        Self {
            point,
            handle: None,
            back: None,
        }
    }

    /// The point without a length no arm can have, and without one where no arm is used.
    pub(super) fn checked(self) -> Self {
        Self {
            back: usable_length(self.back).filter(|_| self.handle.is_some()),
            ..self
        }
    }
}

impl SketchEntity {
    /// The entity without the lengths no arm can have.
    pub(super) fn checked(self) -> Self {
        match self {
            Self::Spline { through, closed } => Self::Spline {
                through: through.into_iter().map(SplinePoint::checked).collect(),
                closed,
            },
            other => other,
        }
    }
}

/// The point an arm belongs to: its spline and its place among the spline's points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArmOf {
    pub spline: Uuid,
    pub index: usize,
}

/// An arm as the curve had it before a change.
#[derive(Debug, Clone, Copy)]
pub(super) struct ArmSide {
    /// Whether its point ended an open curve, so both sides were one.
    free: bool,
    /// How long its side toward the point before was.
    behind: f64,
}

/// Whether `constraint` holds where the end `arm` of an arm lies, not only the direction of the arm.
fn holds_place(constraint: &SketchConstraint, arm: Uuid) -> bool {
    match constraint {
        SketchConstraint::Horizontal { .. }
        | SketchConstraint::Vertical { .. }
        | SketchConstraint::Parallel { .. }
        | SketchConstraint::Perpendicular { .. }
        | SketchConstraint::Tangent { .. }
        | SketchConstraint::Angle { .. }
        | SketchConstraint::ArmLength { .. } => false,
        SketchConstraint::PointLineDistance { point, .. }
        | SketchConstraint::PointOnEntity { point, .. } => *point == arm,
        other => other.refs().contains(&arm),
    }
}

/// The side of an arm toward the point before, which lies opposite its stored end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OtherSide {
    pub end: Point2D,
    /// How far the end lies from the arm's point, in millimeters.
    pub length: f64,
}

/// The id that stands for the end of the arm `handle` toward the point before, which no sketch stores.
#[must_use]
pub const fn back_end(handle: Uuid) -> Uuid {
    const SALT: u128 = 0x5be0_cd19_137e_2179_1f83_d9ab_fb41_bd6b;
    Uuid::from_u128(handle.as_u128() ^ SALT)
}

impl Sketch {
    /// The points of spline `id` in their order, `None` for other curves.
    #[must_use]
    pub fn spline_points(&self, id: Uuid) -> Option<&[SplinePoint]> {
        self.entities.iter().find_map(|(i, entity)| match entity {
            SketchEntity::Spline { through, .. } if *i == id => Some(through.as_slice()),
            _ => None,
        })
    }

    /// Whether `id` is a spline, a fixed curve or a text, which bend freely where lines, circles and arcs don't.
    #[must_use]
    pub fn bends_freely(&self, id: Uuid) -> bool {
        matches!(
            self.entity(id),
            Some(SketchEntity::Spline { .. } | SketchEntity::Curve(_) | SketchEntity::Text(_))
        )
    }

    fn splines(&self) -> impl Iterator<Item = (Uuid, &Vec<SplinePoint>)> {
        self.entities
            .iter()
            .filter_map(|(id, entity)| match entity {
                SketchEntity::Spline { through, .. } => Some((*id, through)),
                _ => None,
            })
    }

    /// The spline point whose used arm ends at `handle`.
    #[must_use]
    pub fn arm_of(&self, handle: Uuid) -> Option<ArmOf> {
        self.splines().find_map(|(spline, through)| {
            let index = through.iter().position(|p| p.handle == Some(handle))?;
            Some(ArmOf { spline, index })
        })
    }

    /// The used arm whose [`back_end`] is `id`.
    #[must_use]
    pub fn arm_behind(&self, id: Uuid) -> Option<Uuid> {
        // Salting twice gives the first id back.
        let handle = back_end(id);
        self.arm_of(handle).map(|_| handle)
    }

    /// The other side of the used arm ending at `handle`, `None` at a free end of the curve, where it stays as long as the arm.
    #[must_use]
    pub fn other_side(&self, handle: Uuid) -> Option<OtherSide> {
        let arm = self.arm_of(handle)?;
        let length = self.other_length(arm)?;
        let (_, end) = self.arm_ends(arm.spline, arm.index)?;
        Some(OtherSide { end, length })
    }

    /// How long the other side of the used `arm` is, `None` at a free end of the curve.
    fn other_length(&self, arm: ArmOf) -> Option<f64> {
        if self.is_curve_end(arm.spline, arm.index) {
            return None;
        }
        let own = self.spline_points(arm.spline)?.get(arm.index)?;
        usable_length(own.back).or_else(|| {
            let (_, end) = self.arm_ends(arm.spline, arm.index)?;
            Some(end.distance(self.point_position(own.point)?))
        })
    }

    /// The used arms with a length of their own on the other side, each with that length, those of pattern copies among them.
    pub(super) fn other_sides(&self) -> Vec<(Uuid, f64)> {
        self.splines()
            .flat_map(|(spline, through)| {
                let handles = through.iter().enumerate();
                handles.filter_map(move |(index, p)| Some((p.handle?, ArmOf { spline, index })))
            })
            .filter_map(|(handle, arm)| Some((handle, self.other_length(arm)?)))
            .collect()
    }

    /// The used arms of spline `id` with a length of their own on the other side, each with that length.
    pub(super) fn sides_of(&self, id: Uuid) -> Vec<(Uuid, f64)> {
        let through = self.spline_points(id).unwrap_or_default().iter();
        through
            .enumerate()
            .filter_map(|(index, p)| {
                let length = self.other_length(ArmOf { spline: id, index })?;
                Some((p.handle?, length))
            })
            .collect()
    }

    /// Whether a Fix holds spline `id`.
    fn is_fixed_spline(&self, id: Uuid) -> bool {
        self.has_equivalent(&SketchConstraint::Fix { geometry: id })
    }

    /// How long a Fix of its spline holds the other side of the used arm ending at `handle`.
    pub(super) fn fixed_side(&self, handle: Uuid) -> Option<f64> {
        let arm = self.arm_of(handle)?;
        self.is_fixed_spline(arm.spline)
            .then(|| self.other_length(arm))?
    }

    /// Gives the arms the lengths their dimensions hold, and drops the dimensions of arms without another side of their own.
    pub(super) fn hold_arms(&mut self) {
        let lengths: Vec<(Uuid, Uuid, f64)> = self
            .constraints
            .iter()
            .filter_map(|(id, c)| match *c {
                SketchConstraint::ArmLength { arm, value } => Some((*id, arm, value)),
                _ => None,
            })
            .collect();
        for (id, handle, length) in lengths {
            let Some(ArmOf { spline, index }) = self.arm_of(handle).filter(|arm| {
                self.other_length(*arm).is_some() && self.pattern_copy(arm.spline).is_none()
            }) else {
                self.constraints.retain(|(c, _)| *c != id);
                continue;
            };
            let held = usable_length(Some(length)).filter(|_| !self.is_driven(id));
            let Some((_, SketchEntity::Spline { through, .. })) =
                self.entities.iter_mut().find(|(i, _)| *i == spline)
            else {
                continue;
            };
            if held.is_some() && through[index].back != held {
                through[index].back = held;
                self.place_copies_from(spline);
            }
        }
    }

    /// A used arm as the line from its point to its end, which its end's id stands for in constraints.
    pub(super) fn arm_line(&self, handle: Uuid) -> Option<SketchEntity> {
        let arm = self.arm_of(handle)?;
        Some(SketchEntity::Line {
            start: self.spline_points(arm.spline)?[arm.index].point,
            end: handle,
        })
    }

    /// The splines running through `point`, with its place in each.
    #[must_use]
    pub fn splines_through(&self, point: Uuid) -> Vec<ArmOf> {
        self.splines()
            .filter_map(|(spline, through)| {
                let index = through.iter().position(|p| p.point == point)?;
                Some(ArmOf { spline, index })
            })
            .collect()
    }

    /// Every used arm as its point and its end.
    pub(super) fn used_arms(&self) -> Vec<(Uuid, Uuid)> {
        self.splines()
            .flat_map(|(_, through)| through)
            .filter_map(|p| Some((p.point, p.handle?)))
            .collect()
    }

    /// The arm end of the point at place `index` of spline `id` where it shapes the curve, `None` for an arm nobody used and one of no length.
    pub(super) fn used_arm(&self, id: Uuid, index: usize) -> Option<Uuid> {
        let own = self.spline_points(id)?.get(index)?;
        let handle = own.handle?;
        let (at, end) = (
            self.point_position(own.point)?,
            self.point_position(handle)?,
        );
        usable_length(Some(end.distance(at))).map(|_| handle)
    }

    /// The points but the ends of used arms, which draw and pick only while their spline is worked on, and what a projected ellipse only starts at.
    pub fn drawn_points(&self) -> impl Iterator<Item = &(Uuid, SketchPoint)> {
        let mut hidden = self.unoffered_points();
        hidden.extend(self.used_arms().into_iter().map(|(_, end)| end));
        self.points
            .iter()
            .filter(move |(id, _)| !hidden.contains(id))
    }

    /// The ends of the arms of the point at place `index` of spline `id`, toward the next and toward the previous point, used or not.
    #[must_use]
    pub fn arm_ends(&self, id: Uuid, index: usize) -> Option<(Point2D, Point2D)> {
        Chain::of_spline(self, id)?.arms(index)
    }

    /// Takes `point` out of spline `only`, or out of every spline running through it, and deletes a spline left with one point.
    pub(super) fn leave_splines(&mut self, only: Option<Uuid>, point: Uuid) {
        let mut dead: Vec<Uuid> = Vec::new();
        for (id, entity) in &mut self.entities {
            let SketchEntity::Spline { through, closed } = entity else {
                continue;
            };
            if only.is_some_and(|only| only != *id) {
                continue;
            }
            for p in through.iter_mut().filter(|p| p.handle == Some(point)) {
                (p.handle, p.back) = (None, None);
            }
            let before = through.len();
            through.retain(|p| p.point != point);
            if through.len() == before {
                continue;
            }
            // Two points hold no area between them.
            *closed &= through.len() > 2;
            if through.len() < 2 {
                dead.push(*id);
            }
        }
        self.constraints
            .retain(|(_, c)| !c.refs().iter().any(|r| dead.contains(r)));
        self.entities.retain(|(id, _)| !dead.contains(id));
    }

    pub(super) fn add_spline_point(
        &mut self,
        id: Uuid,
        between: [Option<Uuid>; 2],
        point: SplinePoint,
    ) {
        let Some(through) = self.spline_points(id) else {
            return;
        };
        if through.iter().any(|p| p.point == point.point) {
            return;
        }
        let place = |id: Option<Uuid>| id.and_then(|id| through.iter().position(|p| p.point == id));
        let index = match between.map(place) {
            [Some(a), Some(b)] => self.place_in_gap(through, a, b, point.point),
            // Beside the neighbor that is left when another writer deleted one, at the end without both.
            [Some(a), None] => a + 1,
            [None, b] => b.unwrap_or(through.len()),
        };
        let point = self.with_its_arm(point);
        if let Some((_, SketchEntity::Spline { through, .. })) =
            self.entities.iter_mut().find(|(i, _)| *i == id)
        {
            through.insert(index, point);
        }
    }

    /// `own` without an arm whose end the sketch doesn't have, as after the writer who stored the end took it back. No drag could move that arm.
    fn with_its_arm(&self, own: SplinePoint) -> SplinePoint {
        let handle = own
            .handle
            .filter(|end| self.points.iter().any(|(id, _)| id == end));
        SplinePoint { handle, ..own }.checked()
    }

    /// Where `point` goes in `through` between the places `a` and `b`, among the points other writers put there: in the order they lie along the line from `a` to `b`, which every platform finds alike.
    fn place_in_gap(&self, through: &[SplinePoint], a: usize, b: usize, point: Uuid) -> usize {
        // Past the last point a closed spline goes on to the first.
        let end = if b > a { b } else { through.len() };
        let along = |id: Uuid| -> Option<f64> {
            let [from, to, p] =
                [through[a].point, through[b].point, id].map(|i| self.point_position(i));
            let (from, to, p) = (from?, to?, p?);
            #[allow(
                clippy::suboptimal_flops,
                reason = "a fused multiply-add rounds differently from one platform to the next"
            )]
            Some((p.x - from.x) * (to.x - from.x) + (p.y - from.y) * (to.y - from.y))
        };
        let Some(own) = along(point) else {
            return a + 1;
        };
        let further = |other: Uuid| {
            along(other).is_some_and(|at| at.total_cmp(&own).then(other.cmp(&point)).is_gt())
        };
        (a + 1..end)
            .find(|i| further(through[*i].point))
            .unwrap_or(end)
    }

    /// Runs spline `id` on from its last point to the first, or opens it there. Two points hold no area between them.
    pub(super) fn close_spline(&mut self, id: Uuid, close: bool) {
        if let Some((_, SketchEntity::Spline { through, closed })) =
            self.entities.iter_mut().find(|(i, _)| *i == id)
        {
            *closed = close && through.len() > 2;
        }
    }

    pub(super) fn set_spline_handle(
        &mut self,
        id: Uuid,
        point: Uuid,
        handle: Option<Uuid>,
        back: Option<f64>,
    ) {
        let shaped = self.with_its_arm(SplinePoint {
            point,
            handle,
            back,
        });
        if let Some((_, SketchEntity::Spline { through, .. })) =
            self.entities.iter_mut().find(|(i, _)| *i == id)
        {
            if let Some(p) = through.iter_mut().find(|p| p.point == point) {
                *p = shaped;
            }
        }
    }

    /// Every used arm by its end, but those of pattern copies.
    pub(super) fn arm_sides(&self) -> HashMap<Uuid, ArmSide> {
        let armed = self
            .splines()
            .filter(|(_, through)| through.iter().any(|p| p.handle.is_some()));
        let mut sides = HashMap::new();
        for (id, through) in armed {
            let Some(chain) = Chain::of_spline(self, id) else {
                continue;
            };
            for (index, own) in through.iter().enumerate() {
                let side = own.handle.and_then(|handle| {
                    let (_, behind) = chain.arms(index)?;
                    let side = ArmSide {
                        free: self.is_curve_end(id, index),
                        behind: behind.distance(self.point_position(own.point)?),
                    };
                    Some((handle, side))
                });
                sides.extend(side.filter(|_| self.pattern_copy(id).is_none()));
            }
        }
        sides
    }

    /// Whether the point at place `index` of spline `id` ends the open curve.
    fn is_curve_end(&self, id: Uuid, index: usize) -> bool {
        self.entities.iter().any(|(i, e)| {
            matches!(e, SketchEntity::Spline { through, closed: false }
                if *i == id && (index == 0 || index + 1 == through.len()))
        })
    }

    /// Gives each arm at an end of its curve one length, and each arm that left one the length it had on both sides, so the curve stays as `before` has it.
    pub(super) fn settle_arm_sides(&mut self, before: &HashMap<Uuid, ArmSide>) {
        let arms: Vec<(ArmOf, SplinePoint)> = self
            .splines()
            .flat_map(|(spline, through)| {
                let points = through.iter().enumerate();
                points.map(move |(index, own)| (ArmOf { spline, index }, *own))
            })
            .filter(|(_, own)| own.handle.is_some())
            .collect();
        for (ArmOf { spline, index }, own) in arms {
            let Some(handle) = own.handle.filter(|_| self.pattern_copy(spline).is_none()) else {
                continue;
            };
            let free = self.is_curve_end(spline, index);
            let was = before.get(&handle);
            let back = match was {
                _ if free => None,
                Some(was) if was.free => Some(was.behind),
                _ => own.back,
            };
            if back != own.back {
                self.set_spline_handle(spline, own.point, Some(handle), back);
            }
            // The curve before the last point ends on the other side of its arm, which the stored end sets from now on.
            if let Some(was) = was.filter(|was| free && !was.free && index > 0) {
                self.reach_arm(own.point, handle, was.behind);
                self.hold_whole_arm(own.point, handle, was.behind);
            }
        }
    }

    /// Turns the dimensions on the other side of the arm at `point`, which was `length` long, into ones of the arm itself, whose sides are one from now on.
    fn hold_whole_arm(&mut self, point: Uuid, handle: Uuid, length: f64) {
        for (id, constraint) in &mut self.constraints {
            let value = match *constraint {
                SketchConstraint::ArmLength { arm, value } if arm == handle => value,
                _ => continue,
            };
            *constraint = SketchConstraint::Distance {
                a: point,
                b: handle,
                value,
                axis: DistanceAxis::Aligned,
            };
            // It is measured the other way round now, so its value stays on the same side of the arm.
            for (_, at) in self.dimension_labels.iter_mut().filter(|(i, _)| i == id) {
                at.along = at.along.map(|along| -(length + along));
                at.across = -at.across;
            }
        }
    }

    /// Moves the end `handle` of the arm at `point` along it until it is `length` long, without the constraints that hold it elsewhere or besides a dimension of that length.
    fn reach_arm(&mut self, point: Uuid, handle: Uuid, length: f64) {
        let (Some(at), Some(end)) = (self.point_position(point), self.point_position(handle))
        else {
            return;
        };
        let reach = end.distance(at);
        let held = self.constraints.iter().any(|(id, c)| {
            matches!(c, SketchConstraint::ArmLength { arm, .. } if *arm == handle)
                && !self.is_driven(*id)
        });
        let as_long = (reach - length).abs() <= 1e-9;
        if usable_length(Some(reach)).is_none() || (as_long && !held) {
            return;
        }
        let along = |at: f64, end: f64| math::mul_add(end - at, length / reach, at);
        let pos = Point2D::new(along(at.x, end.x), along(at.y, end.y));
        for (_, end) in self.points.iter_mut().filter(|(id, _)| *id == handle) {
            end.pos = pos;
        }
        let driven = &self.driven;
        self.constraints
            .retain(|(id, c)| driven.contains(id) || !holds_place(c, handle));
    }

    /// Deletes the arm ends in `before` that no spline uses any more, with their constraints.
    pub(super) fn drop_unused_arms(&mut self, before: &HashSet<Uuid>) {
        if before.is_empty() {
            return;
        }
        let used: HashSet<Uuid> = self.used_arms().into_iter().map(|(_, h)| h).collect();
        let gone: HashSet<Uuid> = before.difference(&used).copied().collect();
        if gone.is_empty() {
            return;
        }
        self.constraints
            .retain(|(_, c)| !c.refs().iter().any(|r| gone.contains(r)));
        self.points.retain(|(id, _)| !gone.contains(id));
    }
}

/// An ellipse a drag moves by its center.
pub(super) struct MovedOval {
    pub(super) id: Uuid,
    pub(super) center: Uuid,
    /// Its radius beside the axis point.
    pub(super) minor: f64,
    /// Its other points.
    points: Vec<Uuid>,
}

/// The ellipses that move whole when their center does.
///
/// A drag that pulls its other points or its outline resizes it instead.
pub(super) fn moved_ovals(sketch: &Sketch, pulled: &[Uuid]) -> Vec<MovedOval> {
    sketch
        .entities
        .iter()
        .filter_map(|(id, entity)| {
            let center = entity.oval()?.center;
            let mut points = entity.points();
            points.retain(|p| *p != center);
            let outline_pulled = sketch.constraints.iter().any(|(_, c)| {
                matches!(c, SketchConstraint::PointOnEntity { point, entity }
                    if entity == id && pulled.contains(point))
            });
            let resized = outline_pulled || points.iter().any(|p| pulled.contains(p));
            (!resized).then_some(MovedOval {
                id: *id,
                center,
                minor: entity.saved_radius()?,
                points,
            })
        })
        .collect()
}

/// Moves the arms of spline points and the points of ellipses in `positions` along with the points they belong to, but for the ones in `pulled`.
///
/// The solver moves as little as it can, so it would leave them behind and bend the curve.
pub(super) fn carry_arms(sketch: &Sketch, pulled: &[Uuid], positions: &mut [(Uuid, Point2D)]) {
    let mut arms = sketch.used_arms();
    for oval in moved_ovals(sketch, pulled) {
        arms.extend(oval.points.iter().map(|point| (oval.center, *point)));
    }
    if arms.is_empty() {
        return;
    }
    let copied = sketch.pattern_copies();
    let of_patterns: HashSet<Uuid> = copied.iter().map(|(id, _)| *id).collect();
    let solved: HashMap<Uuid, Point2D> = positions.iter().copied().collect();
    let carried: HashMap<Uuid, Point2D> = arms
        .into_iter()
        .filter(|(_, handle)| !pulled.contains(handle) && !of_patterns.contains(handle))
        .filter_map(|(point, handle)| {
            let (_, stored) = sketch.points.iter().find(|(id, _)| *id == handle)?;
            let (from, to) = (sketch.point_position(point)?, *solved.get(&point)?);
            let at = Point2D::new(
                stored.pos.x + (to.x - from.x),
                stored.pos.y + (to.y - from.y),
            );
            (from != to && !stored.fixed).then_some((handle, at))
        })
        .collect();
    if carried.is_empty() {
        return;
    }
    let tied: HashSet<Uuid> = sketch
        .constraints
        .iter()
        .filter(|(id, _)| !sketch.is_driven(*id))
        .flat_map(|(_, c)| c.refs())
        .filter(|id| carried.contains_key(id))
        .collect();
    let settled = if tied.is_empty() {
        HashMap::new()
    } else {
        let mut still = sketch.clone();
        for (id, p) in &mut still.points {
            if let Some(at) = carried.get(id).or_else(|| solved.get(id)) {
                p.pos = *at;
            }
            p.fixed |= !tied.contains(id);
        }
        // Where the constraints of an arm have no place for it there, it stays where the solver put it.
        arms_tied(&still, &tied).unwrap_or_else(|| {
            tied.iter()
                .filter_map(|id| Some((*id, *solved.get(id)?)))
                .collect()
        })
    };
    for (id, pos) in positions.iter_mut() {
        if let Some(at) = settled.get(id).or_else(|| carried.get(id)) {
            *pos = *at;
        }
    }
    // The solver placed the copies of these ends where it left the ends behind.
    let behind: Vec<(Uuid, PatternCopy)> = copied
        .into_iter()
        .filter(|(_, copy)| carried.contains_key(&copy.source))
        .collect();
    if behind.is_empty() {
        return;
    }
    let now: HashMap<Uuid, Point2D> = positions.iter().copied().collect();
    let mut placed = sketch.clone();
    for (id, p) in &mut placed.points {
        p.pos = now.get(id).copied().unwrap_or(p.pos);
    }
    let again: HashMap<Uuid, Point2D> = behind
        .into_iter()
        .filter_map(|(id, copy)| {
            let kind = &placed.pattern(copy.pattern)?.kind;
            let from = placed.point_position(copy.source)?;
            Some((id, placed.pattern_place(kind, copy.index, from)?))
        })
        .collect();
    for (id, pos) in positions {
        if let Some(at) = again.get(id) {
            *pos = *at;
        }
    }
}

/// A place that ends the kept part of a cut spline: where on the spline, and the sketch point there.
#[derive(Debug, Clone, Copy)]
pub(super) struct CutEnd {
    pub param: f64,
    pub point: Uuid,
}

/// A place along the curve of a spline: one of its own points, by the count of pieces before it, or a cut.
#[derive(Clone, Copy)]
enum Stop {
    Own(usize),
    Cut(CutEnd),
}

/// The changes that put the end of an arm at `pos`, `handle` being the one it has, and its id.
fn arm_end(
    sketch: &Sketch,
    handle: Option<Uuid>,
    pos: Point2D,
    next_id: &mut impl FnMut() -> Uuid,
) -> (Uuid, Option<SketchChange>) {
    let Some(id) = handle else {
        let id = next_id();
        let point = SketchPoint { pos, fixed: false };
        return (id, Some(SketchChange::AddPoint { id, point }));
    };
    let moves = sketch.point_position(id) != Some(pos);
    (id, moves.then_some(SketchChange::MovePoint { id, pos }))
}

/// The points of the part of spline `id` from `from` to `to`, each `None` for the end the spline has there, and the changes storing its arms.
///
/// The part runs exactly where the spline runs: each cut end and the point next to it get an arm that holds the direction and the lengths the curve has there. A closed spline runs on past its first point.
pub(super) fn part_of(
    sketch: &Sketch,
    id: Uuid,
    from: Option<CutEnd>,
    to: Option<CutEnd>,
    next_id: &mut impl FnMut() -> Uuid,
) -> Option<(Vec<SplinePoint>, Vec<SketchChange>)> {
    /// Cuts this near to a point of the spline lie on it.
    const NEAR: f64 = 1e-9;
    let chain = Chain::of_spline(sketch, id)?;
    let through = sketch.spline_points(id)?;
    let pieces = chain.pieces();
    // A cut that reuses a point of the spline lies on it, however far off a solve left the two.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a place on the curve is a small count"
    )]
    let on_own = |cut: CutEnd| {
        let joint = cut.param.round();
        let own = through.get(chain.joint(joint as usize))?;
        (own.point == cut.point).then_some(CutEnd {
            param: joint,
            ..cut
        })
    };
    let [from, to] = [from, to].map(|cut| cut.map(|cut| on_own(cut).unwrap_or(cut)));
    let start = from.map_or(0.0, |cut| cut.param);
    let mut end = to.map_or_else(|| chain.end(), |cut| cut.param);
    if chain.is_closed() && end <= start {
        end += chain.end();
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let inside = {
        let first = from.map_or(0, |_| (start + NEAR) as usize + 1);
        let after = to.map_or(pieces.len() + 1, |_| (end - NEAR).ceil() as usize);
        first..after
    };
    #[allow(clippy::cast_precision_loss)]
    let stops: Vec<(f64, Stop)> = from
        .map(|cut| (start, Stop::Cut(cut)))
        .into_iter()
        .chain(inside.map(|joint| (joint as f64, Stop::Own(joint))))
        .chain(to.map(|cut| (end, Stop::Cut(cut))))
        .collect();
    if stops.len() < 2 {
        return None;
    }
    // The curve from each stop to the next, and whether it is less than the piece the spline had there.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let gaps: Vec<(Cubic, bool)> = stops
        .windows(2)
        .map(|pair| {
            let joint = (pair[0].0 + NEAR) as usize;
            let on_piece = |param: f64| (param - joint as f64).clamp(0.0, 1.0);
            let (t0, t1) = (on_piece(pair[0].0), on_piece(pair[1].0));
            let gap = pieces[joint % pieces.len()].part(t0, t1);
            (gap, t1 - t0 < 1.0 - NEAR)
        })
        .collect();
    let mut points = Vec::new();
    let mut changes = Vec::new();
    for (i, (_, stop)) in stops.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| gaps[i]);
        let after = gaps.get(i).copied();
        let (own, needs_arm) = match *stop {
            Stop::Cut(cut) => (SplinePoint::new(cut.point), true),
            Stop::Own(joint) => {
                let place = chain.joint(joint);
                let shorter = [before, after]
                    .iter()
                    .flatten()
                    .any(|(_, shorter)| *shorter);
                // The bend fades out at a free end however long the curve is after it.
                let free = before.is_none() || after.is_none();
                let used = sketch.used_arm(id, place).is_some();
                (through[place], shorter && (used || !free))
            }
        };
        if !needs_arm {
            points.push(own);
            continue;
        }
        let ahead = after.map(|(gap, _)| (gap.control[0], gap.control[1]));
        let behind = before.map(|(gap, _)| (gap.control[3], gap.control[2]));
        let (at, end) = ahead.or(behind)?;
        let pos = if ahead.is_some() {
            end
        } else {
            Point2D::new(at.x + (at.x - end.x), at.y + (at.y - end.y))
        };
        let (handle, stored) = arm_end(sketch, own.handle, pos, next_id);
        changes.extend(stored);
        points.push(SplinePoint {
            handle: Some(handle),
            back: behind.or(ahead).map(|(at, end)| end.distance(at)),
            ..own
        });
    }
    Some((points, changes))
}

/// Changes deleting what held the length or the end of an arm that `changes` make shorter, so it can't pull the curve off its place.
pub(super) fn freed_arms(sketch: &Sketch, changes: &[SketchChange]) -> Vec<SketchChange> {
    let moved: Vec<Uuid> = changes
        .iter()
        .filter_map(|change| match change {
            SketchChange::MovePoint { id, .. } => sketch.arm_of(*id).map(|_| *id),
            _ => None,
        })
        .collect();
    if moved.is_empty() {
        return vec![];
    }
    let mut after = sketch.clone();
    for change in changes {
        after.apply_change(change.clone());
    }
    after
        .constraints
        .iter()
        .filter(|(id, held)| {
            !after.is_driven(*id)
                && held.refs().iter().any(|r| moved.contains(r))
                && !is_met(&after, *id)
        })
        .map(|(id, _)| SketchChange::DeleteConstraint { id: *id })
        .collect()
}

/// Changes deleting the dimensions on the other side of the arms that `through` stores shorter. They come before it is stored, since a dimension would give the arm its length back at once.
pub(super) fn freed_sides(sketch: &Sketch, through: &[SplinePoint]) -> Vec<SketchChange> {
    /// Less than any dimension tells apart, and more than cutting a curve leaves.
    const NEAR: f64 = 1e-7;
    let back = |arm: Uuid| through.iter().find(|p| p.handle == Some(arm))?.back;
    sketch
        .constraints
        .iter()
        .filter(|(id, c)| match *c {
            SketchConstraint::ArmLength { arm, value } => {
                !sketch.is_driven(*id) && back(arm).is_some_and(|b| (b - value).abs() > NEAR)
            }
            _ => false,
        })
        .map(|(id, _)| SketchChange::DeleteConstraint { id: *id })
        .collect()
}

/// Changes running spline `id` straight on from its end at `endpoint` to `target`, which lies ahead of it. The rest of the curve stays.
///
/// The old end stays a point of the curve, with an arm a third of the way to the new one.
pub(super) fn run_on_changes(
    sketch: &Sketch,
    id: Uuid,
    endpoint: Uuid,
    target: Point2D,
    mut next_id: impl FnMut() -> Uuid,
) -> Option<Vec<SketchChange>> {
    let chain = Chain::of_spline(sketch, id)?;
    let through = sketch.spline_points(id)?;
    let ahead = through.last()?.point == endpoint;
    let own = if ahead {
        through.last()?
    } else {
        through.first()?
    };
    let at = sketch.point_position(own.point)?;
    let third = at.distance(target) / 3.0;
    let (pos, back) = if ahead {
        let onward = |at: f64, to: f64| math::mul_add(to - at, 1.0 / 3.0, at);
        let pos = Point2D::new(onward(at.x, target.x), onward(at.y, target.y));
        (pos, chain.pieces().last()?.control[2].distance(at))
    } else {
        (chain.pieces().first()?.control[1], third)
    };
    let point = next_id();
    let mut changes = vec![
        SketchChange::AddPoint {
            id: point,
            point: SketchPoint {
                pos: target,
                fixed: false,
            },
        },
        SketchChange::AddSplinePoint {
            entity: id,
            between: if ahead {
                [Some(own.point), None]
            } else {
                [None, Some(own.point)]
            },
            point: SplinePoint::new(point),
        },
    ];
    let (handle, stored) = arm_end(sketch, own.handle, pos, &mut next_id);
    changes.extend(stored);
    changes.push(SketchChange::SetSplineHandle {
        entity: id,
        point: own.point,
        handle: Some(handle),
        back: Some(back),
    });
    changes.extend(freed_arms(sketch, &changes));
    Some(changes)
}

/// Changes adding a point to spline `id` where it runs at `param`.
///
/// Between two used arms the curve stays where it is, unless a dimension holds the length of one of them. Elsewhere it shifts a little between its points, as it now bends evenly across one more. `None` where a point is already.
#[must_use]
pub fn add_point_changes(
    sketch: &Sketch,
    id: Uuid,
    param: f64,
    mut next_id: impl FnMut() -> Uuid,
) -> Option<Vec<SketchChange>> {
    let chain = Chain::of_spline(sketch, id)?;
    let through = sketch.spline_points(id)?;
    let (before, after) = chain.gap_at(param);
    let (first, second) = chain.cut_at(param)?;
    let [from, .., at] = first.control;
    let [_, .., to] = second.control;
    let (point, own) = (next_id(), next_id());
    let new_point = |id: Uuid, pos: Point2D| SketchChange::AddPoint {
        id,
        point: SketchPoint { pos, fixed: false },
    };
    let arm = |place: usize, handle: Uuid, back: f64| SketchChange::SetSplineHandle {
        entity: id,
        point: through[place].point,
        handle: Some(handle),
        back: Some(back),
    };
    let mut changes = vec![new_point(point, at)];
    let used = [before, after].map(|place| sketch.used_arm(id, place));
    let mut added = SplinePoint::new(point);
    if let [Some(_), Some(_)] = used {
        changes.push(new_point(own, second.control[1]));
        added.handle = Some(own);
        added.back = Some(first.control[2].distance(at));
    }
    changes.push(SketchChange::AddSplinePoint {
        entity: id,
        between: [Some(through[before].point), Some(through[after].point)],
        point: added,
    });
    // A used arm beside the new point keeps its part of the side it had, else the shorter piece would overshoot.
    if let Some(handle) = used[0] {
        if usable_length(through[before].back).is_none() && !chain.is_free_end(before) {
            let (_, behind) = chain.arms(before)?;
            changes.push(arm(before, handle, behind.distance(from)));
        }
        changes.push(SketchChange::MovePoint {
            id: handle,
            pos: first.control[1],
        });
    }
    if let Some(handle) = used[1] {
        let behind = second.control[2];
        changes.push(if chain.is_free_end(after) {
            SketchChange::MovePoint {
                id: handle,
                pos: Point2D::new(to.x - (behind.x - to.x), to.y - (behind.y - to.y)),
            }
        } else {
            arm(after, handle, behind.distance(to))
        });
    }
    Some(changes)
}

/// Changes taking `point` out of spline `id`, deleting it where nothing else uses it.
#[must_use]
pub fn remove_point_changes(sketch: &Sketch, id: Uuid, point: Uuid) -> Vec<SketchChange> {
    let whole = sketch.spline_points(id).is_some_and(|p| p.len() <= 2);
    let own: Vec<Uuid> = match sketch.spline_points(id) {
        Some(through) if whole => through.iter().map(|p| p.point).collect(),
        _ => vec![point],
    };
    let mut changes = vec![SketchChange::RemoveSplinePoint { entity: id, point }];
    let mut after = sketch.clone();
    after.apply_change(changes[0].clone());
    let used: HashSet<Uuid> = after
        .entities
        .iter()
        .flat_map(|(_, e)| e.points())
        .chain(after.patterns.iter().flat_map(|(_, p)| p.kind.references()))
        .collect();
    changes.extend(
        own.into_iter()
            .filter(|p| !used.contains(p))
            .map(|id| SketchChange::DeletePoint { id }),
    );
    changes
}

/// Where the stored end of the arm at place `index` of spline `id` goes when a drag puts one of its ends at `to`, the one toward the next point when `ahead`, and how long the other side is then.
///
/// The arm turns as a whole, and the side that isn't pulled keeps its length. The other side has none of its own at a free end of the curve, where both are as long.
#[must_use]
pub fn pulled_arm(
    sketch: &Sketch,
    id: Uuid,
    index: usize,
    ahead: bool,
    to: Point2D,
) -> Option<(Point2D, Option<f64>)> {
    let chain = Chain::of_spline(sketch, id)?;
    let own = sketch.spline_points(id)?.get(index)?;
    let at = sketch.point_position(own.point)?;
    let (next, before) = chain.arms(index)?;
    let free = chain.is_free_end(index);
    let kept = (!free).then(|| usable_length(own.back).unwrap_or_else(|| before.distance(at)));
    if ahead {
        return Some((to, kept));
    }
    let pulled = to.distance(at);
    // On its own point an end tells no direction, so the arm stays as it is.
    let Some(pulled) = usable_length(Some(pulled)) else {
        return Some((next, kept));
    };
    let share = if free {
        1.0
    } else {
        next.distance(at) / pulled
    };
    let across = |at: f64, to: f64| math::mul_add(to - at, -share, at);
    let end = Point2D::new(across(at.x, to.x), across(at.y, to.y));
    Some((end, (!free).then_some(pulled)))
}

/// Changes giving the point at place `index` of spline `id` an arm whose end toward the next point lies at `at`, moving the one it has.
#[must_use]
pub fn arm_changes(
    sketch: &Sketch,
    id: Uuid,
    index: usize,
    at: Point2D,
    mut next_id: impl FnMut() -> Uuid,
) -> Option<(Uuid, Vec<SketchChange>)> {
    let own = *sketch.spline_points(id)?.get(index)?;
    let (_, back) = pulled_arm(sketch, id, index, true, at)?;
    if let Some(handle) = own.handle {
        let mut changes = vec![SketchChange::MovePoint {
            id: handle,
            pos: at,
        }];
        if own.back != back {
            changes.push(SketchChange::SetSplineHandle {
                entity: id,
                point: own.point,
                handle: Some(handle),
                back,
            });
        }
        return Some((handle, changes));
    }
    let handle = next_id();
    Some((
        handle,
        vec![
            SketchChange::AddPoint {
                id: handle,
                point: SketchPoint {
                    pos: at,
                    fixed: false,
                },
            },
            SketchChange::SetSplineHandle {
                entity: id,
                point: own.point,
                handle: Some(handle),
                back,
            },
        ],
    ))
}

/// `constraint` with the Tangent between two whole curves it stands for, a Parallel or Tangent of a spline's end arm, named by those curves.
#[must_use]
pub fn named_by_curves(sketch: &Sketch, constraint: &SketchConstraint) -> SketchConstraint {
    let (SketchConstraint::Parallel { a, b } | SketchConstraint::Tangent { a, b, .. }) =
        *constraint
    else {
        return constraint.clone();
    };
    // The curve an id stands for and the ends it can meet another curve at.
    let curve = |id: Uuid| match sketch.arm_of(id) {
        Some(arm) => {
            let point = sketch.spline_points(arm.spline)?.get(arm.index)?.point;
            let ends = sketch.end_points(arm.spline)?;
            ends.contains(&point).then(|| (arm.spline, vec![point]))
        }
        None => Some((id, sketch.end_points(id)?.to_vec())),
    };
    if sketch.arm_of(a).or_else(|| sketch.arm_of(b)).is_none() {
        return constraint.clone();
    }
    let met = curve(a).zip(curve(b)).filter(|((a, ours), (b, theirs))| {
        a != b
            && ours
                .iter()
                .any(|p| theirs.iter().any(|q| sketch.joined_points(*p, *q)))
    });
    met.map_or_else(
        || constraint.clone(),
        |((a, _), (b, _))| SketchConstraint::Tangent {
            a,
            b,
            internal: false,
        },
    )
}

/// The Tangents of `constraints` between whole curves with a spline among them as they are held: the changes storing the arms, and every constraint in its saved form.
#[must_use]
pub fn held_by_arms(
    sketch: &Sketch,
    constraints: Vec<SketchConstraint>,
) -> (Vec<SketchChange>, Vec<SketchConstraint>) {
    let mut arms = Vec::new();
    let held = constraints
        .into_iter()
        .map(|constraint| {
            let SketchConstraint::Tangent { a, b, .. } = constraint else {
                return constraint;
            };
            match tangent_changes(sketch, a, b, Uuid::new_v4) {
                Some((changes, held)) => {
                    arms.extend(changes);
                    held
                }
                None => constraint,
            }
        })
        .collect();
    (arms, held)
}

/// How a Tangent between two curves, at least one of them a spline, is held: the changes that give each spline an arm there, and the constraint.
///
/// `None` when they share no end.
#[must_use]
pub fn tangent_changes(
    sketch: &Sketch,
    a: Uuid,
    b: Uuid,
    mut next_id: impl FnMut() -> Uuid,
) -> Option<(Vec<SketchChange>, SketchConstraint)> {
    let (spline, other) = if sketch.spline_points(a).is_some() {
        (a, b)
    } else {
        (b, a)
    };
    sketch.spline_points(spline)?;
    let theirs = sketch.open_ends(other)?;
    let mut first = None;
    // Two curves that close a loop share both ends, so the next Tangent goes to the one not held yet.
    for own in sketch.open_ends(spline)? {
        for met in theirs {
            if !sketch.joined_points(met.0, own.0) {
                continue;
            }
            let Some(held) = tangent_at(sketch, [spline, other], [own, met], &mut next_id) else {
                continue;
            };
            if !sketch.has_equivalent(&held.1) {
                return Some(held);
            }
            first = first.or(Some(held));
        }
    }
    first
}

/// The Tangent of a spline and another curve where their ends `own` and `met`, each with the direction out of its curve, are joined.
fn tangent_at(
    sketch: &Sketch,
    [spline, other]: [Uuid; 2],
    [own, met]: [(Uuid, (f64, f64)); 2],
    mut next_id: impl FnMut() -> Uuid,
) -> Option<(Vec<SketchChange>, SketchConstraint)> {
    let through = sketch.spline_points(spline)?;
    let index = through.iter().position(|p| p.point == own.0)?;
    let mut changes = Vec::new();
    // The spline goes on the way the other curve comes in.
    let (at, out) = (sketch.point_position(own.0)?, met.1);
    let (forward, _) = sketch.arm_ends(spline, index)?;
    let reach = forward.distance(at);
    let fixed = sketch.is_fixed_spline(spline);
    // An arm points toward the next point, so at the last one it leaves the curve.
    let sign = if index == 0 { 1.0 } else { -1.0 };
    let (handle, arm) = arm_changes(
        sketch,
        spline,
        index,
        // A fixed spline stays, so the other curve turns to it.
        if fixed {
            forward
        } else {
            Point2D::new(
                math::mul_add(out.0 * reach, sign, at.x),
                math::mul_add(out.1 * reach, sign, at.y),
            )
        },
        &mut next_id,
    )?;
    changes.extend(arm);
    if sketch.spline_points(other).is_some() {
        let other_index = sketch
            .spline_points(other)?
            .iter()
            .position(|p| p.point == met.0)?;
        let (as_it_is, _) = sketch.arm_ends(other, other_index)?;
        let (other_handle, arm) = arm_changes(sketch, other, other_index, as_it_is, &mut next_id)?;
        changes.extend(arm);
        return Some((
            changes,
            SketchConstraint::Parallel {
                a: handle,
                b: other_handle,
            },
        ));
    }
    let constraint = match sketch.entity(other)? {
        SketchEntity::Line { .. } => SketchConstraint::Parallel {
            a: other,
            b: handle,
        },
        SketchEntity::Arc { .. } => SketchConstraint::Tangent {
            a: handle,
            b: other,
            internal: false,
        },
        _ => return None,
    };
    Some((changes, constraint))
}
