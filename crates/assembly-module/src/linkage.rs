//! The loops joints close in a built assembly, and dragging a part through them.

#![allow(
    clippy::suboptimal_flops,
    reason = "`mul_add` rounds once or twice depending on the platform"
)]

use crate::build::{AppliedJoint, BuiltAssembly};
use crate::joint::{JointKind, Limits};
use crate::mechanism::{nearest_turn, Closing, Link, Mechanism, Memory, On, Pull, Tie, Unknown};
use crate::motion_link::LinkedMotion;
use crate::number::Number;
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

    /// The joints with the instance each places in the finished groups, which a later joint may
    /// have hung on the other side of an earlier one.
    pub fn hung(&self) -> Vec<(Uuid, Option<Uuid>)> {
        let mut moves = self.moves.to_vec();
        let mut held: BTreeSet<Uuid> = (self.stands.iter())
            .filter(|stand| stand.grounded || !self.joined.contains_key(&stand.id))
            .map(|stand| stand.id)
            .collect();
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
        moves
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

/// How far a joint has turned and slid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointValue {
    pub joint: Uuid,
    pub angle_deg: f64,
    /// Shift along the joint axis in millimeters.
    pub offset: f64,
}

impl JointValue {
    /// The offset, or the angle for every other `number`.
    #[must_use]
    pub const fn get(&self, number: Number) -> f64 {
        match number {
            Number::Offset => self.offset,
            Number::Angle | Number::Position(_) | Number::Rotation(_) => self.angle_deg,
        }
    }
}

/// A joint the build left beyond a limit, until a drag brings it back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beyond {
    pub joint: Uuid,
    /// Whether its angle is beyond the limit, else its offset.
    pub turns: bool,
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
    let across = Translation3::from(constraint.rest.translation.vector - along);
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
            * across
            * constraint.axis
            * Isometry3::from_parts(Translation3::new(0.0, 0.0, slid), turned),
        constraint.axis.inverse() * constraint.facing * constraint.frames[0].inverse(),
    ]
}

/// The turn in radians and the slide in millimeters at which `joint` stands with its parts at
/// `poses`, whole turns as stored.
fn measured(joint: &AppliedJoint, [first, second]: [Isometry3<f64>; 2]) -> [f64; 2] {
    let [before, after] = sides(joint);
    let motion = (second * before).inverse() * first * after.inverse();
    let turn = 2.0 * math::atan2(motion.rotation.k, motion.rotation.w);
    [
        nearest_turn(
            turn,
            joint.counted_deg.unwrap_or(joint.angle_deg).to_radians(),
        ),
        motion.translation.z,
    ]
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
            placed_by,
            merged: HashMap::new(),
            loops: Vec::new(),
        };
        for stand in parts.stands.iter().filter(|stand| stand.grounded) {
            bodies.merged.insert(stand.id, None);
        }
        for stand in parts.stands {
            bodies.merge(stand.id);
        }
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

    /// Finds the body of `part` and of the parts Rigid joints hang it on.
    fn merge(&mut self, part: Uuid) {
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

    /// The body `joint` hangs the body it places on.
    fn parent(&self, joint: usize) -> Body {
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

    fn pose(&self, part: Uuid) -> Isometry3<f64> {
        self.poses[&part]
    }

    /// The turn in radians and the slide in millimeters at which `joint` stands, whole turns as
    /// stored or as two limits ask for.
    fn measured(&self, joint: &AppliedJoint) -> [f64; 2] {
        let [turn, slide] = measured(joint, joint.parts().map(|part| self.pose(part)));
        if joint.counted_deg.is_some() {
            return [turn, slide];
        }
        [Moving::new(0, joint, true).within(turn), slide]
    }

    /// Whether the built parts leave `joint` at its stored angle and offset.
    pub fn stands_as_stored(&self, joint: &AppliedJoint) -> bool {
        [Number::Angle, Number::Offset]
            .into_iter()
            .all(|number| self.number_as_stored(joint, number))
    }

    /// Whether the built parts leave this `number` of `joint` as stored.
    pub fn number_as_stored(&self, joint: &AppliedJoint, number: Number) -> bool {
        let stored = JointValue {
            joint: joint.id,
            angle_deg: joint.angle_deg,
            offset: joint.offset,
        };
        (self.value(joint).get(number) - stored.get(number)).abs() < STORED
    }

    /// The angle and offset at which `joint` stands, those it does not leave free as stored.
    pub fn value(&self, joint: &AppliedJoint) -> JointValue {
        let [turn, slide] = self.measured(joint);
        JointValue {
            joint: joint.id,
            angle_deg: if joint.kind().turns() {
                turn.to_degrees()
            } else {
                joint.angle_deg
            },
            offset: if joint.kind().slides() {
                slide
            } else {
                joint.offset
            },
        }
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
        let at = self.value(joint);
        let within = |limits: Limits, value: f64| (limits.clamp(value) - value).abs() < STORED;
        (!joint.kind().turns() || within(joint.limits.angle, at.angle_deg))
            && (!joint.kind().slides() || within(joint.limits.offset, at.offset))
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
        let loops = self.mechanism(of, &|_, _| false);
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
        let loops = self.mechanism(of, &|_, _| false);
        let beside = BESIDE.min(tried / loops.moving.len().max(1));
        let given: Vec<f64> = (loops.moving.iter())
            .map(|moving| {
                let [low, high] = moving.range();
                moving.solved(moving.stored).max(low).min(high)
            })
            .collect();
        let mut stood = loops.build().measured(&self.stood(&loops, &given, before));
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
        let holding = |holds: &[bool]| {
            let unknowns = (loops.unknowns.iter().zip(&loops.moving).zip(holds))
                .map(|((unknown, moving), held)| {
                    let held = *held;
                    let range = if held {
                        [f64::NEG_INFINITY, f64::INFINITY]
                    } else {
                        moving.range()
                    };
                    Unknown {
                        range,
                        held,
                        ..unknown.clone()
                    }
                })
                .collect();
            Mechanism::new(
                loops.links.clone(),
                unknowns,
                loops.closings.clone(),
                loops.size,
            )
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
                let turned = turned.filter(|(moving, _)| moving.turns && !of.ties.is_empty());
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
        let bound: Vec<bool> = (moving.iter())
            .map(|m| m.places && self.bound(m.joint, m.turns))
            .collect();
        let mut positions: Vec<usize> = (0..moving.len())
            .filter(|index| {
                let moving = &moving[*index];
                let number = (self.parts.applied[moving.joint].id, moving.number());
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
            (edited.before).is_none_or(|stood| stood.get(value.number()) != value.stored)
        };
        let mut own = moving.iter().filter(|m| m.joint == value.joint);
        !value.tied || changed(value) || !own.any(|m| m.tied && changed(m))
    }

    /// Where the joints of `loops` stood `before`, those the build moves at the numbers `given`.
    fn stood(&self, loops: &LoopMechanism, given: &[f64], before: Before<'_>) -> Vec<f64> {
        (loops.moving.iter().zip(given))
            .map(|(moving, given)| {
                let joint = &self.parts.applied[moving.joint];
                if !moving.places {
                    return *given;
                }
                let edited = before.edited.iter().find(|e| e.joint == joint.id);
                if let Some(stood) = edited.and_then(|edited| edited.before) {
                    return moving.solved(if moving.turns {
                        stood.angle_deg
                    } else {
                        stood.offset
                    });
                }
                if !self.bound(moving.joint, moving.turns) {
                    return *given;
                }
                let poses = joint.parts().map(|part| (part, before.placements[&part]));
                if joint.constraint.holds(&poses.into()) {
                    let [turn, slide] = measured(joint, poses.map(|(_, pose)| pose));
                    if moving.turns {
                        moving.within(turn)
                    } else {
                        slide
                    }
                } else {
                    *given
                }
            })
            .collect()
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

    /// Whether an expression gives the angle, or the offset, of the applied `joint`.
    fn bound(&self, joint: usize, turns: bool) -> bool {
        self.parts.applied[joint].bound[usize::from(!turns)]
    }

    /// Whether a drag of the body the applied joint `own` places leaves another joint's number to its expression.
    fn left(&self, own: usize) -> impl Fn(usize, bool) -> bool + '_ {
        move |joint, turns| joint != own && self.bound(joint, turns)
    }

    /// Whether the applied joint `index` closes a loop, where its angle and offset place nothing.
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

    /// The loops as a mechanism with where its joints stand. The angle or offset of an applied
    /// joint that `holds` names keeps its value, unless the loops already pushed it off or it
    /// closes a loop.
    fn mechanism(&self, of: &Loop, holds: &dyn Fn(usize, bool) -> bool) -> LoopMechanism {
        let root = of.links.first().and_then(|j| self.parent(*j));
        let mut index = HashMap::from([(root, 0)]);
        let mut links = Vec::new();
        for joint in &of.links {
            let applied = &self.parts.applied[*joint];
            let placed = self.parts.moves[*joint]
                .1
                .expect("the links of a loop are the joints that place a part");
            let [first, _] = applied.parts();
            let [before, after] = sides(applied);
            let on = applied.other(placed);
            let (parent, _) = self.carrier(&index, on);
            let on = self.within(&index, on);
            index.insert(self.body(placed), links.len() + 1);
            let own = self.within(&index, placed).inverse();
            let (before, after) = if placed == first {
                (on * before, after * own)
            } else {
                (
                    on * after.inverse() * reversed(),
                    reversed() * before.inverse() * own,
                )
            };
            links.push(Link {
                parent,
                before,
                after,
            });
        }
        let closings: Vec<Closing> = of
            .closings
            .iter()
            .map(|joint| {
                let applied = &self.parts.applied[*joint];
                let parts = applied.parts();
                let [before, after] = sides(applied);
                Closing {
                    bodies: parts.map(|part| self.carrier(&index, part).0),
                    frames: [
                        self.within(&index, parts[0]) * after.inverse(),
                        self.within(&index, parts[1]) * before,
                    ],
                }
            })
            .collect();
        let mut unknowns = Vec::new();
        let mut values = Vec::new();
        let mut moving = Vec::new();
        let on = (of.links.iter().enumerate())
            .map(|(i, joint)| (On::Link(i), *joint))
            .chain((of.closings.iter().enumerate()).map(|(i, joint)| (On::Closing(i), *joint)));
        for (on, joint) in on {
            let applied = &self.parts.applied[joint];
            let measured = self.measured(applied);
            for turns in [true, false] {
                let free = if turns {
                    applied.kind().turns()
                } else {
                    applied.kind().slides()
                };
                if !free {
                    continue;
                }
                let places = !self.closes(joint);
                let value = Moving {
                    places,
                    kept: self.bound(joint, turns) && !places,
                    tied: (of.ties.iter()).any(|tie| self.drives(*tie, joint, turns)),
                    ..Moving::new(joint, applied, turns)
                };
                let at = value.settled(measured[usize::from(!turns)]);
                let [low, high] = value.range();
                unknowns.push(Unknown {
                    on,
                    turns,
                    // A loop closed beyond a limit goes no farther.
                    range: [low.min(at), high.max(at)],
                    held: places && holds(joint, turns) && value.is_stored(at),
                });
                values.push(at);
                moving.push(value);
            }
        }
        let ties = (of.ties.iter())
            .map(|tie| self.tie_of(*tie, &moving))
            .map(|tie| tie.expect("the build applies only links of motions its joints leave free"))
            .collect();
        LoopMechanism {
            size: self.size(of),
            ties,
            links,
            closings,
            unknowns,
            values,
            moving,
            bodies: index,
        }
    }

    /// Whether the motion link `link` moves the angle, or the offset, of the applied `joint`.
    fn drives(&self, link: usize, joint: usize, turns: bool) -> bool {
        let id = self.parts.applied[joint].id;
        let motion = &self.parts.links[link].motion;
        (motion.sides.iter().flatten())
            .any(|side| side.joint == id && (side.number == Number::Angle) == turns)
    }

    /// The motion link `link` between two of the values `moving`.
    fn tie_of(&self, link: usize, moving: &[Moving]) -> Option<Tie> {
        let motion = &self.parts.links[link].motion;
        let joints = self.parts.linked(link)?;
        let sides = motion.both()?;
        let mut unknowns = [0; 2];
        for (side, unknown) in unknowns.iter_mut().enumerate() {
            let turns = sides[side].number == Number::Angle;
            *unknown = (moving.iter()).position(|m| m.joint == joints[side] && m.turns == turns)?;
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
        let loops = self.mechanism(of, &self.left(own));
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

/// The angle or offset of a joint that moves in a loop, in radians or millimeters and as stored.
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)]
struct Moving {
    /// The applied joint.
    joint: usize,
    turns: bool,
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
}

impl Moving {
    fn new(joint: usize, applied: &AppliedJoint, turns: bool) -> Self {
        let (stored, limits) = if turns {
            (applied.angle_deg, applied.limits.angle)
        } else {
            (applied.offset, applied.limits.offset)
        };
        Self {
            joint,
            turns,
            stored,
            limits: [
                limits.min.unwrap_or(f64::NEG_INFINITY),
                limits.max.unwrap_or(f64::INFINITY),
            ],
            places: true,
            kept: false,
            tied: false,
            snapped: None,
        }
    }

    const fn number(&self) -> Number {
        if self.turns {
            Number::Angle
        } else {
            Number::Offset
        }
    }

    /// Whether `value` lies within the limits.
    fn holds(&self, value: f64) -> bool {
        let [low, high] = self.range();
        low <= value && value <= high
    }

    /// `turn` with as many whole turns as put it between the limits, itself where none do. Beyond
    /// a single limit it stays, as whole turns the other way always end within that.
    fn within(&self, turn: f64) -> f64 {
        if !self.limits.iter().all(|limit| limit.is_finite()) {
            return turn;
        }
        ([0.0, TAU, -TAU].into_iter().map(|whole| turn + whole))
            .find(|turn| self.holds(*turn))
            .unwrap_or(turn)
    }

    /// The ways from the value `from` to `to`: the shorter and the longer way round for a turn
    /// without limits, else those that stay within them.
    fn ways(&self, from: f64, to: f64) -> [f64; 2] {
        if !self.turns || self.tied {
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

    const fn solved(&self, stored: f64) -> f64 {
        if self.turns {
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
                if self.turns {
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
        let loops = bodies.mechanism(&of, &bodies.left(own));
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
                .map(|joint| JointValue {
                    joint: joint.id,
                    angle_deg: joint.angle_deg,
                    offset: joint.offset,
                })
                .collect(),
            moving: loops.moving,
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
                turns: moving.turns,
                above,
                limit: moving.limits[usize::from(above)],
            }
        });
        self.shown = if back || beyond.is_some() {
            self.start.clone()
        } else {
            values
        };
    }

    /// Moves the dragged part's own joint to `value`, the others with it, where the loops can
    /// follow. Values it gives as `None` are left as the last pull put them, as is everything while
    /// a joint stands beyond a limit, which only a pull brings back.
    pub fn snap(&mut self, angle_deg: Option<f64>, offset: Option<f64>) {
        if self.beyond.is_some() {
            return;
        }
        let mut kept = Vec::new();
        let mut values = self.pulled.clone();
        for (turns, to) in [(true, angle_deg), (false, offset)] {
            let own = self
                .moving
                .iter()
                .position(|m| m.joint == self.own && m.turns == turns);
            let (Some(unknown), Some(to)) = (own, to) else {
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
                let to = if moving.turns {
                    &mut value.angle_deg
                } else {
                    &mut value.offset
                };
                *to = moving.to_store(*at);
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
