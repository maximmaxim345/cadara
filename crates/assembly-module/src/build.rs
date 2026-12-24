//! Building an assembly: its instances placed, its joints solved and its patterns filled.

use crate::assembly::{Assembly, AssemblyTransaction, Instance, InstanceTarget};
use crate::explosion::{Exploded, Explosion, Extent, Places, Trails};
use crate::freedom::Freedom;
use crate::held::HeldNumber;
use crate::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits, Limits, Snap};
use crate::joint_solver::{self, JointConstraint, JOINT_TOLERANCE};
use crate::linkage::{standing, Before, JointValue, Jointed};
use crate::number::{axis_index, Expressions, Number, Numbered};
use crate::pattern::{
    copy_id, held_elsewhere, CopyKey, InstancePattern, InstancePatternKind, PatternError,
    PlacedCopy, MAX_COPIES,
};
use crate::session::{splice, AssemblySession, DraftItem, ShownSession};
use crate::swing::{BallTurn, Swing};
use crate::together;
use modeling_module::body::BodyId;
use modeling_module::expression::ParameterOverrides;
use modeling_module::holes::ModelHoles;
use modeling_module::model_names::ModelNames;
use modeling_module::number::Unit;
use modeling_module::occurrence::{isometry, placement, CopyOf, Occurrence};
use modeling_module::persistent_data::{BuiltModel, Derived, Lookups};
use modeling_module::placement::Placement;
use modeling_module::snap::{SnapError, SnapGeometry};
use modeling_module::step_error::{InputError, StepError};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use module::DataSection;
use nalgebra::{Isometry3, Point3, Translation3, UnitQuaternion, Vector3};
use occara::shape::{Compound, Shape};
use project::DataId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use uuid::Uuid;

/// Builds the sources of an assembly's instances.
pub trait Sources {
    /// The model of `data` built to its end with `overrides`, ignoring its session.
    ///
    /// # Errors
    /// Returns [`SourceError`] when `data` can't be placed in the assembly being built.
    fn built(
        &self,
        data: DataId,
        overrides: &ParameterOverrides,
    ) -> Result<Arc<BuiltModel>, SourceError>;

    /// What fails inside `data` when it is an assembly, once [`Self::built`] built it.
    fn failures(&self, data: DataId) -> Vec<Failure> {
        let _ = data;
        Vec::new()
    }
}

/// Why an instance places nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum SourceError {
    #[error("What this row places can't be found. Delete the row from the Parts panel.")]
    Missing,
    #[error("Only parts, assemblies and this assembly's own parts can be placed here.")]
    NotInsertable,
    #[error("The placed assembly contains this assembly, so it can't be placed here.")]
    Loop,
    #[error("The placed part has no design yet. Open it and model it.")]
    Empty,
    #[error("The placed part doesn't build. Open it to fix it.")]
    Fails,
    #[error("The placed part builds nothing with these values. Change its parameters.")]
    NothingWithValues,
    #[error("The placed body is no longer in its part. Delete the row from the Parts panel.")]
    MissingBody,
    #[error("The part could not be placed there. Try another placement.")]
    Placement,
}

/// A placed part that fails, or a part placed inside a placed assembly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    /// The instance of the built assembly it lies in.
    pub instance: Uuid,
    /// What fails.
    pub source: DataId,
    /// The placed assembly holding `source`, `None` for the source of `instance` itself.
    pub inside: Option<DataId>,
    /// Whether nothing of `source` is placed, else it lacks what the failed step makes.
    pub missing: bool,
    pub reason: FailureReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FailureReason {
    /// The first step of the part that fails.
    Step(StepError),
    Source(SourceError),
}

/// Why a joint holds nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum JointError {
    #[error("Both snaps of this joint are on the same part.")]
    SamePart,
    #[error("A part this joint uses is gone or could not be placed.")]
    MissingPart,
    #[error(transparent)]
    Snap(#[from] SnapError),
    #[error("Both parts are grounded, so the joint can't move either.")]
    BothGrounded,
    #[error("This joint conflicts with {0}. Edit or delete one of them.")]
    Conflict(String),
    /// The joint is on a copy or was reached after `pattern` read `part`.
    #[error("This joint would move a part {pattern} follows. Edit one of them.")]
    Followed { part: Uuid, pattern: String },
    /// The joint is between the copy `copy` and the grounded part `other`.
    #[error("A copy holds still and the other part is grounded, so the joint can't move either.")]
    CopyHeld { copy: Uuid, other: Uuid },
    #[error("This joint can't hold within {0}. Change them or delete this joint.")]
    Limits(String),
}

#[derive(Debug, Clone)]
pub struct BuiltAssembly {
    /// The placed instances and copies as one compound, `occurrences` holding each instance and
    /// then each copy where it shows, which an exploded view moves away from [`Self::placement`].
    pub model: Arc<BuiltModel>,
    pub instance_errors: Vec<(Uuid, SourceError)>,
    /// What fails in and below the instances, without the parts that have no design yet.
    pub failures: Vec<Failure>,
    /// Instances whose part fails at a step only with their overrides, each with that step.
    pub override_failures: Vec<(Uuid, Uuid)>,
    pub joint_errors: Vec<(Uuid, JointError)>,
    /// Joints with a snap found by its position instead of its name, which may be the wrong one, each with that snap's index.
    pub joint_warnings: Vec<(Uuid, usize)>,
    /// The copies the patterns placed, in the order of the model's occurrences.
    pub copies: Vec<PlacedCopy>,
    /// Patterns that place no copies.
    pub pattern_errors: Vec<(Uuid, PatternError)>,
    /// Patterns whose axis was found by its position instead of its name, which may be the wrong one.
    pub pattern_warnings: Vec<Uuid>,
    /// Instances, joints and patterns with an expression that gives no value they take, which keep their stored value.
    pub input_errors: Vec<(Uuid, InputError)>,
    /// Per applied joint, the instance its angle and offset move, the one of its two that hangs on
    /// the group's grounded part or root through it, `None` when it closed a loop.
    pub joint_moves: Vec<(Uuid, Option<Uuid>)>,
    /// Joints whose cylinder end seats a boss in a hole, see [`Joint::seats_inside`].
    pub seated: Vec<Uuid>,
    /// Per joint that conflicts with others, the instance it would move and where it would place it.
    pub conflicts: Vec<(Uuid, Uuid, Isometry3<f64>)>,
    /// The session's drafted joint as this build joined it, `None` without one.
    pub drafted_joint: Option<Joint>,
    /// Instances joined into a group, each pointing towards its group's root.
    pub(crate) joined: HashMap<Uuid, Uuid>,
    /// The applied joints in the order of `joint_moves`.
    pub(crate) applied: Vec<AppliedJoint>,
    /// Where the parts an exploded view moved stand when put together.
    pub(crate) together: Places,
    /// The way each of those parts took, empty while the exploded view shows no lines.
    pub trails: Trails,
    /// How far each instance can move, found when a view first asks.
    pub(crate) freedoms: OnceLock<HashMap<Uuid, Freedom>>,
    /// The numbers the other joints hold off their expression, found when a view first asks.
    pub(crate) held: OnceLock<Vec<HeldNumber>>,
}

/// A joint as it holds the built placements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct AppliedJoint {
    pub id: Uuid,
    pub constraint: JointConstraint,
    pub angle_deg: f64,
    pub swing: Swing,
    /// Shift along the joint axis.
    pub offset: f64,
    pub limits: JointLimits,
    /// Whether an expression gives each number of [`JOINT`](Number::JOINT).
    pub bound: [bool; 6],
    /// The axis of the second snap's frame the joint moves about or along.
    pub along: JointAxis,
    /// Z along the joint axis through the offset second snap, reversed when the
    /// second snap's part moved, so a positive turn or slide about Z moves
    /// that part as a growing angle or offset does.
    pub axis: Isometry3<f64>,
    /// Where the second snap's axes across the joint axis point, reversed when the second
    /// snap's part moved.
    pub across: [Vector3<f64>; 2],
    /// Where a Ball joint turns its part.
    pub ball: Option<BallFrame>,
}

/// Where a Ball joint turns its part.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BallFrame {
    /// The center, Z along the joint axis the part tilts off and X where a tilt in direction 0 leans.
    pub frame: Isometry3<f64>,
    /// Whether the part of the second snap moved, which turns against the joint's numbers.
    pub reversed: bool,
}

impl BallFrame {
    /// The joint axis, Z pointing the way a growing offset slides the part the joint moved.
    #[must_use]
    pub fn slide_axis(&self) -> Isometry3<f64> {
        if self.reversed {
            self.frame * UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI)
        } else {
            self.frame
        }
    }
}

impl AppliedJoint {
    /// `joint` between `parts` with its snaps at `frames` in them, its axis set once all joints stand.
    pub fn of(joint: &Joint, parts: [Uuid; 2], frames: [Isometry3<f64>; 2], seated: bool) -> Self {
        Self {
            id: joint.id,
            constraint: JointConstraint {
                kind: joint.kind,
                parts,
                frames,
                rest: Isometry3::from_parts(
                    Translation3::from(Vector3::from(joint.offset)),
                    if joint.kind.swings() {
                        let frame = joint.axis_frame();
                        frame * joint.ball_turn().rotation() * frame.inverse()
                    } else {
                        UnitQuaternion::from_scaled_axis(
                            joint.axis.direction() * joint.angle_deg.to_radians(),
                        )
                    },
                ),
                facing: joint.facing(seated),
                axis: joint.axis_frame(),
            },
            angle_deg: joint.angle_deg,
            swing: joint.swing,
            offset: joint.offset[axis_index(joint.axis)],
            limits: joint.limits,
            bound: Number::JOINT.map(|number| joint.expressions.get(number).is_some()),
            along: joint.axis,
            axis: Isometry3::identity(),
            across: joint.axis.across().map(JointAxis::direction),
            ball: None,
        }
    }

    /// Where its first part is in the frame of its second.
    pub fn first(&self) -> Isometry3<f64> {
        let JointConstraint {
            frames,
            rest,
            facing,
            ..
        } = &self.constraint;
        frames[1] * rest * facing * frames[0].inverse()
    }

    pub const fn kind(&self) -> JointKind {
        self.constraint.kind
    }

    /// The stored values of the numbers of [`JOINT`](Number::JOINT), in degrees and millimeters.
    pub fn stored(&self) -> [f64; 6] {
        let shift = &self.constraint.rest.translation.vector;
        let [first, second] = self.along.across().map(|axis| shift[axis_index(axis)]);
        let Swing {
            tilt_deg,
            direction_deg,
        } = self.swing;
        [
            self.offset,
            self.angle_deg,
            first,
            second,
            tilt_deg,
            direction_deg,
        ]
    }

    /// The stored turn of a Ball joint.
    pub const fn ball_turn(&self) -> BallTurn {
        BallTurn {
            swing: self.swing,
            angle_deg: self.angle_deg,
        }
    }

    /// The limits of the numbers of [`JOINT`](Number::JOINT).
    pub const fn limits(&self) -> [Limits; 6] {
        let JointLimits {
            angle,
            offset,
            across: [first, second],
            tilt,
        } = self.limits;
        let tilt = Limits {
            min: None,
            max: tilt,
        };
        let free = Limits {
            min: None,
            max: None,
        };
        [offset, angle, first, second, tilt, free]
    }

    pub const fn parts(&self) -> [Uuid; 2] {
        self.constraint.parts
    }

    /// The part the joint holds with `part`.
    pub fn other(&self, part: Uuid) -> Uuid {
        let [first, second] = self.parts();
        if part == first {
            second
        } else {
            first
        }
    }
}

/// A [`BuiltAssembly`] in a message, its model among the message's models.
#[derive(Debug, Serialize, Deserialize)]
pub struct WrittenAssembly {
    model: ModelIndex,
    instance_errors: Vec<(Uuid, SourceError)>,
    failures: Vec<Failure>,
    override_failures: Vec<(Uuid, Uuid)>,
    joint_errors: Vec<(Uuid, JointError)>,
    joint_warnings: Vec<(Uuid, usize)>,
    copies: Vec<PlacedCopy>,
    pattern_errors: Vec<(Uuid, PatternError)>,
    pattern_warnings: Vec<Uuid>,
    input_errors: Vec<(Uuid, InputError)>,
    joint_moves: Vec<(Uuid, Option<Uuid>)>,
    seated: Vec<Uuid>,
    conflicts: Vec<(Uuid, Uuid, Isometry3<f64>)>,
    drafted_joint: Option<Joint>,
    joined: Vec<(Uuid, Uuid)>,
    applied: Vec<AppliedJoint>,
    together: Vec<(Uuid, Isometry3<f64>)>,
    trails: Vec<(Uuid, Vec<Vector3<f64>>)>,
}

impl BuiltAssembly {
    /// Where the placed part `part` really stands, also while an exploded view shows it
    /// elsewhere. What is stored, measured or joined reads this, not the occurrence.
    #[must_use]
    pub fn placement(&self, part: Uuid) -> Option<Isometry3<f64>> {
        self.together.get(&part).copied().or_else(|| {
            self.model
                .occurrences
                .iter()
                .find(|o| o.id == part)
                .map(|o| o.placement)
        })
    }

    /// Where every placed part really stands.
    #[must_use]
    pub fn places(&self) -> Places {
        let mut places = places(&self.model.occurrences);
        places.extend(&self.together);
        places
    }

    /// Whether an exploded view shows `part` away from where it stands.
    #[must_use]
    pub fn is_apart(&self, part: Uuid) -> bool {
        self.together.contains_key(&part)
    }

    /// Writes the model into `writer` and keeps the rest for the message's content.
    #[must_use]
    pub fn write(&self, writer: &mut Writer) -> WrittenAssembly {
        WrittenAssembly {
            model: writer.model(&self.model),
            instance_errors: self.instance_errors.clone(),
            failures: self.failures.clone(),
            override_failures: self.override_failures.clone(),
            joint_errors: self.joint_errors.clone(),
            joint_warnings: self.joint_warnings.clone(),
            copies: self.copies.clone(),
            pattern_errors: self.pattern_errors.clone(),
            pattern_warnings: self.pattern_warnings.clone(),
            input_errors: self.input_errors.clone(),
            joint_moves: self.joint_moves.clone(),
            seated: self.seated.clone(),
            conflicts: self.conflicts.clone(),
            drafted_joint: self.drafted_joint.clone(),
            joined: self.joined.iter().map(|(a, b)| (*a, *b)).collect(),
            applied: self.applied.clone(),
            together: self.together.iter().map(|(a, b)| (*a, *b)).collect(),
            trails: self.trails.clone().into_iter().collect(),
        }
    }
}

impl WrittenAssembly {
    /// The assembly with its model from `reader`, `None` when the message lacks it.
    #[must_use]
    pub fn read(self, reader: &Reader) -> Option<BuiltAssembly> {
        Some(BuiltAssembly {
            model: Arc::clone(reader.model(self.model)?),
            instance_errors: self.instance_errors,
            failures: self.failures,
            override_failures: self.override_failures,
            joint_errors: self.joint_errors,
            joint_warnings: self.joint_warnings,
            copies: self.copies,
            pattern_errors: self.pattern_errors,
            pattern_warnings: self.pattern_warnings,
            input_errors: self.input_errors,
            joint_moves: self.joint_moves,
            seated: self.seated,
            conflicts: self.conflicts,
            drafted_joint: self.drafted_joint,
            joined: self.joined.into_iter().collect(),
            applied: self.applied,
            together: self.together.into_iter().collect(),
            trails: self.trails.into_iter().collect(),
            freedoms: OnceLock::new(),
            held: OnceLock::new(),
        })
    }
}

impl Assembly {
    /// Places the instances and applies the joints in creation order, then fills the patterns. With a session, its
    /// draft, dragged item and animated joints are spliced in, its hidden instances are
    /// left out of the shape and its exploded view moves the parts apart.
    #[must_use]
    pub fn build(&self, session: Option<&AssemblySession>, sources: &dyn Sources) -> BuiltAssembly {
        self.build_shown(session.map(AssemblySession::shown), sources)
    }

    /// Like [`Self::build`], reading only what the build uses of the session.
    #[must_use]
    pub fn build_shown(
        &self,
        session: Option<ShownSession<'_>>,
        sources: &dyn Sources,
    ) -> BuiltAssembly {
        let mut instances = self.instances().to_vec();
        let mut joints = self.joints().to_vec();
        let mut patterns = self.patterns().to_vec();
        let draft = session.and_then(|s| s.draft);
        for shown in draft.into_iter().chain(session.iter().flat_map(|s| s.drag)) {
            shown.splice_into(&mut instances, &mut joints, &mut patterns);
        }
        for played in session.iter().flat_map(|s| s.animated) {
            // An animation shows the values it plays, not those its expressions give.
            let played = Joint {
                expressions: Expressions::default(),
                ..played.clone()
            };
            splice(&mut joints, &played, |j| j.id);
        }
        let mut state = self.placed(&instances, |state, instance| {
            state.place(instance, sources);
        });
        if state.together {
            if let Some(DraftItem::Joint(joint)) = session.and_then(|s| s.draft) {
                state.edited = Some(joint.id);
                state.unedited = (self
                    .joint(joint.id)
                    .filter(|before| before.axis == joint.axis))
                .map(|before| before.resolved(self.parameters()).0.set_to());
            }
        }
        let mut built = self.joined(state.clone(), &instances, &joints, &patterns);
        if let Some((next, session)) = session.and_then(|shown| {
            let next = self.kept_beside(shown.draft?, &built)?;
            Some((
                next,
                ShownSession {
                    draft: None,
                    ..shown
                },
            ))
        }) {
            return next.build_shown(Some(session), sources);
        }
        // Only the state that is shown searches what its joints conflict with.
        if let Some(edited) = state.edited.filter(|edited| built.others_open(*edited) > 0) {
            // The joint being edited counts as the last, so an edit is to blame, not what it breaks.
            joints.sort_by_key(|joint| joint.id == edited);
            let blamed = self.joined(state, &instances, &joints, &patterns);
            if blamed.others_open(edited) < built.others_open(edited) {
                built = blamed;
            }
        }
        built.name_conflicts();
        built.find_holes(&joints);
        let shown = session.and_then(|s| s.exploded);
        let exploded = shown.and_then(|shown| {
            session
                .and_then(|s| s.draft?.explosion())
                .filter(|e| e.id == shown.explosion)
                .or_else(|| self.explosion(shown.explosion))
        });
        BuiltAssembly {
            drafted_joint: match session.and_then(|s| s.draft) {
                Some(DraftItem::Joint(joint)) => Some(joint.clone()),
                Some(DraftItem::Instance(_) | DraftItem::Pattern(_) | DraftItem::Explosion(_))
                | None => None,
            },
            ..built.into_built(session.map(|s| s.hidden), exploded.zip(shown))
        }
    }

    /// Puts `instances` in with `place`, before any joint.
    fn placed(
        &self,
        instances: &[Instance],
        place: impl Fn(&mut BuildState, &Instance),
    ) -> BuildState {
        let mut state = BuildState::default();
        for instance in instances {
            let (resolved, error) = instance.resolved(self.parameters());
            state.input_errors.extend(error.map(|e| (instance.id, e)));
            place(&mut state, &resolved);
        }
        state.together = self.solves_together();
        if state.together {
            let placed = state.occurrences.iter();
            state.placements = placed.map(|o| (o.id, o.placement)).collect();
        }
        state
    }

    /// Applies `joints` to the placed `instances` in creation order and fills `patterns`.
    fn joined(
        &self,
        mut state: BuildState,
        instances: &[Instance],
        joints: &[Joint],
        patterns: &[InstancePattern],
    ) -> BuildState {
        // Joints on copies wait for the pattern placing them.
        let on_instances = |joint: &Joint| {
            let snaps = [&joint.first, &joint.second].into_iter().flatten();
            let mut on = snaps.map(|snap| snap.instance);
            on.all(|id| instances.iter().any(|i| i.id == id))
        };
        let mut waiting = Vec::new();
        for joint in joints {
            let (resolved, error) = joint.resolved(self.parameters());
            state.input_errors.extend(error.map(|e| (joint.id, e)));
            if patterns.is_empty() || on_instances(joint) {
                state.join(&resolved);
            } else {
                waiting.push(resolved);
            }
        }
        for pattern in patterns {
            let (resolved, error) = pattern.resolved(self.parameters());
            state.input_errors.extend(error.map(|e| (pattern.id, e)));
            if let Err(error) = state.fill(&resolved, instances, joints) {
                state.pattern_errors.push((pattern.id, error));
            }
            if state.together {
                let copies = state.occurrences.iter().skip(state.placements.len());
                let placed: Vec<_> = copies.map(|o| (o.id, o.placement)).collect();
                state.placements.extend(placed);
            }
            waiting.retain(|joint| {
                let placed = state.places_both(joint);
                if placed {
                    state.join(joint);
                }
                !placed
            });
        }
        for joint in &waiting {
            state.join(joint);
        }
        state
    }
}

/// The turn in radians and the slide or shift in mm the loop solve leaves as noise, which count as none.
const NOISE: f64 = 1e-9;

/// `value` in degrees or mm on the grid stored numbers keep, which drops what the loop solve leaves behind the digits.
fn stored(value: f64) -> f64 {
    (value * 1e10).round() / 1e10
}

/// `new` as a stored number, `old` itself while they differ by less than `noise`.
fn moved(old: f64, new: f64, noise: f64) -> f64 {
    if (new - old).abs() < noise {
        old
    } else {
        stored(new)
    }
}

impl Assembly {
    /// The changes that keep the parts where `built` shows them that `removed` frees or loosens,
    /// by deleting instances, joints or patterns or by leaving copies out. The joints left are
    /// applied again to the parts left of those `built` places. Where a joint then holds its two
    /// parts otherwise to each other than shown, it stores the numbers that hold them so,
    /// and a group without a grounded part stores the placement of the part it hangs on. A value
    /// past its joint's limit stores the limit. Empty when no joint goes or loses its copy.
    ///
    /// `built` is what the view shows, which is the build of an older version of this assembly
    /// while a slow one runs.
    #[must_use]
    pub fn kept_without(
        &self,
        removed: &[AssemblyTransaction],
        built: &BuiltAssembly,
    ) -> Vec<AssemblyTransaction> {
        let mut next = self.clone();
        for tx in removed {
            next.apply(tx.clone());
        }
        let placed = &built.model.occurrences;
        next.kept_as(&Shown::of(built.places(), &built.joint_moves), placed)
    }

    /// The changes that keep the parts where this assembly has them that accepting `item` frees,
    /// an edited pattern that no longer places their copies. The parts come from `built`.
    #[must_use]
    pub fn kept_accepting(
        &self,
        item: &DraftItem,
        built: &BuiltAssembly,
    ) -> Vec<AssemblyTransaction> {
        let kept = self.kept_with(item, &built.model.occurrences);
        kept.map_or_default(|(_, kept)| kept)
    }

    /// This assembly with `item` and what keeps the parts it frees, `None` when it frees none.
    /// `state` is the assembly with `item` as it builds without that.
    fn kept_beside(&self, item: &DraftItem, state: &BuildState) -> Option<Self> {
        let lost = |(_, error): &(Uuid, JointError)| *error == JointError::MissingPart;
        if !state.joint_errors.iter().any(lost) {
            return None;
        }
        let (mut next, kept) = self.kept_with(item, &state.occurrences)?;
        if kept.is_empty() {
            return None;
        }
        for tx in kept {
            next.apply(tx);
        }
        Some(next)
    }

    /// This assembly with the edited pattern `item`, and the changes that keep the parts it frees.
    fn kept_with(
        &self,
        item: &DraftItem,
        placed: &[Occurrence],
    ) -> Option<(Self, Vec<AssemblyTransaction>)> {
        let DraftItem::Pattern(pattern) = item else {
            return None;
        };
        let next = self.with_pattern(pattern)?;
        let before = self.joined_as_stored(placed);
        let shown = Shown::of(places(&before.occurrences), &before.joint_moves);
        let kept = next.kept_as(&shown, placed);
        Some((next, kept))
    }

    /// The changes that keep this assembly's parts where they are `shown`, empty when every joint
    /// that held there still does. The parts come from `placed`.
    fn kept_as(&self, shown: &Shown, placed: &[Occurrence]) -> Vec<AssemblyTransaction> {
        let mut next = self.clone();
        let mut kept = Vec::new();
        // A joint that failed as shown held nothing, so what it does next is its own.
        let mut open = shown.held.clone();
        let mut state = next.joined_as_stored(placed);
        let holds = |id: &Uuid| state.joint_moves.iter().any(|(joint, _)| joint == id);
        if shown.held.iter().all(holds) {
            return kept;
        }
        let mut apply = |next: &mut Self, changes: Vec<AssemblyTransaction>| {
            for change in &changes {
                next.apply(change.clone());
            }
            kept.extend(changes);
        };
        // Copies follow the parts their pattern reads, so those go back first.
        if !next.patterns().is_empty() {
            let roots = next.roots_as_shown(&state, &shown.parts);
            apply(&mut next, roots);
            state = next.joined_as_stored(placed);
        }
        // The values of a loop are only where its solve starts, so they stay unless a part of its
        // group still lies elsewhere once the joints that hold otherwise stored theirs.
        let mut whole_groups = false;
        loop {
            let joints = || state.joint_moves.iter().zip(&state.applied);
            let as_shown = |constraint: &JointConstraint| {
                let [first, second] = constraint.parts;
                // A copy that wasn't there holds its part as it does now.
                let parts = shown.parts.get(&first).zip(shown.parts.get(&second));
                parts.is_none_or(|(on_first, on_second)| {
                    near(
                        &state.pose(second).inv_mul(&state.pose(first)),
                        &on_second.inv_mul(on_first),
                    )
                })
            };
            let group = |constraint: &JointConstraint| state.group_of(constraint.parts[0]);
            let off: BTreeSet<Uuid> = joints()
                .filter(|(_, applied)| !as_shown(&applied.constraint))
                .map(|(_, applied)| group(&applied.constraint))
                .collect();
            let turned: Vec<(Uuid, JointChange)> = joints()
                .filter(|((joint, moved), _)| moved.is_some() && open.contains(joint))
                .filter(|(_, applied)| {
                    let constraint = &applied.constraint;
                    !as_shown(constraint) || whole_groups && off.contains(&group(constraint))
                })
                .flat_map(|((joint, _), applied)| {
                    next.held_as_shown(applied, &shown.parts)
                        .into_iter()
                        .map(|change| (*joint, change))
                })
                .collect();
            if turned.is_empty() && !whole_groups && !off.is_empty() {
                whole_groups = true;
                continue;
            }
            if turned.is_empty() {
                let roots = next.roots_as_shown(&state, &shown.parts);
                apply(&mut next, roots);
                return kept;
            }
            let changes = turned.into_iter().map(|(id, change)| {
                open.remove(&id);
                AssemblyTransaction::EditJoint { id, change }
            });
            let changes = changes.collect();
            apply(&mut next, changes);
            state = next.joined_as_stored(placed);
        }
    }

    /// The parts of `placed` at their stored placements, with this assembly's joints applied and
    /// its patterns filled.
    fn joined_as_stored(&self, placed: &[Occurrence]) -> BuildState {
        let place = |state: &mut BuildState, instance: &Instance| {
            if let Some(shown) = placed.iter().find(|o| o.id == instance.id) {
                state.occurrences.push(Occurrence {
                    placement: isometry(&instance.placement),
                    grounded: instance.grounded,
                    ..shown.clone()
                });
            }
        };
        let state = self.placed(self.instances(), place);
        self.joined(state, self.instances(), self.joints(), self.patterns())
    }

    /// The changes of the numbers of `applied` that hold its parts to each other as `shown`.
    fn held_as_shown(
        &self,
        applied: &AppliedJoint,
        shown: &BTreeMap<Uuid, Isometry3<f64>>,
    ) -> Vec<JointChange> {
        let Some(joint) = self.joint(applied.id) else {
            return Vec::new();
        };
        let (joint, _) = joint.resolved(self.parameters());
        if !applied.parts().iter().all(|part| shown.contains_key(part)) {
            return Vec::new();
        }
        let mut at = standing(applied, applied.parts().map(|part| shown[&part]));
        let numbers = Number::JOINT.into_iter().zip(applied.limits());
        for (number, limits) in numbers {
            if let Some(stored) = joint.value(number) {
                let noise = match number.unit() {
                    Unit::Degree => NOISE.to_degrees(),
                    _ => NOISE,
                };
                let to = at.number(number);
                *to = limits.clamp(moved(stored, *to, noise));
            }
        }
        joint.unbinding(joint.moved_to(&at))
    }

    /// The changes that put the part each group without a grounded one hangs on where `shown`.
    fn roots_as_shown(
        &self,
        state: &BuildState,
        shown: &BTreeMap<Uuid, Isometry3<f64>>,
    ) -> Vec<AssemblyTransaction> {
        state
            .occurrences
            .iter()
            .filter(|o| state.group_of(o.id) == o.id && !state.group_grounded(o.id))
            .filter_map(|o| {
                let shown = shown
                    .get(&o.id)
                    .filter(|shown| !near(&o.placement, shown))?;
                let (instance, _) = self.instance(o.id)?.resolved(self.parameters());
                let (old, new) = (instance.placement, placement(shown));
                let kept = |old: [f64; 3], new: [f64; 3], noise| {
                    std::array::from_fn(|i| moved(old[i], new[i], noise))
                };
                let changes = instance.moved_to(Placement {
                    translation: kept(old.translation, new.translation, NOISE),
                    rotation_deg: kept(old.rotation_deg, new.rotation_deg, NOISE.to_degrees()),
                });
                Some(
                    changes
                        .into_iter()
                        .map(move |change| AssemblyTransaction::EditInstance { id: o.id, change }),
                )
            })
            .flatten()
            .collect()
    }
}

/// Where the view has the parts, and what holds them there.
struct Shown {
    parts: Places,
    /// The joints that hold.
    held: BTreeSet<Uuid>,
}

impl Shown {
    fn of(parts: Places, joint_moves: &[(Uuid, Option<Uuid>)]) -> Self {
        Self {
            parts,
            held: joint_moves.iter().map(|(joint, _)| *joint).collect(),
        }
    }
}

/// Whether `a` and `b` place a part at the same spot.
fn near(a: &Isometry3<f64>, b: &Isometry3<f64>) -> bool {
    let step = a.inverse() * b;
    step.translation.vector.norm() < NOISE && step.rotation.angle() < NOISE
}

fn places(occurrences: &[Occurrence]) -> Places {
    occurrences.iter().map(|o| (o.id, o.placement)).collect()
}

/// Gap between a new instance and the parts already in the assembly.
const INSERT_GAP: f64 = 10.0;

/// Where a new instance of `source` goes: the origin, or beside the parts of `scene` on +X.
/// A `source` without shape puts its origin there.
#[must_use]
pub fn placement_beside(scene: &BuiltModel, source: Option<&BuiltModel>) -> Placement {
    let Some((_, scene_max)) = scene.shape.bounding_box() else {
        return Placement::default();
    };
    let source_min = source
        .and_then(|s| s.shape.bounding_box())
        .map_or([0.0; 3], |(min, _)| min);
    Placement {
        translation: [scene_max[0] + INSERT_GAP - source_min[0], 0.0, 0.0],
        rotation_deg: [0.0; 3],
    }
}

/// A part, one of its bodies and the model of that body alone.
type Selected = (Arc<BuiltModel>, BodyId, Arc<BuiltModel>);

static SELECTED: Mutex<Vec<Selected>> = Mutex::new(Vec::new());

fn selected() -> std::sync::MutexGuard<'static, Vec<Selected>> {
    SELECTED
        .lock()
        .expect("no code panics while holding the selected bodies")
}

/// The part of `built` that `target` places, the same model while `built` lives.
fn select(target: &InstanceTarget, built: Arc<BuiltModel>) -> Result<Arc<BuiltModel>, SourceError> {
    let InstanceTarget::Body(id) = target else {
        return Ok(built);
    };
    {
        let mut selected = selected();
        // A part only this holds can never be built again.
        selected.retain(|(part, _, _)| Arc::strong_count(part) > 1);
        if let Some((_, _, model)) = selected
            .iter()
            .find(|(part, body, _)| Arc::ptr_eq(part, &built) && body == id)
        {
            return Ok(Arc::clone(model));
        }
    }
    let body = built.body(id).ok_or(SourceError::MissingBody)?.clone();
    let mut names = NameRegistry::default();
    let subshapes = body
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .chain(body.shape.edges().map(|edge| Shape::from_edge(&edge)))
        .chain(body.shape.vertices().map(|v| Shape::from_vertex(&v)));
    for sub in subshapes {
        if let Some(name) = built.names.name_of(&sub) {
            names.insert(name.clone(), sub);
        }
    }
    let model = Arc::new(BuiltModel {
        shape: body.shape.clone(),
        occurrences: Vec::new(),
        names: names.into(),
        bodies: vec![body],
        unpreviewed_bodies: None,
        origins: built.origins.of_one(&built.bodies),
        ..(*built).clone()
    });
    selected().push((built, id.clone(), Arc::clone(&model)));
    Ok(model)
}

/// Like [`select`], an error when there is no face to place.
fn selected_shape(
    target: &InstanceTarget,
    built: Arc<BuiltModel>,
) -> Result<Arc<BuiltModel>, SourceError> {
    select(target, built).and_then(|model| {
        let modeled = model.shape.faces().next().is_some();
        modeled.then_some(model).ok_or(SourceError::Empty)
    })
}

/// Whether `instance` has overrides and its part's own values build what it places.
fn builds_without_overrides(instance: &Instance, sources: &dyn Sources) -> bool {
    !instance.overrides.is_empty()
        && sources
            .built(instance.source, &ParameterOverrides::new())
            .and_then(|built| selected_shape(&instance.target, built))
            .is_ok()
}

/// The first step that fails in `built`, `instance`'s part with its overrides, and not with the part's own values.
fn override_failure(
    instance: &Instance,
    built: &BuiltModel,
    sources: &dyn Sources,
) -> Option<Uuid> {
    if instance.overrides.is_empty() || built.errors.is_empty() {
        return None;
    }
    let own = sources
        .built(instance.source, &ParameterOverrides::new())
        .ok()?;
    built
        .errors
        .iter()
        .find(|e| own.errors.iter().all(|o| o.step != e.step))
        .map(|e| e.step)
}

/// A part a pattern can copy: an instance or an earlier copy, which may be left out.
#[derive(Clone, Copy)]
struct Original {
    id: Uuid,
    /// The instance it is or copies.
    of: Uuid,
}

#[derive(Clone, Default)]
struct BuildState {
    /// Whether every joint is solved with all others, see [`Joint::together`].
    together: bool,
    /// The joint of the open dialog, in an assembly solved together.
    edited: Option<Uuid>,
    /// Where that joint stands without its edits.
    unedited: Option<JointValue>,
    /// The stored placements, in an assembly solved together.
    placements: HashMap<Uuid, Isometry3<f64>>,
    /// Placed instances in list order, then the copies.
    occurrences: Vec<Occurrence>,
    copies: Vec<PlacedCopy>,
    pattern_errors: Vec<(Uuid, PatternError)>,
    pattern_warnings: Vec<Uuid>,
    /// Parts a filled pattern read, each with the name of the pattern. Nothing moves them later.
    followed: Vec<(Uuid, String)>,
    /// What each filled pattern places, the parts it copies and its copies.
    filled: HashMap<Uuid, Vec<Original>>,
    /// The highest number a placement of each copied instance has.
    numbers: HashMap<Uuid, u32>,
    /// Instances joined so far, each pointing towards its rigid group's root.
    joined: HashMap<Uuid, Uuid>,
    /// Every joint applied so far, its axis found once all parts are placed.
    applied: Vec<AppliedJoint>,
    /// The names of the applied joints.
    names: Vec<String>,
    joint_moves: Vec<(Uuid, Option<Uuid>)>,
    seated: Vec<Uuid>,
    conflicts: Vec<(Uuid, Uuid, Isometry3<f64>)>,
    instance_errors: Vec<(Uuid, SourceError)>,
    failures: Vec<Failure>,
    override_failures: Vec<(Uuid, Uuid)>,
    joint_errors: Vec<(Uuid, JointError)>,
    /// The joints that closed no loop, as places in `joint_errors`, whose cause isn't found yet.
    open: Vec<(usize, LoopParts)>,
    joint_warnings: Vec<(Uuid, usize)>,
    input_errors: Vec<(Uuid, InputError)>,
}

/// Two groups of parts with their joints, or one, whose last joint closes a loop.
#[derive(Clone)]
struct LoopParts {
    /// Left out of those remembered, since they hold the models of the parts.
    occurrences: Vec<Occurrence>,
    /// Where each part is and whether it is grounded.
    stand: Vec<(Uuid, Isometry3<f64>, bool)>,
    applied: Vec<AppliedJoint>,
    names: Vec<String>,
    moves: Vec<(Uuid, Option<Uuid>)>,
    joined: HashMap<Uuid, Uuid>,
    placements: HashMap<Uuid, Isometry3<f64>>,
    edited: Option<Uuid>,
    unedited: Option<JointValue>,
    /// The parts that count as grounded only since a pattern read them, see [`BuildState::followed`].
    followed: Vec<(Uuid, String)>,
}

/// The loops that did not close lately, with why, since each frame of a drag elsewhere in the
/// assembly builds them again.
static OPEN: Mutex<VecDeque<(LoopParts, JointError)>> = Mutex::new(VecDeque::new());
/// The most loops [`OPEN`] keeps.
const MOST_OPEN: usize = 16;

fn open() -> std::sync::MutexGuard<'static, VecDeque<(LoopParts, JointError)>> {
    OPEN.lock()
        .expect("no code panics while holding the open loops")
}

impl LoopParts {
    fn jointed(&self) -> Jointed<'_> {
        Jointed {
            occurrences: &self.occurrences,
            applied: &self.applied,
            moves: &self.moves,
            joined: &self.joined,
            copies: &[],
        }
    }

    const fn before(&self) -> Before<'_> {
        Before {
            placements: &self.placements,
            edited: self.edited,
            unedited: self.unedited,
        }
    }

    /// Whether the solver gives the same for `other`.
    fn same(&self, other: &Self) -> bool {
        self.applied == other.applied
            && self.names == other.names
            && self.moves == other.moves
            && self.joined == other.joined
            && self.placements == other.placements
            && self.edited == other.edited
            && self.unedited == other.unedited
            && self.stand == other.stand
            && self.followed == other.followed
    }

    /// Why its last joint doesn't close its loop, if that was found lately.
    fn known(&self) -> Option<JointError> {
        (open().iter())
            .find(|(parts, _)| parts.same(self))
            .map(|(_, why)| why.clone())
    }

    /// The error naming a followed part that moves where the loop closes once those parts can.
    fn would_move(&self) -> Option<JointError> {
        if self.followed.is_empty() {
            return None;
        }
        let mut freed = self.clone();
        for occurrence in &mut freed.occurrences {
            let id = occurrence.id;
            occurrence.grounded &= self.followed.iter().all(|(part, _)| *part != id);
        }
        let last = freed.applied.len() - 1;
        if let Some(group) = (freed.jointed()).group_free_to_go(freed.applied[last].parts()) {
            let goes = |part| freed.jointed().group_of(part) == group;
            return first_moved(&self.followed, goes);
        }
        // All joints but the last hang the parts on those that still hold still.
        for ((_, placed), joint) in freed.moves.iter_mut().zip(&freed.applied[..last]) {
            *placed = Some(joint.parts()[0]);
        }
        freed.moves = freed.jointed().hung_on_grounded();
        let places = together::close(freed.jointed(), freed.before())?;
        first_moved(&self.followed, |part| {
            let from = freed.jointed().occurrence(part);
            (from.zip(places.get(&part))).is_some_and(|(from, to)| !stays(&from.placement, to))
        })
    }

    /// Finds why its last joint doesn't close its loop, naming `holding` where that takes too long.
    fn why_open(mut self, holding: String) -> JointError {
        let why = self.would_move().unwrap_or_else(|| {
            match together::why_open(self.jointed(), &self.names, self.before()) {
                together::Failure::Limits(limits) => JointError::Limits(limits),
                together::Failure::Conflict(joints) => {
                    JointError::Conflict(joints.unwrap_or(holding))
                }
            }
        });
        self.occurrences.clear();
        let mut open = open();
        open.truncate(MOST_OPEN - 1);
        open.push_front((self, why.clone()));
        why
    }
}

/// The error naming the first of the `followed` parts a joint `moves`.
fn first_moved(followed: &[(Uuid, String)], moves: impl Fn(Uuid) -> bool) -> Option<JointError> {
    let (part, pattern) = followed.iter().find(|(part, _)| moves(*part))?;
    Some(JointError::Followed {
        part: *part,
        pattern: pattern.clone(),
    })
}

/// Whether a part that goes from `a` to `b` stays there but for what a joint may be off.
fn stays(a: &Isometry3<f64>, b: &Isometry3<f64>) -> bool {
    let step = a.inv_mul(b);
    step.translation.vector.norm() < JOINT_TOLERANCE && step.rotation.angle() < JOINT_TOLERANCE
}

impl BuildState {
    fn place(&mut self, instance: &Instance, sources: &dyn Sources) {
        let built = sources.built(instance.source, &instance.overrides);
        if let Some(step) = built
            .as_ref()
            .ok()
            .and_then(|built| override_failure(instance, built, sources))
        {
            self.override_failures.push((instance.id, step));
        }
        let step = built.as_ref().ok().and_then(|b| b.errors.first().cloned());
        let inside = sources.failures(instance.source);
        let failing = step.is_some() || inside.iter().any(|f| f.missing);
        let source = built
            .and_then(|built| selected_shape(&instance.target, built))
            .map_err(|error| match error {
                SourceError::Empty | SourceError::MissingBody
                    if builds_without_overrides(instance, sources) =>
                {
                    SourceError::NothingWithValues
                }
                SourceError::Empty | SourceError::MissingBody if failing => SourceError::Fails,
                error => error,
            });
        let reason = match (step, &source) {
            (Some(step), _) => Some(FailureReason::Step(step)),
            (None, Err(SourceError::Empty | SourceError::Fails) | Ok(_)) => None,
            (None, Err(error)) => Some(FailureReason::Source(*error)),
        };
        self.failures.extend(reason.map(|reason| Failure {
            instance: instance.id,
            source: instance.source,
            inside: None,
            missing: source.is_err(),
            reason,
        }));
        self.failures.extend(inside.into_iter().map(|f| Failure {
            instance: instance.id,
            inside: f.inside.or(Some(instance.source)),
            ..f
        }));
        match source {
            Ok(source) => self.occurrences.push(Occurrence {
                id: instance.id,
                data: instance.source,
                source,
                placement: isometry(&instance.placement),
                grounded: instance.grounded,
                shown: false,
                copy: None,
            }),
            Err(e) => self.instance_errors.push((instance.id, e)),
        }
    }

    /// How many joints but `edited` don't hold with the others.
    fn others_open(&self, edited: Uuid) -> usize {
        let open = |e: &JointError| {
            matches!(
                e,
                JointError::Conflict(_) | JointError::Limits(_) | JointError::Followed { .. }
            )
        };
        (self.joint_errors.iter())
            .filter(|(joint, e)| *joint != edited && open(e))
            .count()
    }

    fn jointed(&self) -> Jointed<'_> {
        Jointed {
            occurrences: &self.occurrences,
            applied: &self.applied,
            moves: &self.joint_moves,
            joined: &self.joined,
            copies: &self.copies,
        }
    }

    fn occurrence(&self, instance: Uuid) -> Option<&Occurrence> {
        self.jointed().occurrence(instance)
    }

    fn group_of(&self, instance: Uuid) -> Uuid {
        self.jointed().group_of(instance)
    }

    /// Whether `group` holds a grounded instance. A copy holds still too, but goes along with the
    /// parts its pattern reads.
    fn group_grounded(&self, group: Uuid) -> bool {
        self.occurrences
            .iter()
            .any(|o| o.grounded && o.copy.is_none() && self.group_of(o.id) == group)
    }

    /// Whether `group` holds a part nothing moves.
    fn group_held(&self, group: Uuid) -> bool {
        let grounded = self.occurrences.iter().filter(|o| o.grounded);
        let mut held = grounded
            .map(|o| o.id)
            .chain(self.followed.iter().map(|f| f.0));
        held.any(|part| self.group_of(part) == group)
    }

    /// Whether both parts of `joint` are placed.
    fn places_both(&self, joint: &Joint) -> bool {
        let mut snaps = [&joint.first, &joint.second].into_iter().flatten();
        snaps.all(|snap| self.occurrence(snap.instance).is_some())
    }

    /// The parts of `groups` that only a pattern following them keeps still.
    fn followed_in(&self, groups: [Uuid; 2]) -> Vec<(Uuid, String)> {
        let followed = self.followed.iter().filter(|(part, _)| {
            groups.contains(&self.group_of(*part)) && !self.part_grounded(*part)
        });
        followed.cloned().collect()
    }

    /// The error naming a followed part that moves where `added` between `groups` holds once those
    /// parts can.
    fn would_move(&self, added: &JointConstraint, groups: [Uuid; 2]) -> Option<JointError> {
        let followed = self.followed_in(groups);
        if followed.is_empty() {
            return None;
        }
        if let Some(group) = self.jointed().group_free_to_go(added.parts) {
            return first_moved(&followed, |part| self.group_of(part) == group);
        }
        let places = self.solved(added, groups, |part| self.part_grounded(part))?;
        first_moved(&followed, |part| !stays(&self.pose(part), &places[&part]))
    }

    /// The error of a joint that doesn't hold between two `parts` nothing moves.
    fn held_error(&self, parts: [Uuid; 2]) -> JointError {
        let follows = |part| parts.contains(&part) && !self.part_grounded(part);
        if let Some(error) = first_moved(&self.followed, follows) {
            return error;
        }
        let [first, second] = parts;
        let copied = parts.map(|part| self.copies.iter().any(|c| c.id == part));
        let (copy, other) = match copied {
            [true, false] => (first, second),
            [false, true] => (second, first),
            _ => return JointError::BothGrounded,
        };
        JointError::CopyHeld { copy, other }
    }

    fn snap_world_frame(&self, snap: &Snap) -> Result<Isometry3<f64>, JointError> {
        let occurrence = self
            .occurrence(snap.instance)
            .ok_or(JointError::MissingPart)?;
        Ok(occurrence.frame_at(&snap.at, snap.on.as_ref(), snap.face_normal())?)
    }

    /// Whether a reference of `snap` resolves by its fingerprint to another subshape than its
    /// name, or was repaired after its name went.
    fn found_by_position(&self, snap: &Snap) -> bool {
        self.occurrence(snap.instance).is_some_and(|o| {
            let names = &o.source.names;
            snap.at
                .references()
                .into_iter()
                .chain(snap.on.as_ref())
                .any(|r| names.found_by_fingerprint(r) || names.repaired_by_neighbors(r))
        })
    }

    fn join(&mut self, joint: &Joint) {
        let (Some(first), Some(second)) = (&joint.first, &joint.second) else {
            return;
        };
        if first.instance == second.instance {
            self.joint_errors.push((joint.id, JointError::SamePart));
            return;
        }
        let frames = self
            .snap_world_frame(first)
            .and_then(|f| Ok((f, self.snap_world_frame(second)?)));
        let (first_frame, second_frame) = match frames {
            Ok(frames) => frames,
            Err(e) => {
                self.joint_errors.push((joint.id, e));
                return;
            }
        };
        for (index, snap) in [first, second].into_iter().enumerate() {
            if self.found_by_position(snap) {
                self.joint_warnings.push((joint.id, index));
            }
        }
        let seated = joint.seats_inside(&self.occurrences);
        if seated {
            self.seated.push(joint.id);
        }
        let parts = [first.instance, second.instance];
        let frames = [
            self.pose(first.instance).inverse() * first_frame,
            self.pose(second.instance).inverse() * second_frame,
        ];
        let applied = AppliedJoint::of(joint, parts, frames, seated);
        let constraint = &applied.constraint;
        let (mut moving_group, mut fixed_group) = (
            self.group_of(first.instance),
            self.group_of(second.instance),
        );
        let grounded = [self.group_held(moving_group), self.group_held(fixed_group)];
        let mut moved = None;
        if moving_group != fixed_group && !(grounded[0] && grounded[1]) {
            let mut delta =
                second_frame * constraint.rest * constraint.facing * first_frame.inverse();
            moved = Some(first.instance);
            if grounded[0] {
                std::mem::swap(&mut moving_group, &mut fixed_group);
                delta = delta.inverse();
                moved = Some(second.instance);
            }
            for index in 0..self.occurrences.len() {
                if self.group_of(self.occurrences[index].id) == moving_group {
                    let occurrence = &mut self.occurrences[index];
                    occurrence.placement = delta * occurrence.placement;
                }
            }
        } else if self.together {
            self.close(joint, applied);
            return;
        } else if !constraint.holds(&self.poses()) {
            let groups = [moving_group, fixed_group];
            if parts.iter().all(|p| self.part_held(*p)) {
                self.joint_errors.push((joint.id, self.held_error(parts)));
                return;
            }
            if !self.solve_joints(constraint, groups) {
                let why = self
                    .would_move(constraint, groups)
                    .unwrap_or_else(|| JointError::Conflict(self.holding(parts)));
                self.conflict(joint.id, parts, applied.first(), why);
                return;
            }
        }
        if moving_group != fixed_group {
            self.link(moving_group, fixed_group, moved.is_none());
        }
        self.joint_moves.push((joint.id, moved));
        self.applied.push(applied);
        self.names.push(joint.name.clone());
    }

    /// The name of the last joint that holds one of the `parts` two joints fight over.
    fn holding(&self, parts: [Uuid; 2]) -> String {
        let groups = parts.map(|part| self.group_of(part));
        let holding = self
            .applied
            .iter()
            .rposition(|held| {
                groups.contains(&self.group_of(held.parts()[0]))
                    && held
                        .parts()
                        .iter()
                        .any(|p| parts.contains(p) && !self.jointed().grounded(*p))
            })
            .expect("a part of the pair that is not grounded was joined by an earlier joint");
        self.names[holding].clone()
    }

    /// Fails joint `id` between `parts` with `why`, and notes where it alone would place the first
    /// part, `first` in the frame of the second, else the second when the first is grounded.
    fn conflict(&mut self, id: Uuid, parts: [Uuid; 2], first: Isometry3<f64>, why: JointError) {
        self.joint_errors.push((id, why));
        let place = if self.part_grounded(parts[0]) {
            (parts[1], self.pose(parts[0]) * first.inverse())
        } else {
            (parts[0], self.pose(parts[1]) * first)
        };
        self.conflicts.push((id, place.0, place.1));
    }

    /// Makes one group of two, `fixed` its root. Of two groups that both stood still a copy is not
    /// the root, since a drag moves the root.
    fn link(&mut self, moved: Uuid, fixed: Uuid, both_still: bool) {
        if both_still && self.copies.iter().any(|c| c.id == fixed) {
            self.joined.insert(fixed, moved);
        } else {
            self.joined.insert(moved, fixed);
        }
    }

    /// Lets nothing move `parts` anymore, which the pattern `name` read.
    fn follow(&mut self, parts: impl Iterator<Item = Uuid>, name: &str) {
        for id in parts {
            if !self.followed.iter().any(|(known, _)| *known == id) {
                self.followed.push((id, name.into()));
            }
        }
    }

    /// Places the copies of `pattern`, each held where the pattern puts it.
    fn fill(
        &mut self,
        pattern: &InstancePattern,
        instances: &[Instance],
        joints: &[Joint],
    ) -> Result<(), PatternError> {
        // One still waiting for its first part has not failed.
        if pattern.parts.is_empty() {
            return Ok(());
        }
        let mut originals: Vec<Original> = Vec::new();
        for part in &pattern.parts {
            let placed = match self.filled.get(part) {
                Some(placed) => placed.clone(),
                None if instances.iter().any(|i| i.id == *part) => vec![Original {
                    id: *part,
                    of: *part,
                }],
                None => continue,
            };
            for original in placed {
                if originals.iter().all(|o| o.id != original.id) {
                    originals.push(original);
                }
            }
        }
        if originals.iter().all(|o| self.occurrence(o.id).is_none()) {
            return Err(PatternError::NoParts);
        }
        let ids: Vec<Uuid> = originals.iter().map(|o| o.id).collect();
        let places = pattern.kind.places(&self.occurrences, joints, &ids)?;
        let axis = pattern.kind.axis();
        if axis.is_some_and(|a| a.found_by_position(&self.occurrences)) {
            self.pattern_warnings.push(pattern.id);
        }
        let mut going = originals.clone();
        let mut taken = Vec::new();
        // After the hole, whose own reason says more.
        if let InstancePatternKind::Holes { joint: Some(by) } = pattern.kind {
            let works = |joint: &&Joint| self.joint_errors.iter().all(|(id, _)| *id != joint.id);
            let mut working = joints.iter().filter(works);
            let Some(by) = working.clone().find(|j| j.id == by) else {
                return Err(PatternError::JointFailed);
            };
            for (part, hole) in held_elsewhere(&self.occurrences, &mut working, by, &ids) {
                going.retain(|o| o.id != part);
                taken.push(CopyKey::Hole(hole));
            }
        }
        let copies = places.len() * going.len();
        if copies > MAX_COPIES as usize {
            return Err(match pattern.kind {
                InstancePatternKind::Holes { .. } => PatternError::TooManyHoles {
                    holes: places.len() + 1,
                    copies,
                },
                _ => PatternError::TooMany,
            });
        }
        let on = pattern.kind.reads(joints, &ids);
        self.follow(ids.iter().copied().chain(on), &pattern.name);
        let mut filled = originals;
        let mut known: HashSet<Uuid> = instances.iter().map(|i| i.id).collect();
        for (key, motion) in places {
            let left_out = pattern.skipped.contains(&key) || taken.contains(&key);
            for original in &going {
                let id = copy_id(pattern.id, &key, original.id);
                // A place left out keeps its number, so the names of the others stay.
                let number = self.numbers.entry(original.of).or_insert(1);
                *number += 1;
                let number = *number;
                filled.push(Original {
                    id,
                    of: original.of,
                });
                if left_out || !known.insert(id) {
                    continue;
                }
                let Some(from) = self.occurrence(original.id) else {
                    continue;
                };
                let copy = Occurrence {
                    id,
                    data: from.data,
                    source: Arc::clone(&from.source),
                    placement: motion * from.placement,
                    grounded: true,
                    shown: false,
                    copy: Some(CopyOf {
                        instance: original.of,
                        number,
                    }),
                };
                self.occurrences.push(copy);
                self.copies.push(PlacedCopy {
                    id,
                    pattern: pattern.id,
                    key: key.clone(),
                    of: original.of,
                    from: original.id,
                    on,
                });
            }
        }
        self.filled.insert(pattern.id, filled);
        Ok(())
    }

    /// Searches the holes of parts joined at round edges or faces, so that the drawing thread, which
    /// asks for the holes a joined part can fill, does not have to.
    fn find_holes(&self, joints: &[Joint]) {
        for snap in joints.iter().flat_map(|j| [&j.first, &j.second]).flatten() {
            let round = matches!(
                snap.at,
                SnapGeometry::CircleCenter(_)
                    | SnapGeometry::CylinderAxis(_)
                    | SnapGeometry::CylinderEnd { .. }
                    | SnapGeometry::FaceCenter(_)
            );
            if let Some(part) = self.occurrence(snap.instance).filter(|_| round) {
                part.source.find_holes(snap.face_normal());
            }
        }
    }

    /// Whether nothing moves `part`: it is grounded or a filled pattern read it.
    fn part_held(&self, part: Uuid) -> bool {
        self.part_grounded(part) || self.followed.iter().any(|(id, _)| *id == part)
    }

    fn part_grounded(&self, instance: Uuid) -> bool {
        self.occurrence(instance).is_some_and(|o| o.grounded)
    }

    /// Applies `joint`, which closes a loop, moving the parts of the loop so that all joints hold
    /// within their limits. Leaves them where they were when they can't.
    fn close(&mut self, joint: &Joint, applied: AppliedJoint) {
        let parts = applied.parts();
        let groups = parts.map(|part| self.group_of(part));
        let held = parts.iter().all(|part| self.part_held(*part));
        if held && !applied.constraint.holds(&self.poses()) {
            self.joint_errors.push((joint.id, self.held_error(parts)));
            return;
        }
        let place = applied.first();
        let mut closing = self.with(applied, joint.name.clone());
        if held {
            // Its own limits alone keep it from holding.
            closing.followed.clear();
        }
        let known = closing.known();
        let places = if known.is_none() {
            together::close(closing.jointed(), closing.before())
        } else {
            None
        };
        let Some(places) = places else {
            let why = known.unwrap_or_else(|| {
                self.open.push((self.joint_errors.len(), closing));
                JointError::Conflict(if held {
                    String::new()
                } else {
                    self.holding(parts)
                })
            });
            if held {
                self.joint_errors.push((joint.id, why));
            } else {
                self.conflict(joint.id, parts, place, why);
            }
            return;
        };
        for occurrence in &mut self.occurrences {
            if let Some(place) = places.get(&occurrence.id) {
                occurrence.placement = *place;
            }
        }
        let [first, second] = groups;
        if first != second {
            self.link(first, second, true);
        }
        self.joint_moves.push((joint.id, None));
        self.applied.extend(closing.applied.into_iter().next_back());
        self.names.push(joint.name.clone());
    }

    /// The groups of the parts of `closing` with their joints and it as the last, those that hold
    /// still for a pattern as grounded.
    fn with(&self, closing: AppliedJoint, name: String) -> LoopParts {
        let groups = closing.parts().map(|part| self.group_of(part));
        let within = |part: Uuid| groups.contains(&self.group_of(part));
        let occurrences = self.occurrences.iter().filter(|o| within(o.id));
        let occurrences: Vec<Occurrence> = occurrences
            .map(|o| Occurrence {
                grounded: self.part_held(o.id),
                ..o.clone()
            })
            .collect();
        let mut parts = LoopParts {
            stand: (occurrences.iter())
                .map(|o| (o.id, o.placement, o.grounded))
                .collect(),
            occurrences,
            applied: Vec::new(),
            names: Vec::new(),
            moves: Vec::new(),
            joined: (self.joined.iter().filter(|(part, _)| within(**part)))
                .map(|(part, on)| (*part, *on))
                .collect(),
            placements: (self.placements.iter().filter(|(part, _)| within(**part)))
                .map(|(part, at)| (*part, *at))
                .collect(),
            edited: self.edited,
            unedited: self.unedited,
            followed: self.followed_in(groups),
        };
        for ((applied, name), moves) in
            (self.applied.iter().zip(&self.names)).zip(&self.joint_moves)
        {
            if within(applied.parts()[0]) {
                parts.applied.push(applied.clone());
                parts.names.push(name.clone());
                parts.moves.push(*moves);
            }
        }
        parts.moves.push((closing.id, None));
        parts.applied.push(closing);
        parts.names.push(name);
        parts.moves = parts.jointed().hung_on_grounded();
        parts
    }

    /// Finds which joints or limits each joint that closed no loop can't hold with.
    fn name_conflicts(&mut self) {
        for (index, parts) in std::mem::take(&mut self.open) {
            if let JointError::Conflict(holding) = &mut self.joint_errors[index].1 {
                let holding = std::mem::take(holding);
                self.joint_errors[index].1 = parts.why_open(holding);
            }
        }
    }

    fn pose(&self, instance: Uuid) -> Isometry3<f64> {
        self.occurrence(instance)
            .map_or_else(Isometry3::identity, |o| o.placement)
    }

    fn poses(&self) -> Places {
        places(&self.occurrences)
    }

    /// Solves `added` with every joint already holding the instances of
    /// `groups`, moving those nothing holds. Leaves the placements
    /// as they were when the joints can't all hold.
    fn solve_joints(&mut self, added: &JointConstraint, groups: [Uuid; 2]) -> bool {
        let Some(poses) = self.solved(added, groups, |part| self.part_held(part)) else {
            return false;
        };
        for occurrence in &mut self.occurrences {
            occurrence.placement = poses[&occurrence.id];
        }
        true
    }

    /// Where all parts are once `added` holds with every joint of `groups`, those `held` staying
    /// where they are, `None` when the joints can't all hold.
    fn solved(
        &self,
        added: &JointConstraint,
        groups: [Uuid; 2],
        held: impl Fn(Uuid) -> bool,
    ) -> Option<Places> {
        let joints: Vec<&JointConstraint> = self
            .applied
            .iter()
            .map(|j| &j.constraint)
            .filter(|j| groups.contains(&self.group_of(j.parts[0])))
            .chain([added])
            .collect();
        let free: Vec<Uuid> = self
            .occurrences
            .iter()
            .map(|o| o.id)
            .filter(|p| groups.contains(&self.group_of(*p)) && !held(*p))
            .collect();
        let mut poses = self.poses();
        joint_solver::solve(&joints, &mut poses, &free).then_some(poses)
    }

    /// Moves the parts of `explosion` apart, over what the joints hold. Returns where they stood
    /// and the way they took.
    fn explode(&mut self, explosion: &Explosion, extent: Extent) -> (Places, Trails) {
        let mut together = self.poses();
        let middle = |part: Uuid| {
            let occurrence = self.occurrences.iter().find(|o| o.id == part)?;
            let (min, max) = occurrence.source.enclosing_box()?;
            let middle = nalgebra::center(&Point3::from(min), &Point3::from(max));
            Some(occurrence.placement * middle)
        };
        let shifts = explosion.shifts(&together, extent, &middle);
        let trails = if explosion.trails {
            explosion.trails(&together, extent, &middle)
        } else {
            Trails::new()
        };
        for occurrence in &mut self.occurrences {
            if let Some(shift) = shifts.get(&occurrence.id) {
                occurrence.placement.translation.vector += shift;
            }
        }
        together.retain(|part, _| shifts.contains_key(part));
        (together, trails)
    }

    #[allow(clippy::too_many_lines)]
    fn into_built(
        mut self,
        hidden: Option<&BTreeSet<Uuid>>,
        exploded: Option<(&Explosion, Exploded)>,
    ) -> BuiltAssembly {
        self.joint_moves = self.jointed().hung();
        let applied = self
            .applied
            .iter()
            .zip(&self.joint_moves)
            .map(|(joint, (_, moved))| {
                let constraint = &joint.constraint;
                let second = self.pose(constraint.parts[1]) * constraint.frames[1];
                let mut axis =
                    second * Isometry3::from_parts(constraint.rest.translation, constraint.axis);
                let mut across = joint.across.map(|axis| second.rotation * axis);
                let reversed = *moved == Some(constraint.parts[1]);
                let ball = joint.kind().swings().then_some(BallFrame {
                    frame: axis,
                    reversed,
                });
                if ball.is_some() {
                    axis *= joint.swing.rotation();
                }
                if reversed {
                    axis *=
                        UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI);
                    across = across.map(std::ops::Neg::neg);
                }
                AppliedJoint {
                    axis,
                    across,
                    ball,
                    ..joint.clone()
                }
            })
            .collect();
        let (together, trails) =
            exploded.map_or_default(|(explosion, shown)| self.explode(explosion, shown.extent));
        let mut shape = Compound::builder();
        let mut placed = Vec::new();
        for occurrence in &mut self.occurrences {
            if hidden.is_some_and(|h| h.contains(&occurrence.id)) {
                continue;
            }
            if let Some(moved) = occurrence.placed_shape() {
                shape.add(&moved);
                occurrence.shown = true;
                placed.push((occurrence.clone(), moved));
            } else {
                let error = SourceError::Placement;
                self.instance_errors.push((occurrence.id, error));
                self.failures.push(Failure {
                    instance: occurrence.id,
                    source: occurrence.data,
                    inside: None,
                    missing: true,
                    reason: FailureReason::Source(error),
                });
            }
        }
        BuiltAssembly {
            model: Arc::new(BuiltModel {
                shape: shape.build(),
                occurrences: self.occurrences,
                names: ModelNames::placed(placed),
                errors: Vec::new(),
                warnings: Vec::new(),
                notes: Vec::new(),
                next_sides: Vec::new(),
                sketch_frames: Vec::new(),
                sketches: Vec::new(),
                datum_frames: Vec::new(),
                datum_reach: Vec::new(),
                datum_axes: Vec::new(),
                datum_points: Vec::new(),
                images: Vec::new(),
                threads: Vec::new(),
                bodies: Vec::new(),
                unpreviewed_bodies: None,
                origins: modeling_module::body::Origins::default(),
                preview: None,
                holes: ModelHoles::default(),
                derived: Derived::default(),
                lookups: Lookups::default(),
            }),
            instance_errors: self.instance_errors,
            failures: self.failures,
            override_failures: self.override_failures,
            joint_errors: self.joint_errors,
            joint_warnings: self.joint_warnings,
            copies: self.copies,
            pattern_errors: self.pattern_errors,
            pattern_warnings: self.pattern_warnings,
            input_errors: self.input_errors,
            joint_moves: self.joint_moves,
            seated: self.seated,
            conflicts: self.conflicts,
            drafted_joint: None,
            joined: self.joined,
            applied,
            together,
            trails,
            freedoms: OnceLock::new(),
            held: OnceLock::new(),
        }
    }
}
