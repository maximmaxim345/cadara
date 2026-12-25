//! The loops joints close in a built assembly, and dragging a part through them.

#![allow(
    clippy::suboptimal_flops,
    reason = "`mul_add` rounds once or twice depending on the platform"
)]

use crate::build::{AppliedJoint, BuiltAssembly};
use crate::joint::{JointAxis, JointKind, Limits};
use crate::mechanism::{
    nearest_turn, within, Ball, Closing, Link, Mechanism, Memory, On, Pull, Tie, Unknown,
};
use crate::motion_link::LinkedMotion;
use crate::number::{axis_index, Number};
use crate::pattern::PlacedCopy;
use crate::swing::{BallTurn, Swing, MOST_TILT};
use modeling_module::occurrence::Occurrence;
use nalgebra::{Isometry3, Point3, Quaternion, Translation3, UnitQuaternion, Vector3};
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::collections::{BTreeSet, HashMap};
use std::f64::consts::TAU;
use uuid::Uuid;

/// The largest difference, in degrees and millimeters, at which a joint still stands at its stored value.
const STORED: f64 = 1e-6;
/// The most starts beside where its parts stand closing a loop tries.
const BESIDE: usize = 16;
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

/// The range of a value without limits.
const ANY: [f64; 2] = [f64::NEG_INFINITY, f64::INFINITY];
/// The place of [`Number::Angle`] in [`Number::JOINT`].
const ANGLE: usize = 1;

/// Parts that move as one: those fixed to a grounded part as `None`, others named by the part that places them.
type Body = Option<Uuid>;

/// A part the joints place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Stand {
    pub id: Uuid,
    pub placement: Isometry3<f64>,
    pub grounded: bool,
}

impl Stand {
    pub const fn of(part: &Occurrence) -> Self {
        Self {
            id: part.id,
            placement: part.placement,
            grounded: part.grounded,
        }
    }
}

/// A motion link that holds the built joints, or is to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AppliedLink {
    pub id: Uuid,
    pub name: String,
    pub motion: LinkedMotion,
}

/// Placed parts and the joints applied to them.
#[derive(Clone, Copy)]
pub(crate) struct Jointed<'a> {
    pub stands: &'a [Stand],
    pub applied: &'a [AppliedJoint],
    /// See [`BuiltAssembly::joint_moves`].
    pub moves: &'a [(Uuid, Option<Uuid>)],
    /// See [`BuiltAssembly::joined`].
    pub joined: &'a HashMap<Uuid, Uuid>,
    /// The motion links between the applied joints.
    pub links: &'a [AppliedLink],
    /// The parts that follow others, empty where all of them hold still.
    pub copies: &'a [PlacedCopy],
}

impl<'a> Jointed<'a> {
    pub fn stand(&self, part: Uuid) -> Option<&'a Stand> {
        self.stands.iter().find(|stand| stand.id == part)
    }

    /// The applied joint of each side of the motion link `link`, `None` where one is not applied.
    pub fn linked(&self, link: usize) -> Option<[usize; 2]> {
        let sides = self.links[link].motion.both()?;
        let of = |joint: Uuid| self.applied.iter().position(|applied| applied.id == joint);
        Some([of(sides[0].joint)?, of(sides[1].joint)?])
    }

    /// `groups` and those motion links hold with them.
    pub fn linked_groups(&self, mut groups: Vec<Uuid>) -> Vec<Uuid> {
        let group = |joint: usize| self.group_of(self.applied[joint].parts()[0]);
        let links = (0..self.links.len()).filter_map(|link| self.linked(link));
        let links: Vec<[Uuid; 2]> = links.map(|joints| joints.map(group)).collect();
        let mut before = 0;
        while groups.len() > before {
            before = groups.len();
            for sides in &links {
                if sides.iter().any(|group| groups.contains(group)) {
                    groups.extend(sides);
                }
            }
            groups.sort_unstable();
            groups.dedup();
        }
        groups
    }

    pub fn grounded(&self, instance: Uuid) -> bool {
        self.stand(instance).is_some_and(|stand| stand.grounded)
    }

    /// Whether a part of `group` is grounded.
    pub fn group_grounded(&self, group: Uuid) -> bool {
        (self.stands.iter()).any(|stand| stand.grounded && self.group_of(stand.id) == group)
    }

    /// The group of one of `parts` that can go to the other as a whole, `None` when both are in one
    /// group or each group has a grounded part.
    pub fn group_free_to_go(&self, parts: [Uuid; 2]) -> Option<Uuid> {
        let groups = parts.map(|part| self.group_of(part));
        let mut free = groups
            .into_iter()
            .filter(|group| !self.group_grounded(*group));
        free.next().filter(|_| groups[0] != groups[1])
    }

    /// The joints with the instance each places in the finished groups, which a later joint may
    /// have hung on the other side of an earlier one.
    pub fn hung(&self) -> Vec<(Uuid, Option<Uuid>)> {
        let held = (self.stands.iter())
            .filter(|stand| stand.grounded || !self.joined.contains_key(&stand.id))
            .map(|stand| stand.id)
            .collect();
        self.hung_from(held).0
    }

    /// [`Self::hung`] on the grounded parts alone where a group has some. A joint that then holds
    /// two parts already held closes a loop.
    pub fn hung_on_grounded(&self) -> Vec<(Uuid, Option<Uuid>)> {
        let held: BTreeSet<Uuid> = (self.stands.iter())
            .filter(|part| {
                let root = !self.joined.contains_key(&part.id);
                part.grounded || root && !self.group_grounded(part.id)
            })
            .map(|part| part.id)
            .collect();
        let (mut moves, closing) = self.hung_from(held);
        for index in closing {
            moves[index].1 = None;
        }
        moves
    }

    /// The joints with the instance each places in groups that hang on the `held` parts, and those
    /// that place none of theirs, which keep the instance they placed.
    fn hung_from(&self, mut held: BTreeSet<Uuid>) -> (Vec<(Uuid, Option<Uuid>)>, Vec<usize>) {
        let mut moves = self.moves.to_vec();
        let mut left: Vec<usize> = (0..moves.len()).filter(|i| moves[*i].1.is_some()).collect();
        let mut before = usize::MAX;
        while left.len() < before {
            before = left.len();
            left.retain(|index| {
                let [first, second] = self.applied[*index].parts();
                let hanging = match (held.contains(&first), held.contains(&second)) {
                    (true, false) => second,
                    (false, true) => first,
                    _ => return true,
                };
                held.insert(hanging);
                moves[*index].1 = Some(hanging);
                false
            });
        }
        (moves, left)
    }

    /// The part the group of `instance` hangs on, whose placement the others follow.
    pub fn group_of(&self, mut instance: Uuid) -> Uuid {
        while let Some(parent) = self.joined.get(&instance) {
            instance = *parent;
        }
        instance
    }
}

/// Jointed parts merged into bodies, with the loops the joints between them close.
pub(crate) struct Bodies<'a> {
    parts: Jointed<'a>,
    poses: HashMap<Uuid, Isometry3<f64>>,
    copies: HashMap<Uuid, &'a PlacedCopy>,
    /// Per part, the applied joint that places it.
    placed_by: HashMap<Uuid, usize>,
    /// The body of each part.
    merged: HashMap<Uuid, Body>,
    pub loops: Vec<Loop>,
}

/// Loops that share joints or have linked ones, and joints only links hold, as indices of applied
/// joints.
#[derive(Debug, Clone, Default)]
pub(crate) struct Loop {
    /// The joints that place a body, those nearer to the root first.
    links: Vec<usize>,
    closings: Vec<usize>,
    /// The motion links between them.
    ties: Vec<usize>,
}

impl Loop {
    pub fn places(&self, joint: usize) -> bool {
        self.links.contains(&joint)
    }

    pub fn has(&self, joint: usize) -> bool {
        self.places(joint) || self.closings.contains(&joint)
    }

    pub fn joints(&self) -> impl Iterator<Item = usize> + '_ {
        self.links.iter().chain(&self.closings).copied()
    }

    pub fn closings(&self) -> &[usize] {
        &self.closings
    }

    pub fn ties(&self) -> &[usize] {
        &self.ties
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
    /// The joint `joint` at `values` of the numbers of [`Number::JOINT`].
    pub(crate) const fn of(joint: Uuid, values: [f64; 6]) -> Self {
        let [offset, angle_deg, first, second, tilt_deg, direction_deg] = values;
        Self {
            joint,
            angle_deg,
            offset,
            across: [first, second],
            swing: Swing {
                tilt_deg,
                direction_deg,
            },
        }
    }

    const fn ball_turn(&self) -> BallTurn {
        BallTurn {
            swing: self.swing,
            angle_deg: self.angle_deg,
        }
    }

    /// Where its number stands, in degrees or millimeters.
    #[must_use]
    pub const fn get(mut self, number: Number) -> f64 {
        *self.number(number)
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

/// Where a loop goes to close.
#[derive(Default)]
pub(crate) struct Closed {
    /// Where the parts that move go.
    pub places: HashMap<Uuid, Isometry3<f64>>,
    /// Per joint of a loop with a motion link, the angle it turns to in degrees, whole turns
    /// counted, which its parts alone don't tell.
    pub angles: Vec<(Uuid, f64)>,
}

/// Where parts stood before what a build changes, which tells the way its loops go.
#[derive(Clone, Copy)]
pub(crate) struct Before<'a> {
    /// The stored placements, where the last Accept or drag left the parts.
    pub placements: &'a HashMap<Uuid, Isometry3<f64>>,
    /// The joints whose values the open dialog sets.
    pub edited: &'a [Edited],
    /// The numbers of joints a flexible instance gives values of its own.
    pub positions: &'a [(Uuid, Number)],
}

/// A joint whose values the open dialog sets.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Edited {
    pub joint: Uuid,
    /// Where it stood without the edits, unless it is new.
    pub before: Option<JointValue>,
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
        return stored;
    }
    let mut turn = BallTurn::near(&turned, &stored);
    let angle = turn.angle_deg.to_radians();
    let within = Moving::new(0, joint, ANGLE).within(angle);
    turn.angle_deg += (within - angle).to_degrees();
    turn
}

/// Where the numbers of [`Number::JOINT`] stand at `joint` with its parts at `poses`, in
/// millimeters and radians, whole turns as stored or as two limits ask for, but for a Ball joint,
/// see [`turned`].
fn measured(joint: &AppliedJoint, poses: [Isometry3<f64>; 2]) -> [f64; 6] {
    let motion = motion(joint, poses);
    let turn = 2.0 * math::atan2(motion.rotation.k, motion.rotation.w);
    let turned = joint.counted_deg.unwrap_or(joint.angle_deg).to_radians();
    let mut turn = nearest_turn(turn, turned);
    if joint.counted_deg.is_none() {
        turn = Moving::new(0, joint, ANGLE).within(turn);
    }
    let shift = joint.constraint.axis * motion.translation.vector;
    let [first, second] = joint.along.across().map(|axis| shift[axis_index(axis)]);
    [motion.translation.z, turn, first, second, 0.0, 0.0]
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
    JointValue::of(joint.id, values(joint, poses))
}

impl<'a> Bodies<'a> {
    pub fn of(parts: Jointed<'a>) -> Self {
        let placed_by = parts
            .moves
            .iter()
            .enumerate()
            .filter_map(|(index, (_, moved))| Some(((*moved)?, index)))
            .collect();
        let mut bodies = Self {
            parts,
            poses: (parts.stands.iter())
                .map(|stand| (stand.id, stand.placement))
                .collect(),
            copies: parts.copies.iter().map(|copy| (copy.id, copy)).collect(),
            placed_by,
            merged: HashMap::new(),
            loops: Vec::new(),
        };
        for stand in parts.stands.iter().filter(|stand| stand.grounded) {
            bodies.merged.insert(stand.id, None);
        }
        for copy in parts.copies {
            // Fixed to the part its pattern follows when the part it copies is too.
            if let Some(on) = copy.on {
                let body = bodies.merge(on);
                let body = body.filter(|_| bodies.merge(copy.from) == body);
                bodies.merged.insert(copy.id, body);
            }
        }
        for stand in parts.stands {
            bodies.merge(stand.id);
        }
        bodies.pin();
        for (index, joint) in parts.applied.iter().enumerate() {
            if parts.moves[index].1.is_none() {
                bodies.close(index, joint);
            }
        }
        for link in 0..parts.links.len() {
            bodies.tie(link);
        }
        bodies
    }

    /// Takes a free part for fixed that a loop over a copy holds to something fixed or to another
    /// free part, since a drag of it would pull the loop apart.
    fn pin(&mut self) {
        let closing = (0..self.parts.applied.len()).filter(|index| self.closes(*index));
        let closing: Vec<[Uuid; 2]> = closing.map(|i| self.parts.applied[i].parts()).collect();
        while let Some(pinned) = closing.iter().find_map(|parts| {
            let [first, second] = parts.map(|part| self.root(self.body(part)));
            first.or(second).filter(|_| first != second)
        }) {
            for body in self.merged.values_mut() {
                body.take_if(|part| *part == pinned);
            }
        }
    }

    /// The body the joints from `body` end at.
    fn root(&self, body: Body) -> Body {
        let last = self.chain(body).last().copied();
        last.map_or(body, |joint| self.parent(joint))
    }

    /// Finds the body of `part` and of the parts Rigid joints hang it on.
    fn merge(&mut self, part: Uuid) -> Body {
        let mut chain = Vec::new();
        let mut at = part;
        let body = loop {
            if let Some(body) = self.merged.get(&at) {
                break *body;
            }
            chain.push(at);
            match self.placed_by.get(&at).map(|i| &self.parts.applied[*i]) {
                Some(joint) if joint.kind() == JointKind::Rigid => at = joint.other(at),
                _ => break Some(at),
            }
        };
        for part in chain {
            self.merged.insert(part, body);
        }
        body
    }

    /// The body of `part`, `None` when it is fixed to a grounded part.
    pub fn body(&self, part: Uuid) -> Body {
        self.merged.get(&part).copied().flatten()
    }

    /// The body of each part, see [`Self::body`].
    pub fn into_merged(self) -> HashMap<Uuid, Body> {
        self.merged
    }

    /// The applied joint that places the body of `part`.
    pub fn placed_by(&self, part: Uuid) -> Option<usize> {
        self.placed_by.get(&self.body(part)?).copied()
    }

    /// The copy `part` is, `None` for an instance.
    pub fn copy(&self, part: Uuid) -> Option<&'a PlacedCopy> {
        self.copies.get(&part).copied()
    }

    /// The part a joint hangs `part` on.
    pub fn hangs_on(&self, part: Uuid) -> Option<Uuid> {
        let joint = *self.placed_by.get(&part)?;
        Some(self.parts.applied[joint].other(part))
    }

    /// Whether an expression gives a number of the applied `joint`.
    pub fn joint_bound(&self, joint: usize) -> bool {
        self.parts.applied[joint].bound.contains(&true)
    }

    /// The body `joint` hangs the body it places on.
    pub fn parent(&self, joint: usize) -> Body {
        let placed = self.parts.moves[joint]
            .1
            .expect("only joints that place a part hang it on another");
        self.body(self.parts.applied[joint].other(placed))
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
        let joined = Loop {
            closings: vec![index],
            ties: Vec::new(),
            links,
        };
        self.join(joined, |l, joined| {
            l.links.iter().any(|j| joined.links.contains(j))
        });
    }

    /// Adds the motion link `index`, joining the loops of its joints.
    fn tie(&mut self, index: usize) {
        let Some(sides) = self.parts.linked(index) else {
            return;
        };
        let mut links: Vec<usize> = sides.into_iter().filter(|j| !self.closes(*j)).collect();
        links.dedup();
        let joined = Loop {
            links,
            closings: Vec::new(),
            ties: vec![index],
        };
        self.join(joined, |l, _| sides.iter().any(|joint| l.has(*joint)));
    }

    /// Adds `joined`, merged with the loops it `shares` something with.
    fn join(&mut self, mut joined: Loop, shares: impl Fn(&Loop, &Loop) -> bool) {
        let (others, apart): (Vec<_>, Vec<_>) = std::mem::take(&mut self.loops)
            .into_iter()
            .partition(|l| shares(l, &joined));
        for other in others {
            joined.links.extend(other.links);
            joined.closings.extend(other.closings);
            joined.ties.extend(other.ties);
        }
        joined
            .links
            .sort_by_key(|j| (self.chain(self.parent(*j)).len(), *j));
        joined.links.dedup();
        joined.closings.sort_unstable();
        joined.ties.sort_unstable();
        self.loops = apart;
        self.loops.push(joined);
    }

    pub fn pose(&self, part: Uuid) -> Isometry3<f64> {
        self.poses[&part]
    }

    /// Where the parts of `joint` are.
    fn poses(&self, joint: &AppliedJoint) -> [Isometry3<f64>; 2] {
        joint.parts().map(|part| self.pose(part))
    }

    /// Whether the built parts leave `joint` at its stored angle and offset.
    pub fn stands_as_stored(&self, joint: &AppliedJoint) -> bool {
        if joint.kind().swings() {
            let turned = motion(joint, self.poses(joint)).rotation;
            return off(&turned, &joint.ball_turn().rotation()) < STORED.to_radians();
        }
        (Number::JOINT.into_iter()).all(|number| self.number_as_stored(joint, number))
    }

    /// Whether the built parts leave this `number` of `joint` as stored.
    pub fn number_as_stored(&self, joint: &AppliedJoint, number: Number) -> bool {
        let stored = joint.value().get(number);
        (self.value(joint).get(number) - stored).abs() < STORED
    }

    /// See [`values`].
    fn values(&self, joint: &AppliedJoint) -> [f64; 6] {
        values(joint, self.poses(joint))
    }

    /// Where `joint` stands.
    pub fn value(&self, joint: &AppliedJoint) -> JointValue {
        standing(joint, self.poses(joint))
    }

    /// The joints a drag of the body the applied joint `own` places moves, `None` when that joint
    /// alone moves it from its stored value: the loops it is part of, or itself where loops
    /// beside it pushed it off that value.
    pub fn drag(&self, own: usize) -> Option<Loop> {
        if let Some(of) = self.loops.iter().find(|l| l.places(own)) {
            return Some(of.clone());
        }
        (!self.stands_as_stored(&self.parts.applied[own])).then(|| Loop {
            links: vec![own],
            ..Loop::default()
        })
    }

    /// The joints of `group` but those of `of` that don't stand at their stored values.
    fn beside<'s>(&'s self, of: &'s Loop, group: Uuid) -> impl Iterator<Item = usize> + 's {
        (0..self.parts.applied.len()).filter(move |index| {
            let joint = &self.parts.applied[*index];
            !of.links.contains(index)
                && !of.closings.contains(index)
                && self.parts.group_of(joint.parts()[0]) == group
                && !self.stands_as_stored(joint)
        })
    }

    /// Whether storing where the joints beside the applied joint `own` stand leaves their parts there.
    pub fn storable(&self, own: usize, group: Uuid) -> bool {
        let of = Loop {
            links: vec![own],
            ..Loop::default()
        };
        let all = self.beside(&of, group).all(|index| {
            let joint = &self.parts.applied[index];
            self.closes(index) || (!joint.bound.contains(&true) && self.within_limits(joint))
        });
        all
    }

    /// Whether `joint` stands within its limits.
    fn within_limits(&self, joint: &AppliedJoint) -> bool {
        let at = self.values(joint);
        let within = |limits: Limits, value: f64| (limits.clamp(value) - value).abs() < STORED;
        let limits = joint.limits();
        let all = free_numbers(joint).all(|(number, _)| within(limits[number], at[number]));
        all
    }

    /// Whether the applied joint `index` holds where the parts stand, within its limits.
    pub fn holds(&self, index: usize) -> bool {
        let joint = &self.parts.applied[index];
        let poses = joint.parts().map(|part| (part, self.pose(part)));
        joint.constraint.holds(&poses.into()) && self.within_limits(joint)
    }

    /// The joints `part` hangs by, down to a grounded part or its group's root, the nearest first.
    fn hangs_by(&self, mut part: Uuid) -> Vec<usize> {
        let mut chain = Vec::new();
        while let Some(joint) = self.placed_by.get(&part) {
            chain.push(*joint);
            part = self.parts.applied[*joint].other(part);
        }
        chain
    }

    /// The other joints of the loop the applied joint `index` closes and of those it shares a
    /// joint with, also those that fix parts to each other.
    pub fn around(&self, index: usize) -> Vec<usize> {
        let round = |index: usize| {
            let [first, second] = self.parts.applied[index].parts();
            let [first, second] = [self.hangs_by(first), self.hangs_by(second)];
            let apart = |a: &[usize], b: &[usize]| {
                let apart = a.iter().copied().filter(|joint| !b.contains(joint));
                apart.collect::<Vec<_>>()
            };
            [apart(&first, &second), apart(&second, &first)].concat()
        };
        let mut around: BTreeSet<usize> = round(index).into_iter().collect();
        let mut left: Vec<usize> = (0..self.parts.applied.len())
            .filter(|other| *other != index && self.closes(*other))
            .collect();
        let mut before = usize::MAX;
        while left.len() < before {
            before = left.len();
            left.retain(|other| {
                let loop_of = round(*other);
                let shares = loop_of.iter().any(|joint| around.contains(joint));
                if shares {
                    around.extend(loop_of);
                    around.insert(*other);
                }
                !shares
            });
        }
        around.into_iter().collect()
    }

    /// Where the parts that move go so that the loops of the applied joint `index`, which closes
    /// one, close within all limits, `None` when they don't. The edited joint keeps its values if
    /// the others can follow, else it gets as near as they let it, and so do numbers with an
    /// expression and those a flexible instance gives a value. Starts beside where the parts stand have as many values in all as `tried`.
    pub fn closed(&self, index: usize, before: Before<'_>, tried: usize) -> Option<Closed> {
        let of = self.loops.iter().find(|l| l.closings.contains(&index))?;
        self.closed_loops(of, before, tried)
    }

    /// The loops and joints the motion link `link` holds.
    pub fn tied(&self, link: usize) -> Option<&Loop> {
        self.loops.iter().find(|l| l.ties.contains(&link))
    }

    /// Whether the motion link `link` holds where the parts stand.
    pub fn link_holds(&self, link: usize) -> bool {
        let (Some(joints), Some(sides)) = (
            self.parts.linked(link),
            self.parts.links[link].motion.both(),
        ) else {
            return false;
        };
        let at = [0, 1].map(|side| {
            self.value(&self.parts.applied[joints[side]])
                .get(sides[side].number)
        });
        self.parts.links[link].motion.holds(at)
    }

    /// Whether the motion link `link`, which holds, keeps its joints from moving, see
    /// [`Mechanism::jams`].
    pub fn link_jams(&self, link: usize) -> bool {
        let Some(of) = self.tied(link) else {
            return false;
        };
        let Some(loops) = self.mechanism(of, &|_| false) else {
            return false;
        };
        let tie = of.ties.iter().position(|tie| *tie == link);
        tie.is_some_and(|tie| loops.build().jams(&loops.values, tie))
    }

    /// Whether rigid joints or the ground fix the two parts of the applied joint `index` to each
    /// other.
    pub fn between_fixed(&self, index: usize) -> bool {
        let [first, second] = self.parts.applied[index].parts();
        let ground = (self.parts.stands.iter()).filter(|stand| stand.grounded);
        let ground: Vec<Uuid> = ground.map(|stand| stand.id).collect();
        let rigid = |joint: &&AppliedJoint| joint.kind() == JointKind::Rigid;
        let mut fixed: Vec<Vec<Uuid>> = (self.parts.applied.iter().filter(rigid))
            .map(|joint| joint.parts().to_vec())
            .chain([ground])
            .collect();
        let mut reached = vec![first];
        while let Some(at) = fixed
            .iter()
            .position(|parts| parts.iter().any(|part| reached.contains(part)))
        {
            reached.extend(fixed.swap_remove(at));
        }
        reached.contains(&second)
    }

    /// As [`Self::closed`] for all of the loops `of`, each motion link holding too.
    pub fn closed_loops(&self, of: &Loop, before: Before<'_>, tried: usize) -> Option<Closed> {
        let loops = self.mechanism(of, &|_| false)?;
        let beside = BESIDE.min(tried / loops.moving.len().max(1));
        let mut given: Vec<f64> = (loops.moving.iter())
            .map(|moving| {
                let [low, high] = moving.range();
                moving.solved(moving.stored).max(low).min(high)
            })
            .collect();
        for (ball, moving) in &loops.balls {
            let stored = self.parts.applied[moving.joint].ball_turn();
            ball.set(&mut given, &stored.rotation());
        }
        let mut stood = self.stood(&loops, &given, before);
        let changed = (loops.moving.iter().zip(stood.iter().zip(&given)))
            .any(|(moving, (from, to))| moving.places && (from - to).abs() > SETTLED);
        // A link added after its joints were stored moved them off those values already.
        if loops.ties.iter().any(|tie| tie.off(&stood).abs() > SETTLED) {
            let stand = (loops.moving.iter().zip(&loops.values)).zip(&mut stood);
            for ((_, at), value) in stand.filter(|((moving, _), _)| moving.tied) {
                *value = *at;
            }
        }
        let starts = if changed {
            vec![stood, loops.values.clone()]
        } else {
            vec![loops.values.clone()]
        };
        // A Ball joint keeps all its ways where its direction stays.
        let holder = |index: usize| {
            let ball = (loops.balls.iter()).find(|(ball, _)| ball.unknowns.contains(&index));
            ball.map_or(index, |(ball, _)| ball.unknowns[2])
        };
        let holding = |holds: &[bool]| {
            let unknowns = (loops.unknowns.iter().zip(&loops.moving).enumerate())
                .map(|(index, (unknown, moving))| {
                    let held = holds[holder(index)];
                    let range = if held { ANY } else { moving.range() };
                    Unknown {
                        range,
                        held,
                        ..unknown.clone()
                    }
                })
                .collect();
            let balls = (loops.balls.iter()).map(|(ball, moving)| {
                let [angle, tilt, direction] = ball.unknowns.map(|roll| holds[roll]);
                let [tilts, angles] = if direction {
                    [ANY; 2]
                } else {
                    moving.ranges([tilt, angle], &moving.stored)
                };
                Ball {
                    tilts,
                    angles,
                    ..ball.clone()
                }
            });
            Mechanism::new(
                loops.links.clone(),
                unknowns,
                loops.closings.clone(),
                loops.size,
            )
            .with_balls(balls.collect())
            .tied(loops.ties.clone())
        };
        let held: Vec<Mechanism> = (self.kept(&loops.moving, before).iter())
            .map(|kept| holding(kept))
            .collect();
        let free = holding(&vec![false; loops.moving.len()]);
        for start in starts {
            let ways = loops.ways(&start, &given);
            if let Some(values) = free.closed(&start, &held, &ways, beside) {
                let turned = loops.moving.iter().zip(&values);
                let turned = turned
                    .filter(|(moving, _)| moving.turns() && !moving.roll && !of.ties.is_empty());
                return Some(Closed {
                    places: self.carried(&loops.bodies, &free.poses(&values)),
                    angles: turned
                        .map(|(moving, turn)| {
                            let joint = &self.parts.applied[moving.joint];
                            (joint.id, moving.to_store(*turn))
                        })
                        .collect(),
                });
            }
            if free.holds(&start) {
                break;
            }
        }
        None
    }

    /// Which of the values `moving` to keep, the choice to try first in front: all that are given,
    /// then without those of expressions, then without the last of a flexible instance's positions.
    fn kept(&self, moving: &[Moving], before: Before<'_>) -> Vec<Vec<bool>> {
        let edited: Vec<bool> = (moving.iter())
            .map(|m| self.keeps_edit(m, moving, before))
            .collect();
        let bound: Vec<bool> = (moving.iter()).map(|m| m.places && self.bound(m)).collect();
        let mut positions: Vec<usize> = (0..moving.len())
            .filter(|index| {
                let moving = &moving[*index];
                let number = (self.parts.applied[moving.joint].id, moving.number);
                moving.places && before.positions.contains(&number)
            })
            .collect();
        positions.sort_by_key(|index| moving[*index].joint);
        let with = |positions: &[usize]| -> Vec<bool> {
            let edited = edited.iter().enumerate();
            edited
                .map(|(index, edited)| *edited || positions.contains(&index))
                .collect()
        };
        let mut kept = Vec::new();
        if bound.contains(&true) {
            let all = with(&positions).into_iter().zip(&bound);
            kept.push(all.map(|(kept, bound)| kept || *bound).collect());
        }
        kept.extend((1..=positions.len()).rev().map(|n| with(&positions[..n])));
        if edited.contains(&true) {
            kept.push(edited);
        }
        kept
    }

    /// Whether `value`, one of `moving`, is what the open dialog sets. A thread between the turn
    /// and the slide of one joint leaves the edit one of them.
    #[allow(clippy::float_cmp, reason = "a value that did not change is the same")]
    fn keeps_edit(&self, value: &Moving, moving: &[Moving], before: Before<'_>) -> bool {
        let joint = self.parts.applied[value.joint].id;
        let edited = before.edited.iter().find(|edited| edited.joint == joint);
        let Some(edited) = edited.filter(|_| value.places) else {
            return false;
        };
        let changed = |value: &Moving| {
            (edited.before).is_none_or(|stood| stood.get(value.number) != value.stored)
        };
        let mut own = moving.iter().filter(|m| m.joint == value.joint);
        !value.tied || changed(value) || !own.any(|m| m.tied && changed(m))
    }

    /// Where the joints of `loops` stood `before`, those the build moves at the numbers `given`
    /// and those that close them as they leave the parts.
    fn stood(&self, loops: &LoopMechanism, given: &[f64], before: Before<'_>) -> Vec<f64> {
        let unedited = |joint: &AppliedJoint| {
            let edited = before.edited.iter().find(|e| e.joint == joint.id);
            edited.and_then(|edited| edited.before)
        };
        let held = |joint: &AppliedJoint| {
            let parts = joint.parts();
            let poses = parts.map(|part| before.placements[&part]);
            let holds = joint
                .constraint
                .holds(&parts.into_iter().zip(poses).collect());
            holds.then_some(poses)
        };
        let mut values = given.to_vec();
        for (value, moving) in values.iter_mut().zip(&loops.moving) {
            let joint = &self.parts.applied[moving.joint];
            if !moving.places || moving.roll {
                continue;
            }
            if let Some(mut stood) = unedited(joint) {
                *value = moving.solved(*stood.number(moving.number));
            } else if self.bound(moving) {
                if let Some(poses) = held(joint) {
                    *value = measured(joint, poses)[moving.index()];
                }
            }
        }
        for (ball, moving) in loops.balls.iter().filter(|(_, moving)| moving.places) {
            let joint = &self.parts.applied[moving.joint];
            let bound = self.joint_bound(moving.joint);
            let stood = unedited(joint).map(|stood| stood.ball_turn()).or_else(|| {
                let poses = held(joint).filter(|_| bound)?;
                Some(turned(joint, poses))
            });
            if let Some(stood) = stood {
                ball.set(&mut values, &stood.rotation());
            }
        }
        self.closing_values(loops, values)
    }

    /// `values` with those of the joints that close the loops as the bodies leave them there.
    fn closing_values(&self, loops: &LoopMechanism, mut values: Vec<f64>) -> Vec<f64> {
        let poses = loops.build().poses(&values);
        let at = |joint: &AppliedJoint| {
            (joint.parts()).map(|part| match self.carrier(&loops.bodies, part) {
                (0, _) | (_, None) => self.pose(part),
                (index, Some(body)) => poses[index] * self.pose(body).inverse() * self.pose(part),
            })
        };
        for (value, moving) in values.iter_mut().zip(&loops.moving) {
            if !moving.places && !moving.roll {
                let joint = &self.parts.applied[moving.joint];
                *value = measured(joint, at(joint))[moving.index()];
            }
        }
        for (ball, moving) in loops.balls.iter().filter(|(_, moving)| !moving.places) {
            let joint = &self.parts.applied[moving.joint];
            ball.set(&mut values, &turned(joint, at(joint)).rotation());
        }
        values
    }

    /// Where the parts go when each body of `index` goes to its one of `poses`, those that hang on
    /// a body with it, without the parts that stay.
    fn carried(
        &self,
        index: &HashMap<Body, usize>,
        poses: &[Isometry3<f64>],
    ) -> HashMap<Uuid, Isometry3<f64>> {
        let mut places = HashMap::new();
        for stand in self.parts.stands {
            let mut body = self.body(stand.id);
            while let Some(part) = body {
                match (index.get(&body), self.placed_by.get(&part)) {
                    (Some(0), _) | (None, None) => break,
                    (Some(index), _) => {
                        let moved = poses[*index] * self.pose(part).inverse();
                        places.insert(stand.id, moved * stand.placement);
                        break;
                    }
                    (None, Some(joint)) => body = self.parent(*joint),
                }
            }
        }
        places
    }

    /// Whether an expression gives the number `moving`.
    fn bound(&self, moving: &Moving) -> bool {
        self.parts.applied[moving.joint].bound[moving.index()]
    }

    /// Whether a drag of the body the applied joint `own` places leaves another joint's number to its expression.
    fn left(&self, own: usize) -> impl Fn(&Moving) -> bool + '_ {
        move |moving| moving.joint != own && self.bound(moving)
    }

    /// Whether the applied joint `index` closes a loop, where its numbers place nothing.
    const fn closes(&self, index: usize) -> bool {
        self.parts.moves[index].1.is_none()
    }

    /// The body of a mechanism, by the `index` of its own, that carries `part`, 0 where none of
    /// them moves it.
    fn carrier(&self, index: &HashMap<Body, usize>, part: Uuid) -> (usize, Body) {
        let mut body = self.body(part);
        loop {
            match (index.get(&body), body.and_then(|p| self.placed_by.get(&p))) {
                (Some(at), _) => break (*at, body),
                (None, Some(joint)) => body = self.parent(*joint),
                (None, None) => break (0, None),
            }
        }
    }

    /// The place of `part` in the frame of its [`Self::carrier`], that of the root being the
    /// world's.
    fn within(&self, index: &HashMap<Body, usize>, part: Uuid) -> Isometry3<f64> {
        match self.carrier(index, part) {
            (1.., Some(body)) => self.pose(body).inverse() * self.pose(part),
            _ => self.pose(part),
        }
    }

    /// The loops as a mechanism with where its joints stand. A number that `holds` names keeps its
    /// value, unless the loops already pushed it off or its joint closes a loop. `None` when a loop
    /// ends at more than one part, so that nothing says how these move, and when a motion link is of
    /// a joint between two parts a pattern holds still.
    #[allow(clippy::too_many_lines)]
    fn mechanism(&self, of: &Loop, holds: &dyn Fn(&Moving) -> bool) -> Option<LoopMechanism> {
        let ends_apart = |closing: &usize| {
            let [first, second] = self.parts.applied[*closing].parts();
            self.root(self.body(first)) != self.root(self.body(second))
        };
        if of.closings.iter().any(ends_apart) {
            return None;
        }
        let root = of.links.first().and_then(|j| self.parent(*j));
        let mut index = HashMap::from([(root, 0)]);
        let mut links = Vec::new();
        let mut on = Vec::new();
        for joint in &of.links {
            let applied = &self.parts.applied[*joint];
            let placed = self.parts.moves[*joint]
                .1
                .expect("the links of a loop are the joints that place a part");
            let [_, second] = applied.parts();
            let mut moves = moves(applied);
            if placed == second {
                moves.reverse();
            }
            let on_part = applied.other(placed);
            let mut from = self.within(&index, on_part);
            for ([before, after], _) in &mut moves {
                *before *= self.start(applied);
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
            let (mut parent, _) = self.carrier(&index, on_part);
            index.insert(self.body(placed), links.len() + moves.len());
            moves[last].0[1] *= self.within(&index, placed).inverse();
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
        }
        let mut closings = Vec::new();
        for joint in &of.closings {
            let applied = &self.parts.applied[*joint];
            let [first, second] = applied.parts();
            let (mut body, _) = self.carrier(&index, second);
            let mut from = self.within(&index, second);
            let mut moves = moves(applied);
            let ([before, after], numbers) = moves.pop().expect("a joint has a move");
            let before = before * self.start(applied);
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
                bodies: [self.carrier(&index, first).0, body],
                frames: [self.within(&index, first) * after.inverse(), from * before],
            });
        }
        let balls = self.balls(holds, &on);
        let (unknowns, values, moving) = self.unknowns(of, holds, on);
        let ties = (of.ties.iter())
            .map(|tie| self.tie_of(*tie, &moving))
            .collect::<Option<_>>()?;
        Some(LoopMechanism {
            size: self.size(of),
            ties,
            links,
            closings,
            unknowns,
            values,
            moving,
            balls,
            bodies: index,
        })
    }

    /// The turn the Ball joint `applied` has already, which its unknowns go on from.
    fn start(&self, applied: &AppliedJoint) -> Isometry3<f64> {
        let turned = if applied.kind().swings() {
            turned(applied, self.poses(applied)).rotation()
        } else {
            UnitQuaternion::identity()
        };
        Isometry3::from_parts(Translation3::identity(), turned)
    }

    /// The Ball joints whose numbers are `on` the links and closings of a loop.
    /// An angle or tilt `holds` names keeps its value like in [`Self::mechanism`].
    fn balls(
        &self,
        holds: &dyn Fn(&Moving) -> bool,
        on: &[(usize, usize, On)],
    ) -> Vec<(Ball, MovingBall)> {
        let mut balls = Vec::new();
        for (unknown, (joint, number, on)) in on.iter().enumerate() {
            let applied = &self.parts.applied[*joint];
            if !applied.kind().swings() || Number::JOINT[*number] != Number::Angle {
                continue;
            }
            let start = turned(applied, self.poses(applied));
            let [_, second] = applied.parts();
            let moved = self.parts.moves[*joint].1;
            let [_, angle, .., tilt, _] = applied.limits();
            let [_, angle_bound, .., tilt_bound, direction_bound] = applied.bound;
            let places = moved.is_some();
            let mut moving = MovingBall {
                joint: *joint,
                stored: applied.ball_turn(),
                start,
                shown: start,
                angle,
                tilt,
                held: [false; 2],
                places,
                kept: [angle_bound, tilt_bound, direction_bound].map(|bound| bound && !places),
            };
            let stays = |number, at: f64, stored: f64| {
                let roll = Moving {
                    places,
                    ..Moving::roll(*joint, number)
                };
                places && holds(&roll) && (at - stored).abs() < STORED
            };
            let stored = &moving.stored;
            moving.held = [
                stays(Number::Tilt, start.swing.tilt_deg, stored.swing.tilt_deg),
                stays(Number::Angle, start.angle_deg, stored.angle_deg),
            ];
            let [tilts, angles] = moving.ranges(moving.held, &start);
            // A loop closed beyond a limit goes no farther.
            let wide = |[low, high]: [f64; 2], at: f64| {
                let at = at.to_radians();
                [low.min(at), high.max(at)]
            };
            let ball = Ball {
                unknowns: [unknown, unknown + 1, unknown + 2],
                start: start.rotation(),
                reversed: matches!(on, On::Link(_)) && moved == Some(second),
                tilts: wide(tilts, start.swing.tilt_deg),
                angles: wide(angles, start.angle_deg),
                angle: start.angle_deg.to_radians(),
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
        holds: &dyn Fn(&Moving) -> bool,
        on: Vec<(usize, usize, On)>,
    ) -> (Vec<Unknown>, Vec<f64>, Vec<Moving>) {
        let mut unknowns = Vec::new();
        let mut values = Vec::new();
        let mut moving = Vec::new();
        for (joint, number, on) in on {
            let applied = &self.parts.applied[joint];
            let places = !self.closes(joint);
            if applied.kind().swings() {
                let roll = Moving {
                    places,
                    ..Moving::roll(joint, Number::JOINT[number])
                };
                unknowns.push(Unknown {
                    on,
                    turns: true,
                    range: [f64::NEG_INFINITY, f64::INFINITY],
                    held: places && holds(&roll.holder()) && self.stands_as_stored(applied),
                });
                values.push(0.0);
                moving.push(roll);
                continue;
            }
            let value = Moving {
                places,
                kept: applied.bound[number] && !places,
                tied: (of.ties.iter()).any(|tie| self.drives(*tie, joint, Number::JOINT[number])),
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
                held: slid || (places && holds(&value) && value.is_stored(at)),
            });
            values.push(at);
            moving.push(value);
        }
        (unknowns, values, moving)
    }

    /// Whether the motion link `link` moves the `number` of the applied `joint`.
    fn drives(&self, link: usize, joint: usize, number: Number) -> bool {
        let id = self.parts.applied[joint].id;
        let motion = &self.parts.links[link].motion;
        (motion.sides.iter().flatten()).any(|side| side.joint == id && side.number == number)
    }

    /// The motion link `link` between two of the values `moving`.
    fn tie_of(&self, link: usize, moving: &[Moving]) -> Option<Tie> {
        let motion = &self.parts.links[link].motion;
        let joints = self.parts.linked(link)?;
        let sides = motion.both()?;
        let mut unknowns = [0; 2];
        for (side, unknown) in unknowns.iter_mut().enumerate() {
            let number = sides[side].number;
            let is_side = |m: &Moving| m.joint == joints[side] && m.number == number && !m.roll;
            *unknown = moving.iter().position(is_side)?;
        }
        let [first, second] = [0, 1].map(|side| {
            let of = &moving[unknowns[side]];
            (of.solved(sides[side].per), of.solved(sides[side].at))
        });
        let factors = [1.0 / first.0, -motion.sign() / second.0];
        Some(Tie {
            unknowns,
            factors,
            rest: factors[0] * first.1 + factors[1] * second.1,
        })
    }

    /// The largest distance between two joints of the loops, or of the assembly without a loop,
    /// 1 where they all meet in one point.
    fn size(&self, of: &Loop) -> f64 {
        let joints: Vec<usize> = if of.closings.is_empty() {
            (0..self.parts.applied.len()).collect()
        } else {
            of.links.iter().chain(&of.closings).copied().collect()
        };
        let at: Vec<Point3<f64>> = joints
            .into_iter()
            .map(|joint| {
                let joint = &self.parts.applied[joint];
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
        let Some(loops) = self.mechanism(of, &self.left(own)) else {
            return Vec::new();
        };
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
    ties: Vec<Tie>,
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
        .tied(self.ties.clone())
        .accepting(&self.values)
    }

    /// The ways the values can go from `from` to `to`, the one to try first in front.
    fn ways(&self, from: &[f64], to: &[f64]) -> Vec<Vec<f64>> {
        let ways: Vec<[f64; 2]> = (self.moving.iter().zip(from.iter().zip(to)))
            .map(|(moving, (from, to))| moving.ways(*from, *to))
            .collect();
        let mut ways = [0, 1]
            .map(|way| ways.iter().map(|to| to[way]).collect())
            .to_vec();
        ways.dedup();
        ways
    }
}

/// A number of a joint that moves in a loop, in radians or millimeters and as stored.
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)]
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
    /// Whether a motion link counts its whole turns.
    tied: bool,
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
    stored: BallTurn,
    start: BallTurn,
    shown: BallTurn,
    angle: Limits,
    tilt: Limits,
    /// Whether its tilt and its angle keep the values they start at.
    held: [bool; 2],
    /// Whether the build places a part by it.
    places: bool,
    /// Whether its angle, tilt and direction keep their stored values, expressions that place nothing.
    kept: [bool; 3],
}

impl MovingBall {
    /// The lowest and highest tilt and angle in radians, those `held` staying as in `turn`.
    fn ranges(&self, held: [bool; 2], turn: &BallTurn) -> [[f64; 2]; 2] {
        let most = Limits {
            max: self.tilt.max.filter(|max| *max < MOST_TILT),
            min: None,
        };
        let numbers = [(most, turn.swing.tilt_deg), (self.angle, turn.angle_deg)];
        [0, 1].map(|i| {
            let (limits, at) = numbers[i];
            if held[i] {
                [at.to_radians(); 2]
            } else {
                [
                    limits.min.unwrap_or(f64::NEG_INFINITY).to_radians(),
                    limits.max.unwrap_or(f64::INFINITY).to_radians(),
                ]
            }
        })
    }

    /// `turn` with its tilt and angle exactly at the start or at a limit where only closing the
    /// loops tells them apart.
    fn exact(&self, mut turn: BallTurn) -> BallTurn {
        let to = |at: f64, start: f64, limits: Limits| {
            let known = [Some(start), limits.min, limits.max];
            let near = |known: &f64| (at - known).abs() < STORED;
            known.into_iter().flatten().find(near).unwrap_or(at)
        };
        turn.swing.tilt_deg = to(turn.swing.tilt_deg, self.start.swing.tilt_deg, self.tilt);
        turn.angle_deg = to(turn.angle_deg, self.start.angle_deg, self.angle);
        turn
    }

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
            tied: false,
            snapped: None,
            roll: false,
        }
    }

    /// One of the three ways the Ball `joint` turns, standing for one of its numbers.
    const fn roll(joint: usize, number: Number) -> Self {
        Self {
            joint,
            number,
            stored: 0.0,
            limits: [f64::NEG_INFINITY, f64::INFINITY],
            places: false,
            kept: true,
            tied: false,
            snapped: None,
            roll: true,
        }
    }

    /// The number that says whether it keeps its value: a Ball joint stops turning only where its
    /// direction stays, which means nothing without the tilt.
    fn holder(&self) -> Self {
        let mut holder = self.clone();
        if self.roll {
            holder.number = Number::Direction;
        }
        holder
    }

    /// Its place in [`Number::JOINT`].
    fn index(&self) -> usize {
        let place = Number::JOINT.iter().position(|n| *n == self.number);
        place.expect("a joint moves by its own numbers")
    }

    fn turns(&self) -> bool {
        self.number == Number::Angle
    }

    /// Whether `value` lies within the limits.
    fn holds(&self, value: f64) -> bool {
        let [low, high] = self.range();
        low <= value && value <= high
    }

    /// `turn` with as many whole turns as put it between the limits, see [`within`].
    fn within(&self, turn: f64) -> f64 {
        within(turn, self.range())
    }

    /// The ways from the value `from` to `to`: the shorter and the longer way round for a turn
    /// without limits, else those that stay within them.
    fn ways(&self, from: f64, to: f64) -> [f64; 2] {
        if !self.turns() || self.roll || self.tied {
            return [to; 2];
        }
        let short = nearest_turn(to, from);
        let long = short + if short > from { -TAU } else { TAU };
        let limited = self.limits.iter().any(|limit| limit.is_finite());
        match [short, long].map(|to| !limited || (self.holds(from) && self.holds(to))) {
            _ if (short - from).abs() <= SETTLED && (!limited || self.holds(short)) => [short; 2],
            [true, true] => [short, long],
            [true, false] => [short; 2],
            [false, true] => [long; 2],
            [false, false] => [to; 2],
        }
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
        let bodies = Bodies::of(built.jointed());
        let own = bodies.placed_by(instance)?;
        let of = bodies.drag(own)?;
        let loops = bodies.mechanism(&of, &bodies.left(own))?;
        let mechanism = loops.build();
        let body = *loops.bodies.get(&bodies.body(instance))?;
        let grab = Point3::from(grab);
        let point = mechanism.poses(&loops.values)[body].inverse() * grab;
        let axis = built.applied[own].axis;
        let off = axis.inverse() * grab;
        let group = built.jointed().group_of(instance);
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
                .map(|joint| JointValue::of(joint.id, joint.stored()))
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
        for (index, moving) in self.balls.iter().enumerate() {
            let ball = &self.mechanism.balls()[index];
            let turn = BallTurn {
                angle_deg: ball.angle.to_degrees(),
                ..moving.shown
            };
            let turn = BallTurn::near(&ball.turn(&self.pulled), &turn);
            if moving.beyond(&turn).is_none() {
                let ranges = moving.ranges(moving.held, &moving.start);
                self.mechanism.set_ball_ranges(index, ranges);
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
                moving.exact(BallTurn::near(&ball.turn(&values), &last))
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
