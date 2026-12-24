//! Playing joints through their motion, shown in the session and never stored.

use crate::boundary::Message;
use crate::dialogs::axis_index;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use assembly_module::build::BuiltAssembly;
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointKind, Limits, Snap};
use assembly_module::session::SessionChange;
use iced::time::Instant;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::state::ModelingViewportState;
use nalgebra::{Point3, Vector3};
use uuid::Uuid;
use workspace::Read;

/// Seconds a full turn takes, and a whole slide cycle.
const PERIOD_S: f64 = 4.0;
/// How far a slide runs each way at least, in mm.
const MIN_RANGE: f64 = 10.0;
/// Whether the joint row menu and the Joint dialog offer to animate.
pub const OFFERED: bool = false;

#[derive(Debug, Clone, Copy)]
pub enum AnimationMessage {
    /// Plays one joint from its row.
    Joint(Uuid),
    /// Plays every joint that can move.
    Model,
    /// Plays or stops the joint of the open Joint dialog.
    Draft,
    Stop,
    Frame(Instant),
}

/// How one value of a joint plays.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Motion {
    Still,
    /// Grows by a full turn every period, without end.
    Spin,
    /// Swings between `low` and `high` like a pendulum, from the phase where it shows the stored value.
    Swing {
        low: f64,
        high: f64,
        start: f64,
    },
}

impl Motion {
    /// A swing between `low` and `high` that starts at `value` and moves toward `high` first.
    fn swing(value: f64, low: f64, high: f64) -> Self {
        if high - low < 1e-9 {
            return Self::Still;
        }
        let start = (1.0 - 2.0 * (value - low) / (high - low))
            .clamp(-1.0, 1.0)
            .acos();
        Self::Swing { low, high, start }
    }

    /// How the joint turns: a full turn every period, or between its angle limits.
    fn turn(joint: &Joint) -> Self {
        let limits = joint.limits.angle;
        match (limits.min, limits.max) {
            (None, None) => Self::Spin,
            (min, max) => Self::swing(
                joint.angle_deg,
                min.unwrap_or_else(|| max.unwrap_or_default() - 360.0),
                max.unwrap_or_else(|| min.unwrap_or_default() + 360.0),
            ),
        }
    }

    /// How the joint slides: `range` each way from its offset, or up to its offset limits.
    fn slide(joint: &Joint, range: f64) -> Self {
        let offset = joint.offset[axis_index(joint.axis)];
        let limits = joint.limits.offset;
        Self::swing(
            offset,
            limits.min.unwrap_or(offset - range),
            limits.max.unwrap_or(offset + range),
        )
    }

    /// `value` played `phase` of a period on.
    fn at(self, value: f64, phase: f64) -> f64 {
        match self {
            Self::Still => value,
            Self::Spin => 360.0f64.mul_add(phase, value),
            Self::Swing { low, high, start } => {
                low + (high - low) * (1.0 - std::f64::consts::TAU.mul_add(phase, start).cos()) / 2.0
            }
        }
    }
}

/// One joint as it plays.
#[derive(Debug, Clone)]
struct Played {
    /// The joint as it was when the play started.
    joint: Joint,
    turn: Motion,
    slide: Motion,
}

impl Played {
    /// The joint `seconds` into the play.
    fn at(&self, seconds: f64) -> Joint {
        let phase = (seconds / PERIOD_S).fract();
        let angle = self.turn.at(self.joint.angle_deg, phase);
        let offset = self
            .slide
            .at(self.joint.offset[axis_index(self.joint.axis)], phase);
        let mut joint = self.joint.clone();
        for change in self.joint.dragged(angle, offset) {
            joint.apply_change(change);
        }
        joint
    }
}

#[derive(Debug, Clone)]
pub struct Animation {
    played: Vec<Played>,
    started: Instant,
    /// Plays the joint of the open Joint dialog.
    draft: bool,
    /// What plays, as the suggestion bar names it.
    label: String,
}

impl Animation {
    pub const fn draft(&self) -> bool {
        self.draft
    }

    pub fn label(&self) -> &str {
        &self.label
    }
}

/// Why `joint` can't play in `built`, else the part it moves with its motion.
pub fn playable(built: &BuiltAssembly, joint: &Joint) -> Result<(Uuid, Freedom), &'static str> {
    if joint.kind == JointKind::Rigid {
        return Err("Rigid joints don't move");
    }
    let grounded = |snap: Option<&Box<Snap>>| {
        snap.is_some_and(|s| {
            built
                .model
                .occurrences
                .iter()
                .any(|o| o.id == s.instance && o.grounded)
        })
    };
    let (moved, freedom) = built
        .joint_moves
        .iter()
        .filter(|(id, _)| *id == joint.id)
        .find_map(|(_, moved)| {
            let moved = (*moved)?;
            let freedom = built.freedom(moved);
            matches!(freedom, Freedom::Joint { joint: id, .. } if id == joint.id)
                .then_some((moved, freedom))
        })
        .ok_or_else(|| {
            if grounded(joint.first.as_ref()) && grounded(joint.second.as_ref()) {
                "Both parts are grounded"
            } else {
                "Held by other joints"
            }
        })?;
    let pinned = |l: Limits| matches!((l.min, l.max), (Some(min), Some(max)) if max - min < 1e-9);
    if let Freedom::Joint { turns, slides, .. } = freedom {
        if (!turns || pinned(joint.limits.angle)) && (!slides || pinned(joint.limits.offset)) {
            return Err("Its limits are equal");
        }
    }
    Ok((moved, freedom))
}

/// The length of `instance` along the direction `along`, `None` without its shape.
fn length_along(built: &BuiltAssembly, instance: Uuid, along: &Vector3<f64>) -> Option<f64> {
    let occurrence = built.model.occurrences.iter().find(|o| o.id == instance)?;
    let (min, max) = occurrence.source.shape.bounding_box()?;
    let (low, high) = (0..8).fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), corner| {
        let pick = |i: usize| {
            if corner & (1 << i) == 0 {
                min[i]
            } else {
                max[i]
            }
        };
        let at = occurrence.placement * Point3::new(pick(0), pick(1), pick(2));
        let d = at.coords.dot(along);
        (low.min(d), high.max(d))
    });
    Some(high - low)
}

impl AssemblyWorkspace {
    /// The joint shown under `id`: the drafted one while the dialog edits it.
    fn shown_joint(cx: &ViewCx<'_>, id: Uuid) -> Option<Joint> {
        Self::draft_joint(cx)
            .filter(|j| j.id == id)
            .or_else(|| Self::assembly(cx).joint(id))
            .cloned()
    }

    /// Plays `joints`, skipping those that can't play, nothing when none can.
    fn play(&mut self, cx: &mut Cx<'_>, joints: Vec<Joint>, draft: bool, label: String) {
        self.stop_animation(cx);
        let Some(built) = self.built(&cx.read()) else {
            return;
        };
        let played: Vec<Played> = joints
            .into_iter()
            .filter_map(|joint| {
                let (moved, freedom) = playable(&built, &joint).ok()?;
                let Freedom::Joint {
                    axis,
                    turns,
                    slides,
                    ..
                } = freedom
                else {
                    return None;
                };
                let along = axis.rotation * Vector3::z();
                let range = length_along(&built, moved, &along).unwrap_or(0.0);
                Some(Played {
                    turn: if turns {
                        Motion::turn(&joint)
                    } else {
                        Motion::Still
                    },
                    slide: if slides {
                        Motion::slide(&joint, range.max(MIN_RANGE))
                    } else {
                        Motion::Still
                    },
                    joint,
                })
            })
            .collect();
        if played.is_empty() {
            return;
        }
        self.analysis.close_measure(cx.viewport);
        self.analysis.close_interference(cx.viewport);
        Self::put_together(cx, "play the joints");
        self.animation = Some(Animation {
            played,
            started: Instant::now(),
            draft,
            label,
        });
        cx.request(workspace::Request::ShowView);
    }

    pub(crate) fn update_animation(&mut self, cx: &mut Cx<'_>, message: AnimationMessage) {
        if !matches!(message, AnimationMessage::Frame(_)) {
            self.menu = None;
        }
        match message {
            AnimationMessage::Joint(id) if Self::draft(&cx.read()).is_none() => {
                if let Some(joint) = Self::assembly(&cx.read()).joint(id).cloned() {
                    let label = format!("Playing {}", joint.name);
                    self.play(cx, vec![joint], false, label);
                }
            }
            AnimationMessage::Model if Self::draft(&cx.read()).is_none() => {
                let joints = Self::assembly(&cx.read()).joints().to_vec();
                self.play(cx, joints, false, "Playing all joints".into());
            }
            AnimationMessage::Draft => {
                if self.animation.as_ref().is_some_and(Animation::draft) {
                    self.stop_animation(cx);
                } else if let Some(joint) = Self::draft_joint(&cx.read()).cloned() {
                    let label = format!("Playing {}", joint.name);
                    self.play(cx, vec![joint], true, label);
                }
            }
            AnimationMessage::Stop => {
                self.stop_animation(cx);
            }
            AnimationMessage::Frame(now) => self.play_frame(cx, now),
            AnimationMessage::Joint(_) | AnimationMessage::Model => {}
        }
    }

    /// Shows the played joints at `now`, stopping once one of them changed or went.
    fn play_frame(&mut self, cx: &mut Cx<'_>, now: Instant) {
        let Some(animation) = &self.animation else {
            return;
        };
        let changed = animation
            .played
            .iter()
            .any(|p| Self::shown_joint(&cx.read(), p.joint.id).as_ref() != Some(&p.joint));
        if changed {
            self.stop_animation(cx);
            return;
        }
        let seconds = now
            .saturating_duration_since(animation.started)
            .as_secs_f64();
        let joints = animation.played.iter().map(|p| p.at(seconds)).collect();
        Self::commit_session(cx, SessionChange::Animate(joints));
    }

    /// Stops the animation and puts its parts back, or stops the play of an exploded view where
    /// it is. `false` when none plays.
    pub(crate) fn stop_animation(&mut self, cx: &mut Cx<'_>) -> bool {
        let stopped = self.slides.stop() || self.animation.take().is_some();
        if !Self::session(&cx.read()).animated.is_empty() {
            Self::commit_session(cx, SessionChange::Animate(Vec::new()));
        }
        stopped
    }

    /// Lets a click in the view stop the animation, and stops it once one did.
    pub(crate) fn sync_animation(&mut self, cx: &mut Cx<'_>) {
        let animating = self.animation.is_some() || self.slides.playing();
        let stopped = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.animating = animating;
                s.outbox
                    .withdraw(|r| matches!(r, ViewRequest::AnimationStopped))
            })
            .unwrap_or(false);
        if stopped {
            self.stop_animation(cx);
        }
    }

    /// Why the row menu can't play `joint`, `None` when it can.
    pub(crate) fn animate_blocker(&self, cx: &ViewCx<'_>, joint: Uuid) -> Option<&'static str> {
        let joint = Self::assembly(cx).joint(joint)?;
        let built = self.built(cx)?;
        playable(&built, joint).err()
    }

    /// Whether some joint of the assembly can play.
    pub(crate) fn model_animates(&self, cx: &ViewCx<'_>) -> bool {
        self.built(cx).is_some_and(|built| {
            Self::assembly(cx)
                .joints()
                .iter()
                .any(|j| playable(&built, j).is_ok())
        })
    }

    /// The Joint dialog's Animate toggle, greyed with the reason as its tip while the joint can't play.
    pub(crate) fn animate_button<'a>(&self, cx: &ViewCx<'_>) -> iced::Element<'a, Message> {
        let blocker = self.draft_animate_blocker(cx);
        let button = icara::segment_button(
            "Animate",
            self.animation.as_ref().is_some_and(Animation::draft),
            blocker
                .is_none()
                .then_some(Message::Animation(AnimationMessage::Draft)),
        );
        match blocker {
            Some(reason) => icara::tooltip(button, reason),
            None => button.into(),
        }
    }

    fn draft_animate_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let joint = Self::draft_joint(cx)?;
        if joint.first.is_none() || joint.second.is_none() {
            return Some("Pick both snaps first");
        }
        let built = self.built(cx)?;
        playable(&built, joint).err()
    }

    /// The played joints with the angle and offset they show, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn animation_dump(&self, cx: &ViewCx<'_>) -> String {
        let shown: Vec<(String, f64, [f64; 3])> = Self::session(cx)
            .animated
            .iter()
            .map(|j| (j.name.clone(), j.angle_deg, j.offset))
            .collect();
        format!(
            "debug dump animation: playing={:?} draft={} shown={shown:?}",
            self.animation.as_ref().map(Animation::label),
            self.animation.as_ref().is_some_and(Animation::draft),
        )
    }
}
