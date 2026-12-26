//! Closing loops where all joints of an assembly are solved together, and which joints keep one
//! from closing.

use crate::build::{AppliedJoint, JointError};
use crate::joint::{JointLimits, Limits};
use crate::linkage::{AppliedLink, Before, Bodies, Closed, Jointed};
use crate::motion_link::LinkError;
use crate::number::Number;
use nalgebra::{Translation3, UnitQuaternion, Vector3};
use std::collections::{BTreeSet, HashMap};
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

/// Why a loop doesn't close or a motion link doesn't hold.
#[derive(Debug, Clone)]
pub enum Failure {
    /// It closes only beyond these limits.
    Limits(String),
    /// It would close with the snaps of its joint elsewhere along the axis or the other way round.
    Apart(String),
    /// The joint would move `part`, which the pattern of this name follows.
    Followed { part: Uuid, pattern: String },
    /// These joints keep it open, `None` when they are too many to search.
    Conflict(Option<String>),
}

impl Failure {
    /// The error of a joint that does not close its loop, `holding` its parts where the search
    /// names no joint.
    pub fn of_joint(self, holding: String) -> JointError {
        match self {
            Self::Limits(limits) => JointError::Limits(limits),
            Self::Apart(how) => JointError::Apart(how),
            Self::Followed { part, pattern } => JointError::Followed { part, pattern },
            Self::Conflict(joints) => JointError::Conflict(joints.unwrap_or(holding)),
        }
    }

    pub fn of_link(self) -> LinkError {
        match self {
            Self::Limits(limits) => LinkError::Limits(limits),
            // Only a joint has snaps to move.
            Self::Apart(how) => LinkError::Conflict(how),
            Self::Followed { pattern, .. } => LinkError::Conflict(pattern),
            Self::Conflict(joints) => {
                LinkError::Conflict(joints.unwrap_or_else(|| "the joints around it".into()))
            }
        }
    }
}

/// Where the parts that move go so that the joint applied last, which closes a loop, holds with
/// all others, see [`Bodies::closed`].
pub fn close(parts: Jointed<'_>, before: Before<'_>) -> Option<Closed> {
    let last = parts.applied.len() - 1;
    let bodies = Bodies::of(parts);
    if bodies.holds(last) {
        return Some(Closed::default());
    }
    bodies.closed(last, before, TRIED)
}

/// Where the parts that move go so that the last motion link holds with all joints and the links
/// before it, `None` when they can't or it keeps its own joints from moving.
pub fn link(parts: Jointed<'_>, before: Before<'_>) -> Option<Closed> {
    links(parts, before, TRIED)
}

fn links(parts: Jointed<'_>, before: Before<'_>, tried: usize) -> Option<Closed> {
    let last = parts.links.len() - 1;
    let bodies = Bodies::of(parts);
    let goes = if bodies.link_holds(last) {
        Closed::default()
    } else {
        bodies.closed_loops(bodies.tied(last)?, before, tried)?
    };
    let mut stands = parts.stands.to_vec();
    for stand in &mut stands {
        if let Some(place) = goes.places.get(&stand.id) {
            stand.placement = *place;
        }
    }
    let mut applied = parts.applied.to_vec();
    for (joint, angle) in &goes.angles {
        if let Some(applied) = applied.iter_mut().find(|j| j.id == *joint) {
            applied.counted_deg = Some(*angle);
        }
    }
    let there = Jointed {
        stands: &stands,
        applied: &applied,
        ..parts
    };
    (!Bodies::of(there).link_jams(last)).then_some(goes)
}

/// Why the last motion link can't hold.
pub fn why_loose(parts: Jointed<'_>, before: Before<'_>) -> Failure {
    let last = parts.links.len() - 1;
    let bodies = Bodies::of(parts);
    let Some(of) = bodies.tied(last) else {
        return Failure::Conflict(None);
    };
    let holds = |lifted: &[usize], tried| {
        let mut applied = parts.applied.to_vec();
        for index in lifted {
            applied[*index].limits = JointLimits::default();
        }
        let applied = &applied;
        links(Jointed { applied, ..parts }, before, tried).is_some()
    };
    if let Some(limited) = lifted(parts, of.joints(), holds) {
        let limited = named(parts, &limited).unwrap_or_default();
        return Failure::Limits(format!("the limits of {limited}"));
    }
    let own = parts.linked(last).unwrap_or_default();
    let around: BTreeSet<usize> = (of.closings().iter())
        .flat_map(|closing| bodies.around(*closing).into_iter().chain([*closing]))
        .filter(|joint| !own.contains(joint))
        .collect();
    let others: Vec<usize> = of.ties().iter().copied().filter(|t| *t != last).collect();
    if around.len() + others.len() > MOST_SEARCHED {
        return Failure::Conflict(None);
    }
    // The links after the joints, as in the panel.
    let offset = parts.applied.len();
    let mut fighting: Vec<usize> = (around.into_iter())
        .chain(others.into_iter().map(|link| offset + link))
        .collect();
    for item in fighting.clone() {
        let fewer: Vec<usize> = fighting.iter().copied().filter(|i| *i != item).collect();
        let joints = (0..offset).filter(|j| !of.has(*j) || own.contains(j) || fewer.contains(j));
        let ties = (0..last).filter(|link| fewer.contains(&(offset + link)));
        if !Subset::of(parts, joints)
            .with_links(ties.chain([last]))
            .last_link_holds(before)
        {
            fighting = fewer;
        }
    }
    Failure::Conflict(named(parts, &fighting))
}

/// Why the joint applied last can't [`close`] its loop.
pub fn why_open(parts: Jointed<'_>, before: Before<'_>) -> Failure {
    let last = parts.applied.len() - 1;
    let bodies = Bodies::of(parts);
    let mut around = bodies.around(last);
    let of = bodies.loops.iter().find(|l| l.closings().contains(&last));
    let ties = of.map_or(&[][..], |of| of.ties());
    if let Some(of) = of.filter(|_| !ties.is_empty()) {
        let linked = of.closings().iter().flat_map(|joint| bodies.around(*joint));
        around.extend(linked.chain(of.joints()));
        around.sort_unstable();
        around.dedup();
        around.retain(|joint| *joint != last);
    }
    (limits(parts, &around, before).map(Failure::Limits))
        .or_else(|| apart(parts, before).map(Failure::Apart))
        .unwrap_or_else(|| Failure::Conflict(conflict(parts, ties, &around, before)))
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
        let part = parts.stand(constraint.parts[i]);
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
fn limits(parts: Jointed<'_>, around: &[usize], before: Before<'_>) -> Option<String> {
    let last = parts.applied.len() - 1;
    let without = |lifted: &[usize], tried| {
        let mut applied = parts.applied.to_vec();
        for index in lifted {
            applied[*index].limits = JointLimits::default();
        }
        let applied = &applied;
        closes(Jointed { applied, ..parts }, before, tried)
    };
    let mut lifted = lifted(parts, around.iter().copied().chain([last]), without)?;
    let own = lifted.contains(&last);
    lifted.retain(|index| *index != last);
    let others = named(parts, &lifted);
    Some(match (own, others) {
        (true, None) => "its own limits".into(),
        (true, Some(others)) => format!("its own limits and those of {others}"),
        (false, others) => format!("the limits of {}", others.unwrap_or_default()),
    })
}

/// Those of `joints` whose limits have to be lifted so that all holds `without` them, `None` when
/// it does not then either.
fn lifted(
    parts: Jointed<'_>,
    joints: impl Iterator<Item = usize>,
    without: impl Fn(&[usize], usize) -> bool,
) -> Option<Vec<usize>> {
    let limited = |joint: &AppliedJoint| {
        (Number::JOINT.into_iter().zip(joint.limits()))
            .any(|(number, limits)| joint.kind().leaves(number) && limits != Limits::default())
    };
    let mut lifted: Vec<usize> = joints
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
    Some(lifted)
}

/// The motion links of `ties` and the joints of those `around` its loops that the joint applied
/// last can't hold with, none of which can be left out. Found by dropping one after the other, so
/// another choice may have fewer.
fn conflict(
    parts: Jointed<'_>,
    ties: &[usize],
    around: &[usize],
    before: Before<'_>,
) -> Option<String> {
    if ties.len() + around.len() > MOST_SEARCHED {
        return None;
    }
    let offset = parts.applied.len();
    let mut fighting: Vec<usize> = (ties.iter().map(|link| offset + link))
        .chain(around.iter().copied())
        .collect();
    for item in fighting.clone() {
        let fewer: Vec<usize> = fighting.iter().copied().filter(|i| *i != item).collect();
        let joints = fewer.iter().copied().filter(|item| *item < offset);
        let links = fewer.iter().filter_map(|item| item.checked_sub(offset));
        if !Subset::of(parts, joints.chain([offset - 1]))
            .with_links(links)
            .last_holds(before)
        {
            fighting = fewer;
        }
    }
    named(parts, &fighting)
}

/// "Rigid 1", "Rigid 1 and Rigid 3" or "Rigid 1, Rigid 3 and 2 more", `None` without a joint.
/// The indices of motion links go on after those of the joints.
fn named(parts: Jointed<'_>, items: &[usize]) -> Option<String> {
    let mut listed: Vec<String> = (items.iter())
        .map(|index| {
            let joint = parts.applied.get(*index).map(|joint| &joint.name);
            let name = joint.unwrap_or_else(|| &parts.links[index - parts.applied.len()].name);
            name.clone()
        })
        .collect();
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
    links: Vec<AppliedLink>,
}

impl<'a> Subset<'a> {
    fn of(whole: Jointed<'a>, joints: impl IntoIterator<Item = usize>) -> Self {
        let mut subset = Self {
            whole,
            applied: Vec::new(),
            moves: Vec::new(),
            joined: HashMap::new(),
            links: Vec::new(),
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
            stands: self.whole.stands,
            applied: &self.applied,
            moves: &self.moves,
            joined: &self.joined,
            links: &self.links,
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

    fn with_links(mut self, links: impl IntoIterator<Item = usize>) -> Self {
        (self.links).extend(links.into_iter().map(|link| self.whole.links[link].clone()));
        self
    }

    /// Whether the last motion link can hold with the others and the joints.
    fn last_link_holds(&self, before: Before<'_>) -> bool {
        links(self.jointed(), before, TRIED_TO_NAME).is_some()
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
