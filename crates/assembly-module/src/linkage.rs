//! The loops joints close in a built assembly, and dragging a part through them.

#![allow(
    clippy::suboptimal_flops,
    reason = "`mul_add` rounds once or twice depending on the platform"
)]

use crate::build::{AppliedJoint, BuiltAssembly};
use crate::joint::{JointAxis, JointKind, Limits};
use crate::mechanism::{Ball, Closing, Link, Mechanism, Memory, On, Pull, Unknown};
use crate::number::{axis_index, Number};
use crate::swing::{BallTurn, Swing, MOST_TILT};
use nalgebra::{Isometry3, Point3, Quaternion, Translation3, UnitQuaternion, Vector3};
use sketch_solver::math;
use std::collections::HashMap;
use std::f64::consts::TAU;
use uuid::Uuid;

/// The largest difference, in degrees and millimeters, at which a joint still stands at its stored value.
const STORED: f64 = 1e-6;
/// The largest difference, in radians and millimeters, at which a drag counts as back at its start.
const SETTLED: f64 = 1e-7;

/// The angle between two turns, in radians.
fn off(a: &UnitQuaternion<f64>, b: &UnitQuaternion<f64>) -> f64 {
    let q = *(a.inverse() * b).quaternion();
    2.0 * math::atan2(math::hypot(math::hypot(q.i, q.j), q.k), q.w.abs())
}

/// `values` of the numbers of [`Number::JOINT`] with those of a Ball joint at `turn`.
const fn with_turn(values: [f64; 6], turn: BallTurn) -> [f64; 6] {
    let [offset, _, first, second, _, _] = values;
    let Swing {
        tilt_deg,
        direction_deg,
    } = turn.swing;
    [
        offset,
        turn.angle_deg,
        first,
        second,
        tilt_deg,
        direction_deg,
    ]
}

/// Parts that move as one: those fixed to a grounded part as `None`, others named by the part that places them.
type Body = Option<Uuid>;

/// The parts of a built assembly merged into bodies, with the loops the joints between them close.
pub(crate) struct Bodies<'a> {
    built: &'a BuiltAssembly,
    poses: HashMap<Uuid, Isometry3<f64>>,
    /// Per part, the applied joint that places it.
    placed_by: HashMap<Uuid, usize>,
    /// The body of each part.
    merged: HashMap<Uuid, Body>,
    pub loops: Vec<Loop>,
}

/// Loops that share joints, as indices of applied joints.
#[derive(Debug, Clone, Default)]
pub(crate) struct Loop {
    /// The joints that place a body, those nearer to the root first.
    links: Vec<usize>,
    closings: Vec<usize>,
}

impl Loop {
    pub fn places(&self, joint: usize) -> bool {
        self.links.contains(&joint)
    }
}

/// Where a joint stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointValue {
    pub joint: Uuid,
    pub angle_deg: f64,
    /// Shift along the joint axis in millimeters.
    pub offset: f64,
    /// Shifts along [`JointAxis::across`](crate::joint::JointAxis::across) in millimeters.
    pub across: [f64; 2],
    /// The tilt of a Ball joint.
    pub swing: Swing,
}

impl JointValue {
    /// `joint` at `values` of the numbers of [`Number::JOINT`].
    const fn of(joint: &AppliedJoint, values: [f64; 6]) -> Self {
        let [offset, angle_deg, first, second, tilt_deg, direction_deg] = values;
        Self {
            joint: joint.id,
            angle_deg,
            offset,
            across: [first, second],
            swing: Swing {
                tilt_deg,
                direction_deg,
            },
        }
    }

    pub(crate) const fn number(&mut self, number: Number) -> &mut f64 {
        match number {
            Number::Angle => &mut self.angle_deg,
            Number::Across(i) => &mut self.across[i],
            Number::Tilt => &mut self.swing.tilt_deg,
            Number::Direction => &mut self.swing.direction_deg,
            _ => &mut self.offset,
        }
    }
}

/// The numbers `joint` leaves free, each with its place in [`Number::JOINT`], the turn first.
fn free_numbers(joint: &AppliedJoint) -> impl Iterator<Item = (usize, Number)> + '_ {
    [1, 0, 2, 3, 4, 5]
        .into_iter()
        .map(|index| (index, Number::JOINT[index]))
        .filter(|(_, number)| joint.kind().leaves(*number))
}

/// A joint the build left beyond a limit, until a drag brings it back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beyond {
    pub joint: Uuid,
    /// The number beyond the limit.
    pub number: Number,
    /// Whether it is above its maximum, else below its minimum.
    pub above: bool,
    /// The limit as stored.
    pub limit: f64,
}

/// The half turn about X, which reverses Z.
const fn reversed() -> UnitQuaternion<f64> {
    UnitQuaternion::new_unchecked(Quaternion::new(0.0, 1.0, 0.0, 0.0))
}

/// What holds the joint's parts: its first part is `second * before * motion about Z * after`.
fn sides(joint: &AppliedJoint) -> [Isometry3<f64>; 2] {
    let constraint = &joint.constraint;
    let along = constraint.axis * Vector3::z() * joint.offset;
    let across = if joint.kind().slides_across() {
        Vector3::zeros()
    } else {
        constraint.rest.translation.vector - along
    };
    let slid = if joint.kind().slides() {
        0.0
    } else {
        joint.offset
    };
    let turned = if joint.kind().turns() {
        UnitQuaternion::identity()
    } else {
        constraint.axis.inverse() * constraint.rest.rotation * constraint.axis
    };
    [
        constraint.frames[1]
            * Translation3::from(across)
            * constraint.axis
            * Isometry3::from_parts(Translation3::new(0.0, 0.0, slid), turned),
        constraint.axis.inverse() * constraint.facing * constraint.frames[0].inverse(),
    ]
}

/// The [`sides`] of each move about or along one line that take the joint's second part to its
/// first, with the numbers each sets: one move, but for a Planar joint its two slides and its turn.
/// That of a Ball joint turns every way, its three numbers standing for the three ways.
fn moves(joint: &AppliedJoint) -> Vec<([Isometry3<f64>; 2], Vec<usize>)> {
    let [before, after] = sides(joint);
    if !joint.kind().slides_across() {
        let numbers = free_numbers(joint).map(|(index, _)| index).collect();
        return vec![([before, after], numbers)];
    }
    let axis = joint.constraint.axis;
    let [first, second] = joint.along.across().map(JointAxis::from_z);
    let turned = |turn| Isometry3::from_parts(Translation3::identity(), turn);
    vec![
        (
            [before * axis.inverse() * first, turned(first.inverse())],
            vec![2],
        ),
        ([turned(second), turned(second.inverse())], vec![3]),
        ([turned(axis), after], vec![1]),
    ]
}

/// How far the first part of `joint` is moved along and about its axis from where it is at 0,
/// with its parts at `poses`.
fn motion(joint: &AppliedJoint, [first, second]: [Isometry3<f64>; 2]) -> Isometry3<f64> {
    let [before, after] = sides(joint);
    (second * before).inverse() * first * after.inverse()
}

/// Where the Ball `joint` stands with its parts at `poses`, as stored where only rounding tells
/// them apart.
fn turned(joint: &AppliedJoint, poses: [Isometry3<f64>; 2]) -> BallTurn {
    let stored = joint.ball_turn();
    let turned = motion(joint, poses).rotation;
    if off(&turned, &stored.rotation()) <= SETTLED {
        stored
    } else {
        BallTurn::near(&turned, &stored)
    }
}

/// Where the numbers of [`Number::JOINT`] stand at `joint` with its parts at `poses`, in
/// millimeters and radians, whole turns as stored, but for a Ball joint, see [`turned`].
fn measured(joint: &AppliedJoint, poses: [Isometry3<f64>; 2]) -> [f64; 6] {
    let motion = motion(joint, poses);
    let turn = 2.0 * math::atan2(motion.rotation.k, motion.rotation.w);
    let stored = joint.angle_deg.to_radians();
    let turns = ((turn - stored) / TAU).round();
    let shift = joint.constraint.axis * motion.translation.vector;
    let [first, second] = joint.along.across().map(|axis| shift[axis_index(axis)]);
    [
        motion.translation.z,
        turn - turns * TAU,
        first,
        second,
        0.0,
        0.0,
    ]
}

/// Where the numbers of [`Number::JOINT`] stand at `joint` with its parts at `poses`, in degrees
/// and millimeters, those it does not leave free as stored.
fn values(joint: &AppliedJoint, poses: [Isometry3<f64>; 2]) -> [f64; 6] {
    if joint.kind().swings() {
        return with_turn(joint.stored(), turned(joint, poses));
    }
    let measured = measured(joint, poses);
    let mut values = joint.stored();
    for (index, number) in free_numbers(joint) {
        values[index] = if number == Number::Angle {
            measured[index].to_degrees()
        } else {
            measured[index]
        };
    }
    values
}

/// Where `joint` stands with its parts at `poses`.
pub(crate) fn standing(joint: &AppliedJoint, poses: [Isometry3<f64>; 2]) -> JointValue {
    JointValue::of(joint, values(joint, poses))
}

impl<'a> Bodies<'a> {
    pub fn of(built: &'a BuiltAssembly) -> Self {
        let occurrences = &built.model.occurrences;
        let placed_by = built
            .joint_moves
            .iter()
            .enumerate()
            .filter_map(|(index, (_, moved))| Some(((*moved)?, index)))
            .collect();
        let mut bodies = Self {
            built,
            poses: occurrences.iter().map(|o| (o.id, o.placement)).collect(),
            placed_by,
            merged: HashMap::new(),
            loops: Vec::new(),
        };
        for occurrence in occurrences.iter().filter(|o| o.grounded) {
            bodies.merged.insert(occurrence.id, None);
        }
        for occurrence in occurrences {
            bodies.merge(occurrence.id);
        }
        for (index, joint) in built.applied.iter().enumerate() {
            if built.joint_moves[index].1.is_none() {
                bodies.close(index, joint);
            }
        }
        bodies
    }

    /// Finds the body of `part` and of the parts Rigid joints hang it on.
    fn merge(&mut self, part: Uuid) {
        let mut chain = Vec::new();
        let mut at = part;
        let body = loop {
            if let Some(body) = self.merged.get(&at) {
                break *body;
            }
            chain.push(at);
            match self.placed_by.get(&at).map(|i| &self.built.applied[*i]) {
                Some(joint) if joint.kind() == JointKind::Rigid => at = joint.other(at),
                _ => break Some(at),
            }
        };
        for part in chain {
            self.merged.insert(part, body);
        }
    }

    /// The body of `part`, `None` when it is fixed to a grounded part.
    pub fn body(&self, part: Uuid) -> Body {
        self.merged.get(&part).copied().flatten()
    }

    /// The applied joint that places the body of `part`.
    pub fn placed_by(&self, part: Uuid) -> Option<usize> {
        self.placed_by.get(&self.body(part)?).copied()
    }

    /// The body `joint` hangs the body it places on.
    fn parent(&self, joint: usize) -> Body {
        let placed = self.built.joint_moves[joint]
            .1
            .expect("only joints that place a part hang it on another");
        self.body(self.built.applied[joint].other(placed))
    }

    /// The joints from `body` to its group's root, the nearest first.
    fn chain(&self, mut body: Body) -> Vec<usize> {
        let mut chain = Vec::new();
        while let Some(joint) = body.and_then(|part| self.placed_by.get(&part)) {
            chain.push(*joint);
            body = self.parent(*joint);
        }
        chain
    }

    /// Adds the loop the applied `joint` closes, joined with the loops it shares a joint with.
    fn close(&mut self, index: usize, joint: &AppliedJoint) {
        let [first, second] = joint.parts().map(|part| self.body(part));
        if first == second {
            return;
        }
        let [first, second] = [self.chain(first), self.chain(second)];
        let links: Vec<usize> = (first.iter().filter(|j| !second.contains(j)))
            .chain(second.iter().filter(|j| !first.contains(j)))
            .copied()
            .collect();
        let mut joined = Loop {
            links,
            closings: vec![index],
        };
        let (shared, apart): (Vec<_>, Vec<_>) = std::mem::take(&mut self.loops)
            .into_iter()
            .partition(|l| l.links.iter().any(|j| joined.links.contains(j)));
        for other in shared {
            joined.links.extend(other.links);
            joined.closings.extend(other.closings);
        }
        joined
            .links
            .sort_by_key(|j| (self.chain(self.parent(*j)).len(), *j));
        joined.links.dedup();
        joined.closings.sort_unstable();
        self.loops = apart;
        self.loops.push(joined);
    }

    fn pose(&self, part: Uuid) -> Isometry3<f64> {
        self.poses[&part]
    }

    fn poses(&self, joint: &AppliedJoint) -> [Isometry3<f64>; 2] {
        joint.parts().map(|part| self.pose(part))
    }

    /// Whether the built parts leave `joint` at its stored angle and offset.
    pub fn stands_as_stored(&self, joint: &AppliedJoint) -> bool {
        if joint.kind().swings() {
            let turned = motion(joint, self.poses(joint)).rotation;
            return off(&turned, &joint.ball_turn().rotation()) < STORED.to_radians();
        }
        let mut values = self.values(joint).into_iter().zip(joint.stored());
        values.all(|(at, stored)| (at - stored).abs() < STORED)
    }

    /// See [`values`].
    fn values(&self, joint: &AppliedJoint) -> [f64; 6] {
        values(joint, self.poses(joint))
    }

    fn value(&self, joint: &AppliedJoint) -> JointValue {
        standing(joint, self.poses(joint))
    }

    /// The joints a drag of the body the applied joint `own` places moves, `None` when that joint
    /// alone moves it from its stored value: the loops it is part of, or itself where loops
    /// beside it pushed it off that value.
    pub fn drag(&self, own: usize) -> Option<Loop> {
        if let Some(of) = self.loops.iter().find(|l| l.places(own)) {
            return Some(of.clone());
        }
        (!self.stands_as_stored(&self.built.applied[own])).then(|| Loop {
            links: vec![own],
            closings: Vec::new(),
        })
    }

    /// The joints of `group` but those of `of` that don't stand at their stored values.
    fn beside<'s>(&'s self, of: &'s Loop, group: Uuid) -> impl Iterator<Item = usize> + 's {
        (0..self.built.applied.len()).filter(move |index| {
            let joint = &self.built.applied[*index];
            !of.links.contains(index)
                && !of.closings.contains(index)
                && self.built.group_of(joint.parts()[0]) == group
                && !self.stands_as_stored(joint)
        })
    }

    /// Whether storing where the joints beside the applied joint `own` stand leaves their parts there.
    pub fn storable(&self, own: usize, group: Uuid) -> bool {
        let of = Loop {
            links: vec![own],
            closings: Vec::new(),
        };
        let all = self.beside(&of, group).all(|index| {
            let joint = &self.built.applied[index];
            let at = self.values(joint);
            let kept = |limits: Limits, value: f64| (limits.clamp(value) - value).abs() < STORED;
            self.closes(index)
                || (!joint.bound.contains(&true)
                    && free_numbers(joint).all(|(i, _)| kept(joint.limits()[i], at[i])))
        });
        all
    }

    /// Whether the applied joint `index` closes a loop, where its angle and offset place nothing.
    fn closes(&self, index: usize) -> bool {
        self.built.joint_moves[index].1.is_none()
    }

    /// The loops as a mechanism with where its joints stand, for a drag that pulls the body the
    /// applied joint `own` places. Joints bound to an expression keep their value, but `own`,
    /// those the loops already pushed off it and those that close a loop.
    fn mechanism(&self, of: &Loop, own: usize) -> LoopMechanism {
        let root = of.links.first().and_then(|j| self.parent(*j));
        let mut index = HashMap::from([(root, 0)]);
        // A part's place in the frame of its body, that of the root being the world's.
        let within = |part: Uuid| match self.body(part) {
            body if body == root => self.pose(part),
            Some(body) => self.pose(body).inverse() * self.pose(part),
            None => self.pose(part),
        };
        let mut links = Vec::new();
        let mut on = Vec::new();
        for joint in &of.links {
            let applied = &self.built.applied[*joint];
            let placed = self.built.joint_moves[*joint]
                .1
                .expect("the links of a loop are the joints that place a part");
            let [_, second] = applied.parts();
            let mut moves = moves(applied);
            if placed == second {
                moves.reverse();
            }
            let mut from = within(applied.other(placed));
            for ([before, after], _) in &mut moves {
                *before *= self.stood(applied);
                [*before, *after] = if placed == second {
                    [
                        from * after.inverse() * reversed(),
                        reversed() * before.inverse(),
                    ]
                } else {
                    [from * *before, *after]
                };
                from = Isometry3::identity();
            }
            let last = moves.len() - 1;
            moves[last].0[1] *= within(placed).inverse();
            let mut parent = index[&self.parent(*joint)];
            for ([before, after], numbers) in moves {
                on.extend(
                    numbers
                        .into_iter()
                        .map(|n| (*joint, n, On::Link(links.len()))),
                );
                links.push(Link {
                    parent,
                    before,
                    after,
                });
                parent = links.len();
            }
            index.insert(Some(placed), parent);
        }
        let mut closings = Vec::new();
        for joint in &of.closings {
            let applied = &self.built.applied[*joint];
            let [first, second] = applied.parts();
            let mut body = index[&self.body(second)];
            let mut from = within(second);
            let mut moves = moves(applied);
            let ([before, after], numbers) = moves.pop().expect("a joint has a move");
            let before = before * self.stood(applied);
            // The slides of a Planar joint hang bodies without a part on the second one.
            for ([before, after], numbers) in moves {
                on.extend(
                    numbers
                        .into_iter()
                        .map(|n| (*joint, n, On::Link(links.len()))),
                );
                links.push(Link {
                    parent: body,
                    before: from * before,
                    after,
                });
                body = links.len();
                from = Isometry3::identity();
            }
            on.extend(
                numbers
                    .into_iter()
                    .map(|n| (*joint, n, On::Closing(closings.len()))),
            );
            closings.push(Closing {
                bodies: [index[&self.body(first)], body],
                frames: [within(first) * after.inverse(), from * before],
            });
        }
        let balls = self.balls(&on);
        let (unknowns, values, moving) = self.unknowns(of, own, on);
        LoopMechanism {
            size: self.size(of),
            links,
            closings,
            unknowns,
            values,
            moving,
            balls,
            bodies: index,
        }
    }

    /// The turn the Ball joint `applied` has already, which its unknowns go on from.
    fn stood(&self, applied: &AppliedJoint) -> Isometry3<f64> {
        let turned = if applied.kind().swings() {
            turned(applied, self.poses(applied)).rotation()
        } else {
            UnitQuaternion::identity()
        };
        Isometry3::from_parts(Translation3::identity(), turned)
    }

    /// The Ball joints whose numbers are `on` the links and closings of a loop.
    fn balls(&self, on: &[(usize, usize, On)]) -> Vec<(Ball, MovingBall)> {
        let mut balls = Vec::new();
        for (unknown, (joint, number, on)) in on.iter().enumerate() {
            let applied = &self.built.applied[*joint];
            if !applied.kind().swings() || Number::JOINT[*number] != Number::Angle {
                continue;
            }
            let start = turned(applied, self.poses(applied));
            let [_, second] = applied.parts();
            let moved = self.built.joint_moves[*joint].1;
            let [_, angle, .., tilt, _] = applied.limits();
            let ball = Ball {
                unknowns: [unknown, unknown + 1, unknown + 2],
                start: start.rotation(),
                reversed: matches!(on, On::Link(_)) && moved == Some(second),
                most_tilt: tilt.max.unwrap_or(MOST_TILT).to_radians(),
                angles: [
                    angle.min.unwrap_or(f64::NEG_INFINITY).to_radians(),
                    angle.max.unwrap_or(f64::INFINITY).to_radians(),
                ],
                angle: start.angle_deg.to_radians(),
            };
            let [_, angle_bound, .., tilt_bound, direction_bound] = applied.bound;
            let places = moved.is_some();
            let moving = MovingBall {
                joint: *joint,
                start,
                shown: start,
                angle,
                tilt,
                places,
                kept: [angle_bound, tilt_bound, direction_bound].map(|bound| bound && !places),
            };
            balls.push((ball, moving));
        }
        balls
    }

    /// What the numbers `on` the links and closings of `of` can do, where they stand and what they
    /// store: each by its applied joint and its place in [`Number::JOINT`].
    fn unknowns(
        &self,
        of: &Loop,
        own: usize,
        on: Vec<(usize, usize, On)>,
    ) -> (Vec<Unknown>, Vec<f64>, Vec<Moving>) {
        let mut unknowns = Vec::new();
        let mut values = Vec::new();
        let mut moving = Vec::new();
        for (joint, number, on) in on {
            let applied = &self.built.applied[joint];
            let places = !self.closes(joint);
            let bound = applied.bound[number];
            if applied.kind().swings() {
                let bound = applied.bound.contains(&true);
                unknowns.push(Unknown {
                    on,
                    turns: true,
                    range: [f64::NEG_INFINITY, f64::INFINITY],
                    held: bound && places && joint != own && self.stands_as_stored(applied),
                });
                values.push(0.0);
                moving.push(Moving::roll(joint));
                continue;
            }
            let value = Moving {
                places,
                kept: bound && !places,
                ..Moving::new(joint, applied, number)
            };
            let at = value.settled(measured(applied, self.poses(applied))[number]);
            let [low, high] = value.range();
            // Alone, a Planar joint turns by its handle only.
            let slid = value.turns()
                && applied.kind().slides_across()
                && of.links.len() == 1
                && of.closings.is_empty();
            unknowns.push(Unknown {
                on,
                turns: value.turns(),
                // A loop closed beyond a limit goes no farther.
                range: [low.min(at), high.max(at)],
                held: slid || (bound && places && joint != own && value.is_stored(at)),
            });
            values.push(at);
            moving.push(value);
        }
        (unknowns, values, moving)
    }

    /// The largest distance between two joints of the loops, or of the assembly without a loop,
    /// 1 where they all meet in one point.
    fn size(&self, of: &Loop) -> f64 {
        let joints: Vec<usize> = if of.closings.is_empty() {
            (0..self.built.applied.len()).collect()
        } else {
            of.links.iter().chain(&of.closings).copied().collect()
        };
        let at: Vec<Point3<f64>> = joints
            .into_iter()
            .map(|joint| {
                let joint = &self.built.applied[joint];
                let [first, _] = joint.parts();
                Point3::from(
                    (self.pose(first) * joint.constraint.frames[0])
                        .translation
                        .vector,
                )
            })
            .collect();
        let size = at
            .iter()
            .flat_map(|a| at.iter().map(move |b| (a - b).norm_squared()))
            .fold(0.0, f64::max)
            .sqrt();
        if size > SETTLED {
            size
        } else {
            1.0
        }
    }

    /// The bodies of the loops that can move while a drag pulls the one the applied joint `own` places.
    pub fn moving(&self, of: &Loop, own: usize) -> Vec<Uuid> {
        let loops = self.mechanism(of, own);
        let moving = loops.build().moving(&loops.values);
        loops
            .bodies
            .into_iter()
            .filter(|(_, index)| moving[*index])
            .filter_map(|(body, _)| body)
            .collect()
    }
}

struct LoopMechanism {
    size: f64,
    links: Vec<Link>,
    closings: Vec<Closing>,
    unknowns: Vec<Unknown>,
    /// Where each unknown stands.
    values: Vec<f64>,
    moving: Vec<Moving>,
    balls: Vec<(Ball, MovingBall)>,
    bodies: HashMap<Body, usize>,
}

impl LoopMechanism {
    fn build(&self) -> Mechanism {
        Mechanism::new(
            self.links.clone(),
            self.unknowns.clone(),
            self.closings.clone(),
            self.size,
        )
        .with_balls(self.balls.iter().map(|(ball, _)| ball.clone()).collect())
        .accepting(&self.values)
    }
}

/// A number of a joint that moves in a loop, in radians or millimeters and as stored.
#[derive(Debug, Clone)]
struct Moving {
    /// The applied joint.
    joint: usize,
    number: Number,
    stored: f64,
    limits: [f64; 2],
    /// Whether the build places a part by it.
    places: bool,
    /// Whether it keeps its stored value, an expression that places nothing.
    kept: bool,
    /// Where a drag snapped it last.
    snapped: Option<f64>,
    /// Whether it is one of the three ways a Ball joint turns, which [`MovingBall`] stores.
    roll: bool,
}

/// A Ball joint that moves in a loop.
#[derive(Debug, Clone)]
struct MovingBall {
    /// The applied joint.
    joint: usize,
    start: BallTurn,
    shown: BallTurn,
    angle: Limits,
    tilt: Limits,
    /// Whether the build places a part by it.
    places: bool,
    /// Whether its angle, tilt and direction keep their stored values, expressions that place nothing.
    kept: [bool; 3],
}

impl MovingBall {
    /// The limit `turn` is beyond, if any.
    fn beyond(&self, turn: &BallTurn) -> Option<(Number, bool, f64)> {
        let numbers = [
            (Number::Tilt, self.tilt, turn.swing.tilt_deg),
            (Number::Angle, self.angle, turn.angle_deg),
        ];
        numbers.into_iter().find_map(|(number, limits, at)| {
            let above = limits.max.filter(|max| at - max > STORED);
            let below = limits.min.filter(|min| min - at > STORED);
            above
                .map(|limit| (number, true, limit))
                .or_else(|| below.map(|limit| (number, false, limit)))
        })
    }
}

impl Moving {
    /// The number at `number` in [`Number::JOINT`].
    fn new(joint: usize, applied: &AppliedJoint, number: usize) -> Self {
        let limits = applied.limits()[number];
        Self {
            joint,
            number: Number::JOINT[number],
            stored: applied.stored()[number],
            limits: [
                limits.min.unwrap_or(f64::NEG_INFINITY),
                limits.max.unwrap_or(f64::INFINITY),
            ],
            places: true,
            kept: false,
            snapped: None,
            roll: false,
        }
    }

    /// One of the three ways the Ball `joint` turns.
    const fn roll(joint: usize) -> Self {
        Self {
            joint,
            number: Number::Angle,
            stored: 0.0,
            limits: [f64::NEG_INFINITY, f64::INFINITY],
            places: false,
            kept: true,
            snapped: None,
            roll: true,
        }
    }

    fn turns(&self) -> bool {
        self.number == Number::Angle
    }

    /// Whether `value` lies within the limits.
    fn holds(&self, value: f64) -> bool {
        let [low, high] = self.range();
        low <= value && value <= high
    }

    fn solved(&self, stored: f64) -> f64 {
        if self.turns() {
            stored.to_radians()
        } else {
            stored
        }
    }

    /// The value to store, exactly the stored one, a limit or the snapped one where `value` came from it.
    #[allow(clippy::float_cmp, reason = "a value that did not change is the same")]
    fn to_store(&self, value: f64) -> f64 {
        [self.stored, self.limits[0], self.limits[1]]
            .into_iter()
            .chain(self.snapped)
            .find(|known| self.solved(*known) == value)
            .unwrap_or_else(|| {
                if self.turns() {
                    value.to_degrees()
                } else {
                    value
                }
            })
    }

    fn range(&self) -> [f64; 2] {
        self.limits.map(|limit| self.solved(limit))
    }

    /// `value`, or the stored one where only rounding tells them apart.
    fn settled(&self, value: f64) -> f64 {
        let stored = self.solved(self.stored);
        if (value - stored).abs() <= SETTLED {
            stored
        } else {
            value
        }
    }

    #[allow(clippy::float_cmp, reason = "a value that did not change is the same")]
    fn is_stored(&self, value: f64) -> bool {
        value == self.solved(self.stored)
    }
}

/// A part dragged by a point on it, with every joint of its loops following.
#[derive(Debug, Clone)]
pub struct LinkageDrag {
    mechanism: Mechanism,
    moving: Vec<Moving>,
    balls: Vec<MovingBall>,
    joints: Vec<JointValue>,
    /// The applied joint that places the dragged part.
    own: usize,
    body: usize,
    /// The grabbed point in the frame of the dragged body.
    point: Point3<f64>,
    /// How far the grabbed point is from the axis of the part's own joint, in millimeters.
    radius: f64,
    start: Vec<f64>,
    /// Where the last pull left the joints, before snapping.
    pulled: Vec<f64>,
    shown: Vec<f64>,
    beyond: Option<Beyond>,
    memory: Memory,
    /// Joints of the group outside the loops that don't stand at their stored values, which the
    /// next build would return them to.
    beside: Vec<JointValue>,
    root: Option<(Uuid, Isometry3<f64>)>,
}

impl LinkageDrag {
    /// A drag of `instance` by the point `grab` of the built assembly, `None` when no loop holds it.
    #[must_use]
    pub fn new(built: &BuiltAssembly, instance: Uuid, grab: [f64; 3]) -> Option<Self> {
        let bodies = Bodies::of(built);
        let own = bodies.placed_by(instance)?;
        let of = bodies.drag(own)?;
        let loops = bodies.mechanism(&of, own);
        let mechanism = loops.build();
        let body = *loops.bodies.get(&bodies.body(instance))?;
        let grab = Point3::from(grab);
        let point = mechanism.poses(&loops.values)[body].inverse() * grab;
        let axis = built.applied[own].axis;
        let off = axis.inverse() * grab;
        let group = built.group_of(instance);
        let grounded = built.grounded(group);
        let beside = bodies
            .beside(&of, group)
            .map(|index| &built.applied[index])
            .filter(|joint| !joint.bound.contains(&true))
            .map(|joint| bodies.value(joint))
            .collect();
        Some(Self {
            mechanism,
            joints: built
                .applied
                .iter()
                .map(|joint| JointValue::of(joint, joint.stored()))
                .collect(),
            moving: loops.moving,
            balls: loops.balls.into_iter().map(|(_, moving)| moving).collect(),
            own,
            body,
            point,
            radius: off.xy().coords.norm(),
            start: loops.values.clone(),
            pulled: loops.values.clone(),
            shown: loops.values,
            beyond: None,
            memory: Memory::default(),
            beside,
            root: (!grounded).then(|| (group, bodies.pose(group))),
        })
    }

    /// Pulls the grabbed point toward the line from `eye` along `direction`, as near as the
    /// joints and their limits let it.
    pub fn pull(&mut self, eye: [f64; 3], direction: [f64; 3]) {
        let along = Vector3::from(direction);
        let pull = Pull {
            body: self.body,
            point: self.point,
            eye: Point3::from(eye),
            along: along / along.norm(),
        };
        self.pulled = self.mechanism.pull(&self.pulled, &pull, &mut self.memory);
        self.mechanism.count_turns(&self.pulled);
        // A joint the build had left beyond a limit stays within it once it is back.
        for (index, moving) in self.moving.iter().enumerate() {
            if moving.holds(self.pulled[index]) {
                self.mechanism.set_range(index, moving.range());
            }
        }
        self.show(self.pulled.clone());
    }

    /// Shows the joints at `values`, or where they started while one stands beyond a limit, since
    /// storing it there would put it at the limit and the parts elsewhere.
    fn show(&mut self, values: Vec<f64>) {
        let back = values
            .iter()
            .zip(&self.start)
            .all(|(value, start)| (value - start).abs() <= SETTLED);
        let beyond =
            (self.moving.iter().zip(&values)).position(|(m, at)| m.places && !m.holds(*at));
        self.beyond = beyond.map(|index| {
            let moving = &self.moving[index];
            let above = values[index] > moving.range()[1];
            Beyond {
                joint: self.joints[moving.joint].joint,
                number: moving.number,
                above,
                limit: moving.limits[usize::from(above)],
            }
        });
        let turns: Vec<BallTurn> = (self.mechanism.balls().iter().zip(&self.balls))
            .map(|(ball, moving)| {
                let last = BallTurn {
                    angle_deg: ball.angle.to_degrees(),
                    ..moving.shown
                };
                BallTurn::near(&ball.turn(&values), &last)
            })
            .collect();
        self.beyond = self.beyond.or_else(|| {
            let mut balls = self.balls.iter().zip(&turns).filter(|(b, _)| b.places);
            balls.find_map(|(ball, turn)| {
                let (number, above, limit) = ball.beyond(turn)?;
                Some(Beyond {
                    joint: self.joints[ball.joint].joint,
                    number,
                    above,
                    limit,
                })
            })
        });
        let stays = back || self.beyond.is_some();
        for (ball, turn) in self.balls.iter_mut().zip(turns) {
            ball.shown = if stays { ball.start } else { turn };
        }
        self.shown = if stays { self.start.clone() } else { values };
    }

    /// Moves the dragged part's own joint to `numbers`, the others with it, where the loops can
    /// follow. Numbers not given are left as the last pull put them, as is everything while a joint
    /// stands beyond a limit, which only a pull brings back.
    pub fn snap(&mut self, numbers: impl IntoIterator<Item = (Number, f64)>) {
        if self.beyond.is_some() {
            return;
        }
        let mut kept = Vec::new();
        let mut values = self.pulled.clone();
        for (number, to) in numbers {
            let own = self
                .moving
                .iter()
                .position(|m| m.joint == self.own && m.number == number && !m.roll);
            let Some(unknown) = own else {
                continue;
            };
            let [low, high] = self.mechanism.unknowns()[unknown].range;
            let moving = &mut self.moving[unknown];
            moving.snapped = Some(to);
            let to = moving.solved(to).max(low).min(high);
            if let Some(snapped) = self.mechanism.set(&values, unknown, to, &kept) {
                values = snapped;
                kept.push(unknown);
            }
        }
        self.show(values);
    }

    /// Where the applied joint `index` stands.
    fn value(&self, index: usize) -> JointValue {
        let mut value = self.joints[index];
        for (moving, at) in self.moving.iter().zip(&self.shown) {
            if moving.joint == index && !moving.kept {
                *value.number(moving.number) = moving.to_store(*at);
            }
        }
        for ball in self.balls.iter().filter(|ball| ball.joint == index) {
            let BallTurn { swing, angle_deg } = ball.shown;
            let numbers = [
                (Number::Angle, angle_deg),
                (Number::Tilt, swing.tilt_deg),
                (Number::Direction, swing.direction_deg),
            ];
            for ((number, at), kept) in numbers.into_iter().zip(ball.kept) {
                if !kept {
                    *value.number(number) = at;
                }
            }
        }
        value
    }

    /// Where the joint that places the dragged part stands.
    #[must_use]
    pub fn own(&self) -> JointValue {
        self.value(self.own)
    }

    /// The joint that keeps the parts where they are, since the last pull left it beyond a limit.
    #[must_use]
    pub const fn beyond(&self) -> Option<Beyond> {
        self.beyond
    }

    /// How far the grabbed point is from the axis of the part's own joint, in millimeters.
    #[must_use]
    pub const fn radius(&self) -> f64 {
        self.radius
    }

    #[allow(
        clippy::float_cmp,
        reason = "a drag back at its start gives the start itself"
    )]
    fn moved(&self) -> bool {
        self.shown != self.start
    }

    /// The joints whose angle or offset the drag changes, none while it is where it started.
    #[must_use]
    pub fn changed(&self) -> Vec<JointValue> {
        if !self.moved() {
            return Vec::new();
        }
        let mut changed: Vec<JointValue> = Vec::new();
        for moving in &self.moving {
            let value = self.value(moving.joint);
            if value != self.joints[moving.joint] && !changed.contains(&value) {
                changed.push(value);
            }
        }
        changed.extend(&self.beside);
        changed
    }

    /// The part the others hang on and where it stays, `None` while the drag is where it
    /// started and in a group with a grounded part.
    #[must_use]
    pub fn root(&self) -> Option<(Uuid, Isometry3<f64>)> {
        self.root.filter(|_| self.moved())
    }
}
