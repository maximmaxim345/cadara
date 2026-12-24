//! Motion links: two joints whose angle or offset move together by a ratio, like gears, a rack
//! and its pinion or a lead screw.

use crate::assembly::Assembly;
use crate::joint::Joint;
use crate::number::Number;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// How far the values of a link may be off its ratio, in degrees or millimeters of the finer side.
const LINKED: f64 = 1e-6;

/// Two joints that move together: one moves [`LinkedValue::per`] while the other moves its own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MotionLink {
    pub id: Uuid,
    pub name: String,
    pub motion: LinkedMotion,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LinkedMotion {
    /// `None` until a joint is picked.
    pub sides: [Option<LinkedValue>; 2],
    /// Whether one value falls while the other grows.
    pub reversed: bool,
    /// The teeth of the two gears both numbers came from, `None` for typed ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teeth: Option<[u32; 2]>,
}

/// The angle or offset of a joint a link moves.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LinkedValue {
    pub joint: Uuid,
    /// The angle or the offset.
    pub number: Number,
    /// How far it moves while the other side moves by its own, in degrees or millimeters.
    pub per: f64,
    /// Where it stood when the other side stood at its own, whole turns counted.
    pub at: f64,
}

impl Eq for LinkedValue {}

impl Hash for LinkedValue {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.joint, self.number).hash(state);
        [self.per, self.at].map(f64::to_bits).hash(state);
    }
}

impl LinkedMotion {
    /// Both sides once both have a joint.
    #[must_use]
    pub fn both(&self) -> Option<[LinkedValue; 2]> {
        Some([self.sides[0]?, self.sides[1]?])
    }

    /// 1, or -1 when reversed.
    #[must_use]
    pub const fn sign(&self) -> f64 {
        if self.reversed {
            -1.0
        } else {
            1.0
        }
    }

    /// Where the other side of `side` is when that one is at `value`, `None` without both.
    #[must_use]
    #[allow(
        clippy::suboptimal_flops,
        reason = "`mul_add` rounds once or twice depending on the platform"
    )]
    pub fn follows(&self, side: usize, value: f64) -> Option<f64> {
        let sides = self.both()?;
        let (from, to) = (sides[side], sides[1 - side]);
        let moved = (value - from.at) / from.per * self.sign();
        Some(to.at + moved * to.per)
    }

    /// Whether the sides stand at `values` as linked.
    #[must_use]
    pub fn holds(&self, values: [f64; 2]) -> bool {
        // Rounding in the coarser side is many units of a much finer one.
        [0, 1].into_iter().any(|side| {
            self.follows(side, values[side])
                .is_some_and(|to| (to - values[1 - side]).abs() < LINKED)
        })
    }

    /// The same ratio with the sides linked where they stand at `values`.
    #[must_use]
    pub fn linked_at(mut self, values: [Option<f64>; 2]) -> Self {
        for (side, value) in self.sides.iter_mut().zip(values) {
            if let (Some(side), Some(value)) = (side, value) {
                side.at = value;
            }
        }
        self
    }
}

impl MotionLink {
    /// Whether it moves a number of `joint`.
    #[must_use]
    pub fn uses(&self, joint: Uuid) -> bool {
        self.motion.sides.iter().flatten().any(|s| s.joint == joint)
    }

    pub fn apply_change(&mut self, change: MotionLinkChange) {
        match change {
            MotionLinkChange::SetMotion(motion) => self.motion = motion,
            MotionLinkChange::Rename(name) => self.name = name,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MotionLinkChange {
    /// Sets the joints, their values and where they are linked at once, since each only means
    /// something with the others.
    SetMotion(LinkedMotion),
    Rename(String),
}

/// Why a motion link holds nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum LinkError {
    #[error(
        "This link holds nothing until all joints are solved together. \
         Choose Solve joints together in the menu of a joint."
    )]
    NotTogether,
    #[error("A joint this link uses is gone. Pick another one.")]
    MissingJoint,
    #[error("{0} holds nothing, so this link can't move it. Fix that joint first.")]
    FailedJoint(String),
    #[error("{0} does not turn. Pick another joint.")]
    NoAngle(String),
    #[error("{0} does not slide. Pick another joint.")]
    NoOffset(String),
    #[error("{0} turns every way, so it can't be linked. Pick another joint.")]
    Ball(String),
    #[error("{0} slides only across its axis, which can't be linked. Pick another joint.")]
    Across(String),
    #[error("Both sides are the same motion. Pick another joint for one of them.")]
    SameMotion,
    #[error("Both values must be above 0.")]
    Ratio,
    #[error("{0} is between two parts that are fixed to each other, so it can't move.")]
    Fixed(String),
    #[error("This link conflicts with {0}. Edit or delete one of them.")]
    Conflict(String),
    #[error("This link can't hold within {0}. Change them or delete this link.")]
    Limits(String),
}

impl Joint {
    /// The numbers a motion link can move, the angle first: those of a turn about the joint axis
    /// and a slide along it that the joint leaves free.
    #[must_use]
    pub fn motions(&self) -> Vec<Number> {
        let numbers = [Number::Angle, Number::Offset].into_iter();
        let links = |number: &Number| !self.kind.swings() && self.frees(*number);
        numbers.filter(links).collect()
    }
}

impl Assembly {
    /// The links that move a number of `joint`, in creation order.
    pub fn links_of(&self, joint: Uuid) -> impl Iterator<Item = &MotionLink> {
        self.motion_links()
            .iter()
            .filter(move |link| link.uses(joint))
    }

    #[must_use]
    pub fn motion_link(&self, id: Uuid) -> Option<&MotionLink> {
        self.motion_links().iter().find(|link| link.id == id)
    }
}
