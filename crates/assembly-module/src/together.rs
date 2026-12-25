//! Closing loops where all joints of an assembly are solved together, and which joints keep one
//! from closing.

use crate::build::AppliedJoint;
use crate::joint::{JointLimits, Limits};
use crate::linkage::{Before, Bodies, Jointed};
use crate::number::Number;
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use std::collections::HashMap;
use std::f64::consts::PI;
use uuid::Uuid;

/// How many joint values the starts beside where its parts stand have in all that closing a loop
/// tries. The more joints a loop has the more ways it finds to close, and the longer each try takes.
const TRIED: usize = 64;
/// As [`TRIED`], for each of the many tries that find the joints to name.
const TRIED_TO_NAME: usize = 12;
/// The most joints around a loop whose conflict is searched, each costing a try to close it.
const MOST_SEARCHED: usize = 30;
/// The least distance in millimeters a message says the snaps of a joint are apart.
const LEAST_APART: f64 = 1e-3;
/// The most joints a message names one by one.
const MOST_NAMED: usize = 3;

/// Why a loop doesn't close.
pub enum Failure {
    /// It closes only beyond these limits.
    Limits(String),
    /// It would close with the snaps of its joint elsewhere along the axis or the other way round.
    Apart(String),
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
    (limits(parts, &around, names, before).map(Failure::Limits))
        .or_else(|| apart(parts, before).map(Failure::Apart))
        .unwrap_or_else(|| Failure::Conflict(conflict(parts, &around, names, before)))
}

/// What keeps the snaps of the joint applied last apart although the others let it turn or slide,
/// `None` when it holds neither with its snaps shifted along its axis, or along the normal of the
/// second for a joint that slides, nor the other way round.
fn apart(parts: Jointed<'_>, before: Before<'_>) -> Option<String> {
    let last = parts.applied.last()?;
    let constraint = &last.constraint;
    let slides = last.kind().slides();
    // A Ball turns every way, so neither its axis nor a flip matters.
    if last.kind().swings() || !slides && !last.kind().turns() {
        return None;
    }
    let along = if slides {
        Vector3::z()
    } else {
        constraint.axis * Vector3::z()
    };
    let [first, second] = [0, 1].map(|i| {
        let part = parts.occurrence(constraint.parts[i]);
        part.map(|part| part.placement * constraint.frames[i])
    });
    let from = second?.inv_mul(&first?).translation.vector;
    let by = along.dot(&(from - constraint.rest.translation.vector));
    // Along the way it slides nothing keeps them apart.
    let across = !slides || (constraint.axis * Vector3::z()).cross(&along).norm() > 0.5;
    let shifted = across && by.abs() > LEAST_APART;
    let closes = |shift: bool, flip: bool| {
        let mut applied = parts.applied.to_vec();
        let constraint = &mut applied.last_mut().expect("it is the last one").constraint;
        if shift {
            constraint.frames[1] *= Translation3::from(along * by);
        }
        if flip {
            let half = UnitQuaternion::from_axis_angle(&Vector3::x_axis(), PI);
            constraint.facing = half * constraint.facing;
        }
        let applied = &applied;
        closes(Jointed { applied, ..parts }, before, TRIED_TO_NAME)
    };
    let to = millimeters(last.offset + by);
    let (shift, fix) = if shifted && closes(true, false) {
        let fix = if slides {
            "Move one of its parts".into()
        } else {
            format!("Set its offset to {to}")
        };
        (true, fix)
    } else if closes(false, true) {
        (false, "Flip it".into())
    } else if shifted && closes(true, true) {
        let fix = if slides {
            "Flip it and move one of its parts".into()
        } else {
            format!("Flip it and set its offset to {to}")
        };
        (true, fix)
    } else {
        return None;
    };
    Some(if shift {
        let along = if slides { "" } else { " along its axis" };
        let by = millimeters(by.abs());
        format!("The snaps of this joint stay {by} apart{along}. {fix}")
    } else {
        format!("This joint holds only the other way round. {fix}")
    })
}

/// "5 mm", rounded to a thousandth.
fn millimeters(value: f64) -> String {
    let rounded = (value * 1e3).round() / 1e3;
    // Not "-0".
    format!("{} mm", rounded + 0.0)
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
