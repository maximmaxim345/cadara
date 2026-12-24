//! Closing loops where all joints of an assembly are solved together, and which joints keep one
//! from closing.

use crate::build::AppliedJoint;
use crate::joint::{JointLimits, Limits};
use crate::linkage::{Before, Bodies, Jointed};
use crate::number::Number;
use nalgebra::Isometry3;
use std::collections::HashMap;
use uuid::Uuid;

/// How many joint values the starts beside where its parts stand have in all that closing a loop
/// tries. The more joints a loop has the more ways it finds to close, and the longer each try takes.
const TRIED: usize = 64;
/// As [`TRIED`], for each of the many tries that find the joints to name.
const TRIED_TO_NAME: usize = 12;
/// The most joints around a loop whose conflict is searched, each costing a try to close it.
const MOST_SEARCHED: usize = 30;
/// The most joints a message names one by one.
const MOST_NAMED: usize = 3;

/// Why a loop doesn't close.
pub enum Failure {
    /// It closes only beyond these limits.
    Limits(String),
    /// These joints keep it open, `None` when they are too many to search.
    Conflict(Option<String>),
}

/// Where the parts that move go so that the joint applied last, which closes a loop, holds with
/// all others, see [`Bodies::closed`].
pub fn close(parts: Jointed<'_>, before: Before<'_>) -> Option<HashMap<Uuid, Isometry3<f64>>> {
    let last = parts.applied.len() - 1;
    let bodies = Bodies::of(parts);
    if bodies.holds(last) {
        return Some(HashMap::new());
    }
    bodies.closed(last, before, TRIED)
}

/// Why the joint applied last can't [`close`] its loop.
pub fn why_open(parts: Jointed<'_>, names: &[String], before: Before<'_>) -> Failure {
    let around = Bodies::of(parts).around(parts.applied.len() - 1);
    limits(parts, &around, names, before).map_or_else(
        || Failure::Conflict(conflict(parts, &around, names, before)),
        Failure::Limits,
    )
}

/// Whether the joint applied last holds, or can.
fn closes(parts: Jointed<'_>, before: Before<'_>, tried: usize) -> bool {
    let last = parts.applied.len() - 1;
    let bodies = Bodies::of(parts);
    bodies.holds(last) || bodies.closed(last, before, tried).is_some()
}

/// The limits the joint applied last can't hold with, of itself and of those `around` its loops,
/// `None` when it holds with no limits either.
fn limits(
    parts: Jointed<'_>,
    around: &[usize],
    names: &[String],
    before: Before<'_>,
) -> Option<String> {
    let last = parts.applied.len() - 1;
    let without = |lifted: &[usize], tried| {
        let mut applied = parts.applied.to_vec();
        for index in lifted {
            applied[*index].limits = JointLimits::default();
        }
        let applied = &applied;
        closes(Jointed { applied, ..parts }, before, tried)
    };
    let limited = |joint: &AppliedJoint| {
        (Number::JOINT.into_iter().zip(joint.limits()))
            .any(|(number, limits)| joint.kind().leaves(number) && limits != Limits::default())
    };
    let mut lifted: Vec<usize> = (around.iter().copied().chain([last]))
        .filter(|index| limited(&parts.applied[*index]))
        .collect();
    if lifted.is_empty() || !without(&lifted, TRIED) {
        return None;
    }
    for index in lifted.clone() {
        let fewer: Vec<usize> = lifted.iter().copied().filter(|i| *i != index).collect();
        if without(&fewer, TRIED_TO_NAME) {
            lifted = fewer;
        }
    }
    let own = lifted.contains(&last);
    lifted.retain(|index| *index != last);
    let others = named(&lifted, names);
    Some(match (own, others) {
        (true, None) => "its own limits".into(),
        (true, Some(others)) => format!("its own limits and those of {others}"),
        (false, others) => format!("the limits of {}", others.unwrap_or_default()),
    })
}

/// Joints of those `around` its loops the joint applied last can't hold with, none of which can be
/// left out. Found by dropping one after the other, so another choice may have fewer.
fn conflict(
    parts: Jointed<'_>,
    around: &[usize],
    names: &[String],
    before: Before<'_>,
) -> Option<String> {
    if around.len() > MOST_SEARCHED {
        return None;
    }
    let last = parts.applied.len() - 1;
    let mut fighting = around.to_vec();
    for index in around {
        let fewer: Vec<usize> = fighting.iter().copied().filter(|i| i != index).collect();
        if !Subset::of(parts, fewer.iter().copied().chain([last])).last_holds(before) {
            fighting = fewer;
        }
    }
    named(&fighting, names)
}

/// "Rigid 1", "Rigid 1 and Rigid 3" or "Rigid 1, Rigid 3 and 2 more", `None` without a joint.
fn named(joints: &[usize], names: &[String]) -> Option<String> {
    let mut listed: Vec<String> = joints.iter().map(|index| names[*index].clone()).collect();
    if listed.len() > MOST_NAMED {
        let more = listed.len() + 1 - MOST_NAMED;
        listed.truncate(MOST_NAMED - 1);
        listed.push(format!("{more} more"));
    }
    let last = listed.pop()?;
    if listed.is_empty() {
        return Some(last);
    }
    Some(format!("{} and {last}", listed.join(", ")))
}

/// Some of the joints without their limits, holding the parts where they stand.
struct Subset<'a> {
    whole: Jointed<'a>,
    applied: Vec<AppliedJoint>,
    moves: Vec<(Uuid, Option<Uuid>)>,
    joined: HashMap<Uuid, Uuid>,
}

impl<'a> Subset<'a> {
    fn of(whole: Jointed<'a>, joints: impl IntoIterator<Item = usize>) -> Self {
        let mut subset = Self {
            whole,
            applied: Vec::new(),
            moves: Vec::new(),
            joined: HashMap::new(),
        };
        for index in joints {
            subset.add(AppliedJoint {
                limits: JointLimits::default(),
                bound: [false; 6],
                ..whole.applied[index].clone()
            });
        }
        subset.moves = subset.jointed().hung();
        subset
    }

    fn jointed(&self) -> Jointed<'_> {
        Jointed {
            occurrences: self.whole.occurrences,
            applied: &self.applied,
            moves: &self.moves,
            joined: &self.joined,
            copies: self.whole.copies,
        }
    }

    fn add(&mut self, joint: AppliedJoint) {
        let parts = joint.parts();
        let [first, second] = parts.map(|part| self.jointed().group_of(part));
        let [first_grounded, second_grounded] =
            [first, second].map(|group| self.jointed().group_grounded(group));
        let hangs = first != second && !(first_grounded && second_grounded);
        if first_grounded && first != second {
            self.joined.insert(second, first);
        } else if first != second {
            self.joined.insert(first, second);
        }
        let placed = hangs.then_some(parts[usize::from(first_grounded)]);
        self.moves.push((joint.id, placed));
        self.applied.push(joint);
    }

    /// Whether the last joint can hold with the others.
    fn last_holds(&self, before: Before<'_>) -> bool {
        let places = self
            .moves
            .last()
            .is_some_and(|(_, placed)| placed.is_some());
        places || closes(self.jointed(), before, TRIED_TO_NAME)
    }
}
