//! Building an assembly: its instances placed, its joints solved and its patterns filled.

use crate::assembly::{Assembly, AssemblyTransaction, Instance, InstanceTarget};
use crate::explosion::{Exploded, Explosion, Extent, Places, Trails};
use crate::freedom::Freedom;
use crate::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits, Limits, Snap};
use crate::joint_solver::{self, JointConstraint};
use crate::number::{axis_index, Expressions, Number, Numbered};
use crate::pattern::{copy_id, InstancePattern, PatternError, PlacedCopy, MAX_COPIES};
use crate::session::{splice, AssemblySession, DraftItem, ShownSession};
use crate::swing::{BallTurn, Swing};
use modeling_module::body::BodyId;
use modeling_module::expression::ParameterOverrides;
use modeling_module::model_names::ModelNames;
use modeling_module::occurrence::{isometry, placement, CopyOf, Occurrence};
use modeling_module::persistent_data::{BuiltModel, Derived, Lookups};
use modeling_module::placement::Placement;
use modeling_module::snap::SnapError;
use modeling_module::step_error::{InputError, StepError};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use module::DataSection;
use nalgebra::{Isometry3, Point3, Translation3, UnitQuaternion, Vector3};
use occara::shape::{Compound, Shape};
use project::DataId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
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
}

/// A joint as it holds the built placements.
#[derive(Debug, Clone, Serialize, Deserialize)]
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
    fn of(joint: &Joint, parts: [Uuid; 2], frames: [Isometry3<f64>; 2], seated: bool) -> Self {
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
        let mut state = BuildState::default();
        for instance in &instances {
            let (resolved, error) = instance.resolved(self.parameters());
            state.input_errors.extend(error.map(|e| (instance.id, e)));
            state.place(&resolved, sources);
        }
        for joint in &joints {
            let (resolved, error) = joint.resolved(self.parameters());
            state.input_errors.extend(error.map(|e| (joint.id, e)));
            state.join(&resolved);
        }
        for pattern in &patterns {
            let (resolved, error) = pattern.resolved(self.parameters());
            state.input_errors.extend(error.map(|e| (pattern.id, e)));
            if let Err(error) = state.fill(&resolved, &instances) {
                state.pattern_errors.push((pattern.id, error));
            }
        }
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
            ..state.into_built(session.map(|s| s.hidden), exploded.zip(shown))
        }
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
    /// The changes that keep the parts deleting joint `id` frees or loosens where `built` shows
    /// them. The other joints are applied again to the parts `built` places, without `id`. Where
    /// a joint then holds its two parts otherwise to each other than shown, it stores the angle
    /// and offset that hold them so, and a group without a grounded part stores the placement of
    /// the part it hangs on. A value past its joint's limit stores the limit.
    ///
    /// `built` is what the view shows, which is the build of an older version of this assembly
    /// while a slow one runs.
    #[must_use]
    pub fn kept_without_joint(&self, id: Uuid, built: &BuiltAssembly) -> Vec<AssemblyTransaction> {
        let shown: BTreeMap<Uuid, Isometry3<f64>> = built
            .model
            .occurrences
            .iter()
            // An exploded view shows them apart, which no joint holds.
            .map(|o| (o.id, built.placement(o.id).unwrap_or(o.placement)))
            .collect();
        let mut next = self.clone();
        next.apply(AssemblyTransaction::RemoveJoint(id));
        let mut kept = Vec::new();
        // A joint that failed in `built` held nothing, so what it does next is its own.
        let mut open: BTreeSet<Uuid> = built.joint_moves.iter().map(|(joint, _)| *joint).collect();
        // The values of a loop are only where its solve starts, so they stay unless a part of its
        // group still lies elsewhere once the joints that hold otherwise stored theirs.
        let mut whole_groups = false;
        loop {
            let state = next.joined_as_shown(built);
            let applied = || {
                state
                    .joints
                    .iter()
                    .map(|(name, joint)| (name, &joint.constraint))
            };
            let joints = || state.joint_moves.iter().zip(applied());
            let as_shown = |constraint: &JointConstraint| {
                let [first, second] = constraint.parts;
                near(
                    &state.pose(second).inv_mul(&state.pose(first)),
                    &shown[&second].inv_mul(&shown[&first]),
                )
            };
            let group = |constraint: &JointConstraint| state.group_of(constraint.parts[0]);
            let off: BTreeSet<Uuid> = joints()
                .filter(|(_, (_, constraint))| !as_shown(constraint))
                .map(|(_, (_, constraint))| group(constraint))
                .collect();
            let turned: Vec<(Uuid, JointChange)> = joints()
                .filter(|((joint, moved), _)| moved.is_some() && open.contains(joint))
                .filter(|(_, (_, constraint))| {
                    !as_shown(constraint) || whole_groups && off.contains(&group(constraint))
                })
                .flat_map(|((joint, _), (_, constraint))| {
                    next.held_as_shown(*joint, constraint, &shown)
                        .into_iter()
                        .map(|change| (*joint, change))
                })
                .collect();
            if turned.is_empty() && !whole_groups && !off.is_empty() {
                whole_groups = true;
                continue;
            }
            if turned.is_empty() {
                kept.extend(next.roots_as_shown(&state, &shown));
                return kept;
            }
            for (id, change) in turned {
                open.remove(&id);
                let change = AssemblyTransaction::EditJoint { id, change };
                next.apply(change.clone());
                kept.push(change);
            }
        }
    }

    /// The parts `built` places, back at their stored placements, with this assembly's joints applied.
    fn joined_as_shown(&self, built: &BuiltAssembly) -> BuildState {
        let mut state = BuildState::default();
        for instance in self.instances() {
            if let Some(shown) = built.model.occurrences.iter().find(|o| o.id == instance.id) {
                let (resolved, _) = instance.resolved(self.parameters());
                state.occurrences.push(Occurrence {
                    placement: isometry(&resolved.placement),
                    ..shown.clone()
                });
            }
        }
        for joint in self.joints() {
            let (resolved, _) = joint.resolved(self.parameters());
            state.join(&resolved);
        }
        state
    }

    /// The changes of `joint`'s angle and offset that hold its parts to each other as `shown`.
    fn held_as_shown(
        &self,
        joint: Uuid,
        constraint: &JointConstraint,
        shown: &BTreeMap<Uuid, Isometry3<f64>>,
    ) -> Vec<JointChange> {
        let Some(joint) = self.joint(joint) else {
            return Vec::new();
        };
        let (joint, _) = joint.resolved(self.parameters());
        let step = constraint.error(shown);
        let along: f64 = joint
            .offset
            .iter()
            .zip(joint.axis.direction().iter())
            .map(|(offset, axis)| offset * axis)
            .sum();
        let turn = step.rotation.scaled_axis().z.to_degrees();
        let angle = moved(joint.angle_deg, joint.angle_deg + turn, NOISE.to_degrees());
        let offset = moved(along, along + step.translation.vector.z, NOISE);
        joint.unbinding(joint.dragged(
            joint.limits.angle.clamp(angle),
            joint.limits.offset.clamp(offset),
        ))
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
            .filter(|o| !near(&o.placement, &shown[&o.id]))
            .filter_map(|o| {
                let (instance, _) = self.instance(o.id)?.resolved(self.parameters());
                let (old, new) = (instance.placement, placement(&shown[&o.id]));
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

#[derive(Default)]
struct BuildState {
    /// Placed instances in list order, then the copies.
    occurrences: Vec<Occurrence>,
    copies: Vec<PlacedCopy>,
    pattern_errors: Vec<(Uuid, PatternError)>,
    pattern_warnings: Vec<Uuid>,
    /// What each filled pattern places, the parts it copies and its copies.
    filled: HashMap<Uuid, Vec<Original>>,
    /// The highest number a placement of each copied instance has.
    numbers: HashMap<Uuid, u32>,
    /// Instances joined so far, each pointing towards its rigid group's root.
    joined: HashMap<Uuid, Uuid>,
    /// Every joint applied so far with its name, its axis found once all parts are placed.
    joints: Vec<(String, AppliedJoint)>,
    joint_moves: Vec<(Uuid, Option<Uuid>)>,
    seated: Vec<Uuid>,
    conflicts: Vec<(Uuid, Uuid, Isometry3<f64>)>,
    instance_errors: Vec<(Uuid, SourceError)>,
    failures: Vec<Failure>,
    /// What each instance places.
    placed: HashMap<Uuid, DataId>,
    override_failures: Vec<(Uuid, Uuid)>,
    joint_errors: Vec<(Uuid, JointError)>,
    joint_warnings: Vec<(Uuid, usize)>,
    input_errors: Vec<(Uuid, InputError)>,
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
        self.placed.insert(instance.id, instance.source);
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

    fn occurrence(&self, instance: Uuid) -> Option<&Occurrence> {
        self.occurrences.iter().find(|o| o.id == instance)
    }

    fn group_of(&self, mut instance: Uuid) -> Uuid {
        while let Some(parent) = self.joined.get(&instance) {
            instance = *parent;
        }
        instance
    }

    fn group_grounded(&self, group: Uuid) -> bool {
        self.occurrences
            .iter()
            .any(|o| o.grounded && self.group_of(o.id) == group)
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
        let grounded = [
            self.group_grounded(moving_group),
            self.group_grounded(fixed_group),
        ];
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
        } else if !constraint.holds(&self.poses()) {
            if parts.iter().all(|p| self.part_grounded(*p)) {
                self.joint_errors.push((joint.id, JointError::BothGrounded));
                return;
            }
            let groups = [moving_group, fixed_group];
            if !self.solve_joints(constraint, groups) {
                let delta =
                    second_frame * constraint.rest * constraint.facing * first_frame.inverse();
                self.conflict(joint.id, parts, groups, delta);
                return;
            }
        }
        if moving_group != fixed_group {
            self.joined.insert(moving_group, fixed_group);
        }
        self.joint_moves.push((joint.id, moved));
        self.joints.push((joint.name.clone(), applied));
    }

    /// Fails joint `id` between `parts` of `groups` naming the earlier joint it conflicts with,
    /// and notes where it alone would place the first part by `delta`, else the second when the
    /// first is grounded.
    fn conflict(&mut self, id: Uuid, parts: [Uuid; 2], groups: [Uuid; 2], delta: Isometry3<f64>) {
        let (holding, _) = self
            .joints
            .iter()
            .rev()
            .find(|(_, held)| {
                groups.contains(&self.group_of(held.parts()[0]))
                    && held
                        .parts()
                        .iter()
                        .any(|p| parts.contains(p) && !self.part_grounded(*p))
            })
            .expect("a part of the pair that is not grounded was joined by an earlier joint");
        self.joint_errors
            .push((id, JointError::Conflict(holding.clone())));
        let (moved, delta) = if self.part_grounded(parts[0]) {
            (parts[1], delta.inverse())
        } else {
            (parts[0], delta)
        };
        self.conflicts.push((id, moved, delta * self.pose(moved)));
    }

    /// Places the copies of `pattern`, each held where the pattern puts it.
    fn fill(
        &mut self,
        pattern: &InstancePattern,
        instances: &[Instance],
    ) -> Result<(), PatternError> {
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
        let places = pattern.kind.places(&self.occurrences)?;
        if pattern.kind.axis().found_by_position(&self.occurrences) {
            self.pattern_warnings.push(pattern.id);
        }
        if places.len() * originals.len() > MAX_COPIES as usize {
            return Err(PatternError::TooMany);
        }
        let mut filled = originals.clone();
        for (key, motion) in places {
            for original in &originals {
                let id = copy_id(pattern.id, &key, original.id);
                // A place left out keeps its number, so the names of the others stay.
                let number = self.numbers.entry(original.of).or_insert(1);
                *number += 1;
                let number = *number;
                filled.push(Original {
                    id,
                    of: original.of,
                });
                if pattern.skipped.contains(&key) || instances.iter().any(|i| i.id == id) {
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
                });
            }
        }
        self.filled.insert(pattern.id, filled);
        Ok(())
    }

    fn part_grounded(&self, instance: Uuid) -> bool {
        self.occurrence(instance).is_some_and(|o| o.grounded)
    }

    fn pose(&self, instance: Uuid) -> Isometry3<f64> {
        self.occurrence(instance)
            .map_or_else(Isometry3::identity, |o| o.placement)
    }

    fn poses(&self) -> Places {
        places(&self.occurrences)
    }

    /// Solves `added` with every joint already holding the instances of
    /// `groups`, moving those that are not grounded. Leaves the placements
    /// as they were when the joints can't all hold.
    fn solve_joints(&mut self, added: &JointConstraint, groups: [Uuid; 2]) -> bool {
        let joints: Vec<&JointConstraint> = self
            .joints
            .iter()
            .map(|(_, j)| &j.constraint)
            .filter(|j| groups.contains(&self.group_of(j.parts[0])))
            .chain([added])
            .collect();
        let free: Vec<Uuid> = self
            .occurrences
            .iter()
            .map(|o| o.id)
            .filter(|p| groups.contains(&self.group_of(*p)) && !self.part_grounded(*p))
            .collect();
        let mut poses = self.poses();
        if !joint_solver::solve(&joints, &mut poses, &free) {
            return false;
        }
        for occurrence in &mut self.occurrences {
            occurrence.placement = poses[&occurrence.id];
        }
        true
    }

    /// The joints with the instance each moves in the finished groups, which a later joint may
    /// have hung on the other side of an earlier one.
    fn moves(&self) -> Vec<(Uuid, Option<Uuid>)> {
        let mut moves = self.joint_moves.clone();
        let mut held: BTreeSet<Uuid> = self
            .occurrences
            .iter()
            .filter(|o| o.grounded || !self.joined.contains_key(&o.id))
            .map(|o| o.id)
            .collect();
        let mut left: Vec<usize> = (0..moves.len()).filter(|i| moves[*i].1.is_some()).collect();
        let mut before = usize::MAX;
        while left.len() < before {
            before = left.len();
            left.retain(|index| {
                let [first, second] = self.joints[*index].1.parts();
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

    fn into_built(
        mut self,
        hidden: Option<&BTreeSet<Uuid>>,
        exploded: Option<(&Explosion, Exploded)>,
    ) -> BuiltAssembly {
        self.joint_moves = self.moves();
        let applied = self
            .joints
            .iter()
            .zip(&self.joint_moves)
            .map(|((_, joint), (_, moved))| {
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
                    source: self.placed[&occurrence.id],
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
        }
    }
}
