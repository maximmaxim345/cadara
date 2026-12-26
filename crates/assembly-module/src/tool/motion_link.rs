//! The Motion link dialog without UI: its joints and the values that set their ratio, its default
//! name, the picks it refuses and what blocks its Accept.

use crate::assembly::{Assembly, AssemblyTransaction};
use crate::build::BuiltAssembly;
use crate::joint::{Joint, JointChange};
use crate::motion_link::{LinkedMotion, LinkedValue, MotionLink, MotionLinkChange};
use crate::number::{axis_index, Number, Numbered};
use crate::session::{AssemblyDraft, DraftItem, ItemDraft};
use crate::tool::joint::edit_joint;
use crate::tool::ItemTool;
use modeling_module::tool::sizes::Rounding;
use uuid::Uuid;

/// Why a motion link can't be added, or refuses a picked joint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkRefusal {
    /// The assembly was saved before all joints were solved together.
    NotTogether,
    /// The joints have fewer than two motions to link.
    NothingToLink,
    /// The same, and some are Ball joints.
    OnlyBalls,
    /// The joint, by its name, neither turns nor slides.
    Rigid(String),
    /// The joint, by its name, is a Ball, which has no one angle to link.
    Ball(String),
    /// The other side has the only motion of the joint, by its name.
    Taken(String),
}

impl LinkRefusal {
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::NotTogether => {
                "Choose Solve joints together in the menu of a joint first".to_string()
            }
            Self::NothingToLink => "Add two joints that turn or slide first".to_string(),
            Self::OnlyBalls => {
                "Add two joints that turn or slide first, a Ball can't be linked".to_string()
            }
            Self::Ball(name) => {
                format!("{name} turns every way, so it can't be linked. Pick another joint.")
            }
            Self::Rigid(name) => {
                format!("{name} does not move. Pick a joint that turns or slides.")
            }
            Self::Taken(name) => {
                format!("{name} is on the other side already. Pick another joint.")
            }
        }
    }

    /// Why no motion link can be added, short enough for one line of a menu.
    #[must_use]
    pub const fn note(&self) -> &'static str {
        match self {
            Self::NotTogether => "Solve joints together first",
            Self::NothingToLink => "Needs two joints that move",
            Self::OnlyBalls => "Needs two joints, not a Ball",
            Self::Ball(_) => "A Ball can't be linked",
            Self::Rigid(_) => "A Rigid joint does not move",
            Self::Taken(_) => "On the other side already",
        }
    }
}

/// What blocks Accept of a motion link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkBlocker {
    FirstJoint,
    SecondJoint,
    /// The build could not link the joints, which the dialog's status names.
    Failed,
}

impl LinkBlocker {
    /// The line under the dialog naming the pick it needs, empty when the status names the error.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::FirstJoint => "Pick the first joint.",
            Self::SecondJoint => "Pick the joint to link it to.",
            Self::Failed => "",
        }
    }
}

/// The teeth of the two gears a link turns, and whether its numbers are theirs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkTeeth {
    /// The numbers came from these teeth.
    Used([u32; 2]),
    /// The numbers were typed.
    Unused([u32; 2]),
    /// The numbers came from the teeth the gears had before.
    Changed { was: [u32; 2], now: [u32; 2] },
}

impl LinkTeeth {
    /// `None` unless both joints of `motion` turn a gear in `built`, or one slides a rack.
    #[must_use]
    #[allow(clippy::float_cmp, reason = "the same teeth give the same numbers")]
    pub fn of(motion: &LinkedMotion, built: &BuiltAssembly) -> Option<Self> {
        let pair = built.gear_pair(motion)?;
        let now = pair.teeth();
        // A rack moves by the module of its teeth too, which can change with the same number.
        let same = |now: LinkedMotion| {
            let pers = |motion: &LinkedMotion| motion.sides.map(|side| side.map(|side| side.per));
            pers(motion) == pers(&now)
        };
        Some(match motion.teeth {
            None => Self::Unused(now),
            Some(was) if was == now && same(pair.drives(motion.clone())) => Self::Used(now),
            Some(was) => Self::Changed { was, now },
        })
    }
}

/// A full turn, or a round length, which a newly picked joint moves.
const fn default_per(number: Number, rounding: Rounding) -> f64 {
    match number {
        Number::Offset => rounding.depth(),
        _ => 360.0,
    }
}

/// `Motion link N`, numbered past every link of `assembly` already named so.
#[must_use]
pub fn next_link_name(assembly: &Assembly) -> String {
    let number = |link: &MotionLink| link.name.strip_prefix("Motion link ")?.parse::<u32>().ok();
    let last = assembly.motion_links().iter().filter_map(number).max();
    format!("Motion link {}", last.unwrap_or(0) + 1)
}

impl<'a> ItemTool<'a> {
    const fn rounding(&self) -> Rounding {
        Rounding::of(self.assembly.units())
    }

    /// The motion link of the open Motion link dialog.
    #[must_use]
    pub const fn motion_link(&self) -> Option<&'a MotionLink> {
        match self.draft() {
            Some(AssemblyDraft {
                draft:
                    ItemDraft {
                        item: DraftItem::MotionLink(link),
                        ..
                    },
                ..
            }) => Some(link),
            _ => None,
        }
    }

    /// Why no motion link can be added, `None` when one can but for an open dialog.
    #[must_use]
    pub fn link_refusal(&self) -> Option<LinkRefusal> {
        let joints = self.assembly.joints();
        if joints.iter().map(|j| j.motions().len()).sum::<usize>() < 2 {
            Some(if joints.iter().any(|joint| joint.kind.swings()) {
                LinkRefusal::OnlyBalls
            } else {
                LinkRefusal::NothingToLink
            })
        } else if self.assembly.solves_together() {
            None
        } else {
            Some(LinkRefusal::NotTogether)
        }
    }

    /// Why `joint` can't start a motion link, `None` when it can but for an open dialog.
    #[must_use]
    pub fn link_refusal_of(&self, joint: Uuid) -> Option<LinkRefusal> {
        let ball = (self.assembly.joint(joint)).filter(|joint| joint.kind.swings());
        let ball = ball.map(|joint| LinkRefusal::Ball(joint.name.clone()));
        ball.or_else(|| self.link_refusal())
    }

    /// A new motion link of the first two of the joints `from` that move. `None` while a dialog
    /// is open or nothing can be linked.
    #[must_use]
    pub fn new_link(&self, from: &[Uuid], built: Option<&BuiltAssembly>) -> Option<MotionLink> {
        if self.draft().is_some() || self.link_refusal().is_some() {
            return None;
        }
        // One joint can move two of the selected parts.
        let twice = |index: &usize| !from[..*index].contains(&from[*index]);
        let mut moving = (0..from.len())
            .filter(twice)
            .filter_map(|index| self.assembly.joint(from[index]))
            .filter_map(|joint| linked(joint, None, self.rounding()));
        let motion = LinkedMotion {
            sides: [moving.next(), moving.next()],
            ..LinkedMotion::default()
        };
        Some(MotionLink {
            id: Uuid::new_v4(),
            name: next_link_name(self.assembly),
            motion: where_joints_stand(with_teeth(motion, built, self.rounding()), built),
        })
    }

    /// The committed motion link `id` to open in the dialog, `None` while a dialog is open.
    #[must_use]
    pub fn link_to_edit(&self, id: Uuid) -> Option<MotionLink> {
        if self.draft().is_some() {
            return None;
        }
        self.assembly.motion_link(id).cloned()
    }

    /// The edits putting `joint` on `side` of the drafted link, linked where the joints stand in
    /// `built`. It turns there where it can, and slides where the other side has its turn. A typed
    /// number stays.
    ///
    /// # Errors
    ///
    /// Refuses a Ball joint, and one without a motion the other side doesn't have.
    pub fn pick_linked(
        &self,
        side: usize,
        joint: Uuid,
        built: Option<&BuiltAssembly>,
    ) -> Result<Vec<AssemblyTransaction>, LinkRefusal> {
        let (Some(link), Some(joint)) = (self.motion_link(), self.assembly.joint(joint)) else {
            return Ok(Vec::new());
        };
        let other = link.motion.sides[1 - side].filter(|other| other.joint == joint.id);
        let Some(mut picked) = linked(joint, other.map(|other| other.number), self.rounding())
        else {
            let name = joint.name.clone();
            return Err(if joint.kind.swings() {
                LinkRefusal::Ball(name)
            } else if joint.motions().is_empty() {
                LinkRefusal::Rigid(name)
            } else {
                LinkRefusal::Taken(name)
            });
        };
        let had = link.motion.sides[side];
        if had.is_some_and(|had| had.joint == joint.id) {
            return Ok(Vec::new());
        }
        if let Some(had) = had.filter(|had| had.number == picked.number) {
            picked.per = had.per;
        }
        let mut motion = link.motion.clone();
        motion.sides[side] = Some(picked);
        Ok(with_motion(
            link,
            with_teeth(motion, built, self.rounding()),
            built,
        ))
    }

    /// The edits emptying `side` of the drafted link.
    #[must_use]
    pub fn clear_linked(&self, side: usize) -> Vec<AssemblyTransaction> {
        self.changed(None, |motion| {
            motion.sides[side] = None;
            *motion = with_teeth(std::mem::take(motion), None, self.rounding());
        })
    }

    /// The edits linking the angle or the offset, `number`, of the joint on `side`. Where the other
    /// side has that motion of the same joint, the sides swap theirs.
    #[must_use]
    pub fn with_linked_number(
        &self,
        side: usize,
        number: Number,
        built: Option<&BuiltAssembly>,
    ) -> Vec<AssemblyTransaction> {
        self.changed(built, |motion| {
            let [a, b] = [motion.sides[side], motion.sides[1 - side]];
            let taken = |a: LinkedValue, b: LinkedValue| (a.joint, number) == (b.joint, b.number);
            if a.zip(b).is_some_and(|(a, b)| taken(a, b)) {
                motion.sides.swap(0, 1);
            } else if let Some(of) = motion.sides[side].as_mut().filter(|of| of.number != number) {
                of.number = number;
                of.per = default_per(number, self.rounding());
                *motion = with_teeth(std::mem::take(motion), built, self.rounding());
            }
        })
    }

    /// The edits setting how far the joint on `side` moves while the other moves its own value.
    #[must_use]
    pub fn with_per(
        &self,
        side: usize,
        per: f64,
        built: Option<&BuiltAssembly>,
    ) -> Vec<AssemblyTransaction> {
        self.changed(built, |motion| {
            if let Some(side) = &mut motion.sides[side] {
                side.per = per;
                motion.teeth = None;
            }
        })
    }

    /// The edits turning the direction of the drafted link around.
    #[must_use]
    pub fn link_reversed(&self, built: Option<&BuiltAssembly>) -> Vec<AssemblyTransaction> {
        self.changed(built, |motion| motion.reversed = !motion.reversed)
    }

    /// The edits giving the drafted link the numbers of its gears' teeth. A link that had those of
    /// other teeth keeps its direction.
    #[must_use]
    pub fn with_teeth_used(&self, built: Option<&BuiltAssembly>) -> Vec<AssemblyTransaction> {
        self.motion_link()
            .and_then(|link| Some(with_motion(link, teeth_used(&link.motion, built?)?, built)))
            .unwrap_or_default()
    }

    /// The change giving the committed motion link `id` the numbers of its gears' new teeth,
    /// `None` while a dialog is open or when they didn't change.
    #[must_use]
    pub fn new_teeth(&self, id: Uuid, built: &BuiltAssembly) -> Option<AssemblyTransaction> {
        let link = self.link_to_edit(id)?;
        let Some(LinkTeeth::Changed { .. }) = LinkTeeth::of(&link.motion, built) else {
            return None;
        };
        with_motion(&link, teeth_used(&link.motion, built)?, Some(built)).pop()
    }

    /// The edits linking the drafted joints where the second gear's teeth lie in the middle of the
    /// first one's gaps, the shorter way that the limits of the second joint allow. The first
    /// stays where it stands.
    #[must_use]
    pub fn interlocked(&self, built: Option<&BuiltAssembly>) -> Vec<AssemblyTransaction> {
        let turned = |link: &MotionLink| {
            let built = built?;
            let mut motion = where_joints_stand(link.motion.clone(), Some(built));
            let turns = built.gear_pair(&motion)?.interlocking();
            let side = motion.sides[1].as_mut()?;
            let limits = self.assembly.joint(side.joint)?.limits;
            let limits = match side.number {
                Number::Offset => limits.offset,
                _ => limits.angle,
            };
            let within = |turn: &&f64| {
                let to = side.at + **turn;
                (limits.clamp(to) - to).abs() < 1e-9
            };
            side.at += turns.iter().find(within).or_else(|| turns.first())?;
            Some(AssemblyTransaction::EditMotionLink {
                id: link.id,
                change: MotionLinkChange::SetMotion(motion),
            })
        };
        self.motion_link().and_then(turned).into_iter().collect()
    }

    /// What `edits` of the drafted joint leave to do so that a link between its own angle and
    /// offset, one that holds in `built`, holds where they put it within the limits of both.
    pub(super) fn threaded(
        &self,
        edits: &[AssemblyTransaction],
        built: Option<&BuiltAssembly>,
    ) -> Vec<AssemblyTransaction> {
        self.thread(edits, built).unwrap_or_default()
    }

    #[allow(clippy::float_cmp, reason = "a value no limit held is the same")]
    fn thread(
        &self,
        edits: &[AssemblyTransaction],
        built: Option<&BuiltAssembly>,
    ) -> Option<Vec<AssemblyTransaction>> {
        let joint = self.joint()?;
        let fails = |link: &MotionLink| {
            built.is_some_and(|b| b.link_errors.iter().any(|(failed, _)| *failed == link.id))
        };
        let own = |link: &&MotionLink| {
            let sides = link.motion.both();
            sides.is_some_and(|sides| sides.iter().all(|s| s.joint == joint.id)) && !fails(link)
        };
        let mut links = self.assembly.motion_links().iter();
        let link = links
            .find(own)
            .filter(|_| self.assembly.solves_together())?;
        let along = |offset: &[f64; 3]| offset[axis_index(joint.axis)];
        let mut set = edits.iter().filter_map(|edit| match edit {
            AssemblyTransaction::EditJoint { change, .. } => match change {
                JointChange::SetAngle(angle) => Some((Number::Angle, *angle)),
                JointChange::SetOffset(offset) => Some((Number::Offset, along(offset))),
                _ => None,
            },
            _ => None,
        });
        let (number, value) = set.next().filter(|_| set.next().is_none())?;
        let side = (link.motion.both()?.iter()).position(|side| side.number == number)?;
        let other = link.motion.both()?[1 - side].number;
        if joint.expressions.get(other).is_some() || !joint.motions().contains(&other) {
            return None;
        }
        let limits = |number| match number {
            Number::Offset => joint.limits.offset,
            _ => joint.limits.angle,
        };
        let wanted = link.motion.follows(side, limits(number).clamp(value))?;
        let follows = limits(other).clamp(wanted);
        let typed = edits.iter().find_map(|edit| match edit {
            AssemblyTransaction::EditJoint {
                change: JointChange::SetOffset(offset),
                ..
            } => Some(*offset),
            _ => None,
        });
        let mut offset = typed.unwrap_or(joint.offset);
        let mut set = |number, value| {
            let change = if number == Number::Angle {
                JointChange::SetAngle(value)
            } else {
                offset[axis_index(joint.axis)] = value;
                JointChange::SetOffset(offset)
            };
            edit_joint(joint, change)
        };
        let mut along = vec![set(other, follows)];
        if follows != wanted {
            along.push(set(number, link.motion.follows(1 - side, follows)?));
        }
        Some(along)
    }

    fn changed(
        &self,
        built: Option<&BuiltAssembly>,
        change: impl FnOnce(&mut LinkedMotion),
    ) -> Vec<AssemblyTransaction> {
        let Some(link) = self.motion_link() else {
            return Vec::new();
        };
        let mut motion = link.motion.clone();
        change(&mut motion);
        if motion == link.motion {
            return Vec::new();
        }
        with_motion(link, motion, built)
    }

    /// What blocks Accept of the drafted motion link, reading the errors of `built`, a build with
    /// the draft. `None` when nothing does or no Motion link dialog is open.
    #[must_use]
    pub fn link_blocker(&self, built: Option<&BuiltAssembly>) -> Option<LinkBlocker> {
        let link = self.motion_link()?;
        match link.motion.sides {
            [None, _] => Some(LinkBlocker::FirstJoint),
            [_, None] => Some(LinkBlocker::SecondJoint),
            _ => built
                .is_some_and(|b| b.link_errors.iter().any(|(l, _)| *l == link.id))
                .then_some(LinkBlocker::Failed),
        }
    }
}

/// The first motion of `joint` but `taken`, `None` without one.
fn linked(joint: &Joint, taken: Option<Number>, rounding: Rounding) -> Option<LinkedValue> {
    let mut motions = joint.motions().into_iter();
    let number = motions.find(|number| Some(*number) != taken)?;
    Some(LinkedValue {
        joint: joint.id,
        number,
        per: default_per(number, rounding),
        at: joint.value(number)?,
    })
}

/// `motion` with a joint or its number picked anew: the teeth of both gears set its numbers unless
/// one was typed, and those that came from other teeth go.
fn with_teeth(
    mut motion: LinkedMotion,
    built: Option<&BuiltAssembly>,
    rounding: Rounding,
) -> LinkedMotion {
    if motion.teeth.take().is_some() {
        motion.reversed = false;
        for side in motion.sides.iter_mut().flatten() {
            side.per = default_per(side.number, rounding);
        }
    }
    #[allow(clippy::float_cmp, reason = "a number nobody typed is the default")]
    let typed =
        (motion.sides.iter().flatten()).any(|side| side.per != default_per(side.number, rounding));
    match built.and_then(|built| teeth_used(&motion, built)) {
        Some(geared) if !typed => geared,
        _ => motion,
    }
}

/// `motion` with the numbers of its gears' teeth, and their direction unless its numbers came
/// from teeth before.
fn teeth_used(motion: &LinkedMotion, built: &BuiltAssembly) -> Option<LinkedMotion> {
    let pair = built.gear_pair(motion)?;
    let mut geared = pair.drives(motion.clone());
    if motion.teeth.is_none() {
        geared.reversed = pair.rolls_reversed();
    }
    Some(geared)
}

/// `motion` with its joints linked where they stand in `built`, so linking moves nothing.
fn where_joints_stand(motion: LinkedMotion, built: Option<&BuiltAssembly>) -> LinkedMotion {
    let stand = motion.sides.map(|side| {
        let side = side?;
        Some(built?.stands(side.joint)?.get(side.number))
    });
    motion.linked_at(stand)
}

fn with_motion(
    link: &MotionLink,
    motion: LinkedMotion,
    built: Option<&BuiltAssembly>,
) -> Vec<AssemblyTransaction> {
    vec![AssemblyTransaction::EditMotionLink {
        id: link.id,
        change: MotionLinkChange::SetMotion(where_joints_stand(motion, built)),
    }]
}
