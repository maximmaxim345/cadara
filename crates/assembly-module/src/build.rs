//! Building an assembly: its instances placed and its joints solved.

use crate::assembly::{Assembly, Instance, InstanceTarget};
use crate::flexible::PlacedWith;
use crate::freedom::Freedom;
use crate::held::HeldNumber;
use crate::joint::{Joint, JointAxis, JointKind, JointLimits, Limits, Snap};
use crate::joint_solver::{self, JointConstraint};
use crate::linkage::{Before, Bodies, JointValue, Jointed};
use crate::number::{axis_index, Expressions, Number, Numbered};
use crate::session::{splice, AssemblySession, DraftItem, ShownSession};
use crate::swing::{BallTurn, Swing};
use crate::together::{self, Failure};
use modeling_module::body::BodyId;
use modeling_module::occurrence::{isometry, joined_names, Occurrence};
use modeling_module::persistent_data::{BuiltModel, Derived};
use modeling_module::placement::Placement;
use modeling_module::snap::SnapError;
use modeling_module::step_error::InputError;
use modeling_module::topo::registry::NameRegistry;
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use occara::shape::{Compound, Shape};
use project::DataId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use uuid::Uuid;

/// Builds the sources of an assembly's instances.
pub trait Sources {
    /// The model of `data` built to its end as an instance places it, ignoring its session.
    ///
    /// # Errors
    /// Returns [`SourceError`] when `data` can't be placed in the assembly being built.
    fn built(&self, data: DataId, with: PlacedWith<'_>) -> Result<Arc<BuiltModel>, SourceError>;

    /// The assembly [`Self::built`] made the model of, `None` for a part.
    fn assembly(&self, data: DataId, with: PlacedWith<'_>) -> Option<Arc<BuiltAssembly>> {
        let _ = (data, with);
        None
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
    #[error("The placed body is no longer in its part. Delete the row from the Parts panel.")]
    MissingBody,
    #[error("The part could not be placed there. Try another placement.")]
    Placement,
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
    #[error("This joint can't hold within {0}. Change them or delete this joint.")]
    Limits(String),
}

#[derive(Debug, Clone)]
pub struct BuiltAssembly {
    /// The placed instances as one compound, `occurrences` holding each instance.
    pub model: Arc<BuiltModel>,
    pub instance_errors: Vec<(Uuid, SourceError)>,
    /// Instances whose source fails only with the values they set, each with the step that does.
    pub override_failures: Vec<(Uuid, Uuid)>,
    /// The joints that hold in their document but not at the positions of a flexible instance,
    /// each with the instances from that one down to the assembly holding the joint.
    pub position_failures: Vec<(Vec<Uuid>, Uuid)>,
    pub joint_errors: Vec<(Uuid, JointError)>,
    /// Joints with a snap found by its position instead of its name, which may be the wrong one, each with that snap's index.
    pub joint_warnings: Vec<(Uuid, usize)>,
    /// Instances and joints with an expression that does not evaluate, which keep their stored value.
    pub input_errors: Vec<(Uuid, InputError)>,
    /// Per applied joint, the instance its angle and offset move, the one of its two that hangs on
    /// the group's grounded part or root through it, `None` when it closed a loop.
    pub joint_moves: Vec<(Uuid, Option<Uuid>)>,
    /// Joints whose cylinder end seats a boss in a hole, see [`Joint::seats_inside`].
    pub seated: Vec<Uuid>,
    /// Instances joined into a group, each pointing towards its group's root.
    pub(crate) joined: HashMap<Uuid, Uuid>,
    /// The applied joints in the order of `joint_moves`.
    pub(crate) applied: Vec<AppliedJoint>,
    /// The flexible instances, each with its source as it places it.
    flexible: Vec<(Uuid, Arc<Self>)>,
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
    override_failures: Vec<(Uuid, Uuid)>,
    position_failures: Vec<(Vec<Uuid>, Uuid)>,
    joint_errors: Vec<(Uuid, JointError)>,
    joint_warnings: Vec<(Uuid, usize)>,
    input_errors: Vec<(Uuid, InputError)>,
    joint_moves: Vec<(Uuid, Option<Uuid>)>,
    seated: Vec<Uuid>,
    joined: Vec<(Uuid, Uuid)>,
    applied: Vec<AppliedJoint>,
    flexible: Vec<(Uuid, Self)>,
}

impl BuiltAssembly {
    /// The assembly the flexible `instance` places, in that assembly's own coordinates.
    #[must_use]
    pub fn inside(&self, instance: Uuid) -> Option<&Arc<Self>> {
        let (_, inner) = self.flexible.iter().find(|(id, _)| *id == instance)?;
        Some(inner)
    }

    /// Writes the model into `writer` and keeps the rest for the message's content.
    #[must_use]
    pub fn write(&self, writer: &mut Writer) -> WrittenAssembly {
        WrittenAssembly {
            model: writer.model(&self.model),
            instance_errors: self.instance_errors.clone(),
            override_failures: self.override_failures.clone(),
            position_failures: self.position_failures.clone(),
            joint_errors: self.joint_errors.clone(),
            joint_warnings: self.joint_warnings.clone(),
            input_errors: self.input_errors.clone(),
            joint_moves: self.joint_moves.clone(),
            seated: self.seated.clone(),
            joined: self.joined.iter().map(|(a, b)| (*a, *b)).collect(),
            applied: self.applied.clone(),
            flexible: (self.flexible.iter())
                .map(|(id, inner)| (*id, inner.write(writer)))
                .collect(),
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
            override_failures: self.override_failures,
            position_failures: self.position_failures,
            joint_errors: self.joint_errors,
            joint_warnings: self.joint_warnings,
            input_errors: self.input_errors,
            joint_moves: self.joint_moves,
            seated: self.seated,
            joined: self.joined.into_iter().collect(),
            applied: self.applied,
            flexible: (self.flexible.into_iter())
                .map(|(id, inner)| Some((id, Arc::new(inner.read(reader)?))))
                .collect::<Option<_>>()?,
            freedoms: OnceLock::new(),
            held: OnceLock::new(),
        })
    }
}

impl Assembly {
    /// Places the instances and applies the joints in creation order. With a session, its
    /// draft, dragged item and animated joints are spliced in and its hidden instances are
    /// left out of the shape.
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
        if let Some(draft) = session.and_then(|s| s.draft) {
            draft.splice_into(&mut instances, &mut joints);
        }
        for dragged in session.iter().flat_map(|s| s.drag) {
            dragged.splice_into(&mut instances, &mut joints);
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
        state.together = self.solves_together();
        if state.together {
            let placed = state.occurrences.iter();
            state.placements = placed.map(|o| (o.id, o.placement)).collect();
            if let Some(DraftItem::Joint(joint)) = session.and_then(|s| s.draft) {
                state.edited = Some(joint.id);
                state.unedited = (self
                    .joint(joint.id)
                    .filter(|before| before.axis == joint.axis))
                .map(|before| before.resolved(self.parameters()).0.set_to());
            }
        }
        let mut built = self.joined(&state, joints);
        built.name_conflicts();
        built.into_built(session.map(|s| s.hidden))
    }

    /// `state` with all `joints` applied to its parts.
    fn joined(&self, state: &BuildState, mut joints: Vec<Joint>) -> BuildState {
        let joined = |joints: &[Joint]| {
            let mut state = state.clone();
            for joint in joints {
                let (resolved, error) = joint.resolved(self.parameters());
                state.input_errors.extend(error.map(|e| (joint.id, e)));
                state.join(&resolved);
            }
            state
        };
        let built = joined(&joints);
        // Only the state that is shown searches what its joints conflict with.
        if let Some(edited) = state.edited.filter(|edited| built.others_open(*edited) > 0) {
            // The joint being edited counts as the last, so an edit is to blame, not what it breaks.
            joints.sort_by_key(|joint| joint.id == edited);
            let blamed = joined(&joints);
            if blamed.others_open(edited) < built.others_open(edited) {
                return blamed;
            }
        }
        built
    }

    /// Where `edited` and the other joints of its loops stand once it replaces the joint with its
    /// id, as the Joint dialog shows it: `edited` keeps its values as near as its loops let it and
    /// the others follow. All joints are solved together, also in an assembly saved without that.
    /// The parts come from `built`, a build of this assembly with any joint values. Empty when
    /// `edited` fails.
    #[must_use]
    pub fn settled(&self, edited: &Joint, built: &BuiltModel) -> Vec<JointValue> {
        let mut state = BuildState {
            together: true,
            edited: Some(edited.id),
            unedited: (self.joint(edited.id))
                .map(|before| before.resolved(self.parameters()).0.set_to()),
            ..BuildState::default()
        };
        for instance in self.instances() {
            let part = built.occurrences.iter().find(|o| o.id == instance.id);
            let (resolved, _) = instance.resolved(self.parameters());
            state.occurrences.extend(part.map(|part| Occurrence {
                placement: isometry(&resolved.placement),
                ..part.clone()
            }));
        }
        let placed = state.occurrences.iter();
        state.placements = placed.map(|o| (o.id, o.placement)).collect();
        let mut joints = self.joints().to_vec();
        splice(&mut joints, edited, |j| j.id);
        let mut state = self.joined(&state, joints);
        state.joint_moves = state.jointed().hung();
        let bodies = Bodies::of(state.jointed());
        let Some(own) = state.applied.iter().position(|j| j.id == edited.id) else {
            return Vec::new();
        };
        let loops = bodies.loops.iter().find(|l| l.has(own));
        (state.applied.iter().enumerate())
            .filter(|(index, _)| *index == own || loops.is_some_and(|l| l.has(*index)))
            .map(|(_, joint)| {
                if bodies.stands_as_stored(joint) {
                    JointValue::of(joint.id, joint.stored())
                } else {
                    bodies.value(joint)
                }
            })
            .collect()
    }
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
    let body = built
        .bodies
        .iter()
        .find(|b| b.id == *id)
        .ok_or(SourceError::MissingBody)?
        .clone();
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
        names,
        bodies: vec![body],
        unpreviewed_bodies: None,
        ..(*built).clone()
    });
    selected().push((built, id.clone(), Arc::clone(&model)));
    Ok(model)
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
    let own = sources.built(instance.source, PlacedWith::NOTHING).ok()?;
    built
        .errors
        .iter()
        .find(|e| own.errors.iter().all(|o| o.step != e.step))
        .map(|e| e.step)
}

/// The joints of the flexible `instance`'s assembly, and of flexible ones farther down, that hold
/// in its document but not in `inner`, see [`BuiltAssembly::position_failures`].
fn position_failures(
    instance: &Instance,
    inner: &BuiltAssembly,
    sources: &dyn Sources,
) -> Vec<(Vec<Uuid>, Uuid)> {
    if inner.joint_errors.is_empty() && inner.position_failures.is_empty() {
        return Vec::new();
    }
    let Some(own) = sources.assembly(instance.source, PlacedWith::NOTHING) else {
        return Vec::new();
    };
    let here = (inner.joint_errors.iter())
        .filter(|(joint, _)| own.joint_errors.iter().all(|(failed, _)| failed != joint))
        .map(|(joint, _)| (vec![instance.id], *joint));
    let farther = (inner.position_failures.iter())
        .filter(|failure| !own.position_failures.contains(failure))
        .map(|(path, joint)| ([&[instance.id], &path[..]].concat(), *joint));
    here.chain(farther).collect()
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
    /// Placed instances in list order.
    occurrences: Vec<Occurrence>,
    /// Instances joined so far, each pointing towards its rigid group's root.
    joined: HashMap<Uuid, Uuid>,
    /// Every joint applied so far, its axis found once all parts are placed.
    applied: Vec<AppliedJoint>,
    /// The names of the applied joints.
    names: Vec<String>,
    joint_moves: Vec<(Uuid, Option<Uuid>)>,
    seated: Vec<Uuid>,
    instance_errors: Vec<(Uuid, SourceError)>,
    override_failures: Vec<(Uuid, Uuid)>,
    position_failures: Vec<(Vec<Uuid>, Uuid)>,
    joint_errors: Vec<(Uuid, JointError)>,
    /// The joints that closed no loop, as places in `joint_errors`, whose cause isn't found yet.
    open: Vec<(usize, LoopParts)>,
    joint_warnings: Vec<(Uuid, usize)>,
    input_errors: Vec<(Uuid, InputError)>,
    flexible: Vec<(Uuid, Arc<BuiltAssembly>)>,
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
    }

    /// Why its last joint doesn't close its loop, if that was found lately.
    fn known(&self) -> Option<JointError> {
        (open().iter())
            .find(|(parts, _)| parts.same(self))
            .map(|(_, why)| why.clone())
    }

    /// Finds why its last joint doesn't close its loop, naming `holding` where that takes too long.
    fn why_open(mut self, holding: String) -> JointError {
        let why = match together::why_open(self.jointed(), &self.names, self.before()) {
            Failure::Limits(limits) => JointError::Limits(limits),
            Failure::Conflict(joints) => JointError::Conflict(joints.unwrap_or(holding)),
        };
        self.occurrences.clear();
        let mut open = open();
        open.truncate(MOST_OPEN - 1);
        open.push_front((self, why.clone()));
        why
    }
}

impl BuildState {
    fn place(&mut self, instance: &Instance, sources: &dyn Sources) {
        let built = sources.built(instance.source, instance.placed_with());
        if let Some(step) = built
            .as_ref()
            .ok()
            .and_then(|built| override_failure(instance, built, sources))
        {
            self.override_failures.push((instance.id, step));
        }
        let source = built.and_then(|built| select(&instance.target, built));
        match source {
            Ok(source) if source.shape.faces().next().is_none() => {
                self.instance_errors.push((instance.id, SourceError::Empty));
            }
            Ok(source) => {
                let mut document = None;
                if instance.flexible.is_some() {
                    let as_document = sources.built(instance.source, PlacedWith::NOTHING);
                    document = Some(as_document.unwrap_or_else(|_| Arc::clone(&source)));
                    if let Some(inner) = sources.assembly(instance.source, instance.placed_with()) {
                        self.position_failures
                            .extend(position_failures(instance, &inner, sources));
                        self.flexible.push((instance.id, inner));
                    }
                }
                self.occurrences.push(Occurrence {
                    id: instance.id,
                    source,
                    placement: isometry(&instance.placement),
                    grounded: instance.grounded,
                    shown: false,
                    document,
                });
            }
            Err(e) => self.instance_errors.push((instance.id, e)),
        }
    }

    /// How many joints but `edited` don't hold with the others.
    fn others_open(&self, edited: Uuid) -> usize {
        let open = |e: &JointError| matches!(e, JointError::Conflict(_) | JointError::Limits(_));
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
        }
    }

    fn occurrence(&self, instance: Uuid) -> Option<&Occurrence> {
        self.jointed().occurrence(instance)
    }

    fn group_of(&self, instance: Uuid) -> Uuid {
        self.jointed().group_of(instance)
    }

    fn snap_world_frame(&self, snap: &Snap) -> Result<Isometry3<f64>, JointError> {
        let occurrence = self
            .occurrence(snap.instance)
            .ok_or(JointError::MissingPart)?;
        Ok(snap.frame_on(occurrence)?)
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
                .map(|r| o.placed_reference(r))
                .any(|r| names.found_by_fingerprint(&r) || names.repaired_by_neighbors(&r))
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
            self.jointed().group_grounded(moving_group),
            self.jointed().group_grounded(fixed_group),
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
        } else if self.together {
            self.close(joint, applied);
            return;
        } else if !constraint.holds(&self.poses()) {
            if parts.iter().all(|p| self.jointed().grounded(*p)) {
                self.joint_errors.push((joint.id, JointError::BothGrounded));
                return;
            }
            let groups = [moving_group, fixed_group];
            if !self.solve_joints(constraint, groups) {
                let holding = self.holding(parts);
                self.joint_errors
                    .push((joint.id, JointError::Conflict(holding)));
                return;
            }
        }
        if moving_group != fixed_group {
            self.joined.insert(moving_group, fixed_group);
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

    /// Applies `joint`, which closes a loop, moving the parts of the loop so that all joints hold
    /// within their limits. Leaves them where they were when they can't.
    fn close(&mut self, joint: &Joint, applied: AppliedJoint) {
        let parts = applied.parts();
        if parts.iter().all(|part| self.jointed().grounded(*part))
            && !applied.constraint.holds(&self.poses())
        {
            self.joint_errors.push((joint.id, JointError::BothGrounded));
            return;
        }
        let closing = self.with(applied, joint.name.clone());
        let known = closing.known();
        let places = if known.is_none() {
            together::close(closing.jointed(), closing.before())
        } else {
            None
        };
        let Some(places) = places else {
            let why = known.unwrap_or_else(|| {
                self.open.push((self.joint_errors.len(), closing));
                JointError::Conflict(self.holding(parts))
            });
            self.joint_errors.push((joint.id, why));
            return;
        };
        for occurrence in &mut self.occurrences {
            if let Some(place) = places.get(&occurrence.id) {
                occurrence.placement = *place;
            }
        }
        let [first, second] = parts.map(|part| self.group_of(part));
        if first != second {
            self.joined.insert(first, second);
        }
        self.joint_moves.push((joint.id, None));
        self.applied.extend(closing.applied.into_iter().next_back());
        self.names.push(joint.name.clone());
    }

    /// The groups of the parts of `closing` with their joints and it as the last.
    fn with(&self, closing: AppliedJoint, name: String) -> LoopParts {
        let groups = closing.parts().map(|part| self.group_of(part));
        let within = |part: Uuid| groups.contains(&self.group_of(part));
        let occurrences = self.occurrences.iter().filter(|o| within(o.id));
        let mut parts = LoopParts {
            occurrences: occurrences.clone().cloned().collect(),
            stand: occurrences
                .map(|o| (o.id, o.placement, o.grounded))
                .collect(),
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
        parts.moves = parts.jointed().hung();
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

    fn poses(&self) -> BTreeMap<Uuid, Isometry3<f64>> {
        self.occurrences
            .iter()
            .map(|o| (o.id, o.placement))
            .collect()
    }

    /// Solves `added` with every joint already holding the instances of
    /// `groups`, moving those that are not grounded. Leaves the placements
    /// as they were when the joints can't all hold.
    fn solve_joints(&mut self, added: &JointConstraint, groups: [Uuid; 2]) -> bool {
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
            .filter(|p| groups.contains(&self.group_of(*p)) && !self.jointed().grounded(*p))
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

    fn into_built(mut self, hidden: Option<&BTreeSet<Uuid>>) -> BuiltAssembly {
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
        let mut shape = Compound::builder();
        let mut names = Vec::new();
        for occurrence in &mut self.occurrences {
            if hidden.is_some_and(|h| h.contains(&occurrence.id)) {
                continue;
            }
            match occurrence.placed() {
                Some((placed, placed_names)) => {
                    shape.add(&placed);
                    names.push(placed_names);
                    occurrence.shown = true;
                }
                None => self
                    .instance_errors
                    .push((occurrence.id, SourceError::Placement)),
            }
        }
        BuiltAssembly {
            model: Arc::new(BuiltModel {
                shape: shape.build(),
                occurrences: self.occurrences,
                names: joined_names(&names),
                errors: Vec::new(),
                warnings: Vec::new(),
                notes: Vec::new(),
                sketch_frames: Vec::new(),
                sketches: Vec::new(),
                datum_frames: Vec::new(),
                images: Vec::new(),
                bodies: Vec::new(),
                unpreviewed_bodies: None,
                origins: modeling_module::body::Origins::default(),
                preview: None,
                derived: Derived::default(),
            }),
            instance_errors: self.instance_errors,
            override_failures: self.override_failures,
            position_failures: self.position_failures,
            joint_errors: self.joint_errors,
            joint_warnings: self.joint_warnings,
            input_errors: self.input_errors,
            joint_moves: self.joint_moves,
            seated: self.seated,
            joined: self.joined,
            applied,
            flexible: self.flexible,
            freedoms: OnceLock::new(),
            held: OnceLock::new(),
        }
    }
}
