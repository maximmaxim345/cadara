//! Building an assembly: its instances placed and its joints solved.

use crate::assembly::{Assembly, Instance, InstanceTarget};
use crate::flexible::{Flexible, PlacedWith};
use crate::freedom::Freedom;
use crate::held::HeldNumber;
use crate::joint::{Joint, JointAxis, JointKind, JointLimits, Limits, Snap};
use crate::joint_solver::{self, JointConstraint};
use crate::linkage::{AppliedLink, Before, Bodies, Closed, Edited, JointValue, Jointed, Stand};
use crate::motion_link::{LinkError, MotionLink};
use crate::number::{axis_index, Expressions, Number, Numbered};
use crate::session::{splice, AssemblySession, DraftItem, Items, ShownSession};
use crate::swing::{BallTurn, Swing, MOST_TILT};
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
    /// each with the instances from that one down to the assembly holding the joint. Also the
    /// motion links that don't hold there, or only with a joint off its position.
    pub position_failures: Vec<(Vec<Uuid>, Uuid)>,
    pub joint_errors: Vec<(Uuid, JointError)>,
    pub link_errors: Vec<(Uuid, LinkError)>,
    /// The motion links that hold only with a joint off the position it has for a flexible instance.
    pub displacing: Vec<Uuid>,
    /// Joints with a snap found by its position instead of its name, which may be the wrong one, each with that snap's index.
    pub joint_warnings: Vec<(Uuid, usize)>,
    /// Instances and joints with an expression that does not evaluate, which keep their stored value.
    pub input_errors: Vec<(Uuid, InputError)>,
    /// Per applied joint, the instance its angle and offset move, the one of its two that hangs on
    /// the group's grounded part or root through it, `None` when it closed a loop.
    pub joint_moves: Vec<(Uuid, Option<Uuid>)>,
    /// Joints whose cylinder end seats a boss in a hole, see [`Joint::seats_inside`].
    pub seated: Vec<Uuid>,
    /// The placed instances, and the parts of opened ones that joints move, see [`Self::opens`].
    pub(crate) stands: Vec<Stand>,
    /// Parts joined into a group, each pointing towards its group's root.
    pub(crate) joined: HashMap<Uuid, Uuid>,
    /// The applied joints, with those inside the opened instances.
    pub(crate) applied: Vec<AppliedJoint>,
    /// Per applied joint the part it moves, see `joint_moves`.
    pub(crate) moves: Vec<(Uuid, Option<Uuid>)>,
    /// Per part and joint inside an opened instance the instances from that one down to it,
    /// itself as the last.
    pub(crate) paths: Vec<(Uuid, Vec<Uuid>)>,
    /// The motion links that hold.
    pub(crate) motion_links: Vec<AppliedLink>,
    /// The flexible instances, each with its source as it places it.
    pub(crate) flexible: Vec<(Uuid, Arc<Self>)>,
    /// How far each instance can move, found when a view first asks.
    pub(crate) freedoms: OnceLock<HashMap<Uuid, Freedom>>,
    /// The numbers the other joints hold off their expression, found when a view first asks.
    pub(crate) held: OnceLock<Vec<HeldNumber>>,
}

/// A joint as it holds the built placements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct AppliedJoint {
    pub id: Uuid,
    pub name: String,
    pub constraint: JointConstraint,
    pub angle_deg: f64,
    pub swing: Swing,
    /// The angle a motion link turned it to, which tells its whole turns.
    pub counted_deg: Option<f64>,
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

/// How a joint of `kind` turns its first snap about or off `axis` at `turn`.
fn rest_turn(kind: JointKind, axis: JointAxis, turn: BallTurn) -> UnitQuaternion<f64> {
    if kind.swings() {
        let frame = axis.ball_frame();
        frame * turn.rotation() * frame.inverse()
    } else {
        UnitQuaternion::from_scaled_axis(axis.direction() * turn.angle_deg.to_radians())
    }
}

impl AppliedJoint {
    /// `joint` between `parts` with its snaps at `frames` in them, its axis set once all joints stand.
    pub fn of(joint: &Joint, parts: [Uuid; 2], frames: [Isometry3<f64>; 2], seated: bool) -> Self {
        Self {
            id: joint.id,
            name: joint.name.clone(),
            constraint: JointConstraint {
                kind: joint.kind,
                parts,
                frames,
                rest: Isometry3::from_parts(
                    Translation3::from(Vector3::from(joint.offset)),
                    rest_turn(joint.kind, joint.axis, joint.ball_turn()),
                ),
                facing: joint.facing(seated),
                axis: joint.axis_frame(),
            },
            angle_deg: joint.angle_deg,
            counted_deg: None,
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

    /// This joint standing elsewhere, as far as its limits let it.
    pub fn at(&self, value: JointValue) -> Self {
        let mut moved = self.clone();
        moved.angle_deg = self.limits.angle.clamp(value.angle_deg);
        moved.offset = self.limits.offset.clamp(value.offset);
        moved.counted_deg = None;
        let mut shift = self.constraint.rest.translation.vector;
        shift[axis_index(self.along)] = moved.offset;
        if self.kind().slides_across() {
            let across = self.along.across().into_iter().zip(self.limits.across);
            for ((axis, limits), to) in across.zip(value.across) {
                shift[axis_index(axis)] = limits.clamp(to);
            }
        }
        if self.kind().swings() {
            let most = self.limits.tilt.unwrap_or(MOST_TILT);
            moved.swing = Swing {
                tilt_deg: value.swing.tilt_deg.min(most),
                ..value.swing
            };
        }
        let turn = rest_turn(self.kind(), self.along, moved.ball_turn());
        moved.constraint.rest = Isometry3::from_parts(shift.into(), turn);
        moved
    }

    /// Where it is stored to stand.
    pub fn value(&self) -> JointValue {
        JointValue::of(self.id, self.stored())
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
    link_errors: Vec<(Uuid, LinkError)>,
    displacing: Vec<Uuid>,
    joint_warnings: Vec<(Uuid, usize)>,
    input_errors: Vec<(Uuid, InputError)>,
    joint_moves: Vec<(Uuid, Option<Uuid>)>,
    seated: Vec<Uuid>,
    stands: Vec<Stand>,
    joined: Vec<(Uuid, Uuid)>,
    applied: Vec<AppliedJoint>,
    moves: Vec<(Uuid, Option<Uuid>)>,
    paths: Vec<(Uuid, Vec<Uuid>)>,
    motion_links: Vec<AppliedLink>,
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
            link_errors: self.link_errors.clone(),
            displacing: self.displacing.clone(),
            joint_warnings: self.joint_warnings.clone(),
            input_errors: self.input_errors.clone(),
            joint_moves: self.joint_moves.clone(),
            seated: self.seated.clone(),
            stands: self.stands.clone(),
            joined: self.joined.iter().map(|(a, b)| (*a, *b)).collect(),
            applied: self.applied.clone(),
            moves: self.moves.clone(),
            paths: self.paths.clone(),
            motion_links: self.motion_links.clone(),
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
            link_errors: self.link_errors,
            displacing: self.displacing,
            joint_warnings: self.joint_warnings,
            input_errors: self.input_errors,
            joint_moves: self.joint_moves,
            seated: self.seated,
            stands: self.stands,
            joined: self.joined.into_iter().collect(),
            applied: self.applied,
            moves: self.moves,
            paths: self.paths,
            motion_links: self.motion_links,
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
        self.build_standing(session, Vec::new(), sources)
    }

    /// Like [`Self::build_shown`] as an instance with `flexible` places it, see [`Self::flexed`].
    /// The joints keep the values it gives them where a loop or a motion link leaves them there,
    /// those that apply first before the others, and joints without one follow.
    #[must_use]
    pub fn build_flexed(
        &self,
        flexible: &Flexible,
        session: Option<ShownSession<'_>>,
        sources: &dyn Sources,
    ) -> BuiltAssembly {
        let positions = flexible.effective(self).numbers().collect();
        (self.flexed(flexible)).build_standing(session, positions, sources)
    }

    fn build_standing(
        &self,
        session: Option<ShownSession<'_>>,
        positions: Vec<(Uuid, Number)>,
        sources: &dyn Sources,
    ) -> BuiltAssembly {
        let mut items = Items::of(self);
        if let Some(draft) = session.and_then(|s| s.draft) {
            draft.splice_into(&mut items);
        }
        for dragged in session.iter().flat_map(|s| s.drag) {
            dragged.splice_into(&mut items);
        }
        for played in session.iter().flat_map(|s| s.animated) {
            // An animation shows the values it plays, not those its expressions give.
            let played = Joint {
                expressions: Expressions::default(),
                ..played.clone()
            };
            splice(&mut items.joints, &played, |j| j.id);
        }
        let mut state = BuildState {
            positions,
            ..BuildState::default()
        };
        for instance in &items.instances {
            let (resolved, error) = instance.resolved(self.parameters());
            state.input_errors.extend(error.map(|e| (instance.id, e)));
            state.place(&resolved, sources);
        }
        state.together = self.solves_together();
        if state.together {
            state.open_flexible(&items.joints, &|id| around(&items.instances, id));
            let placed = state.stands.iter();
            state.placements = placed.map(|part| (part.id, part.placement)).collect();
            match session.and_then(|s| s.draft) {
                Some(DraftItem::Joint(joint)) => {
                    let before = self.joint(joint.id).filter(|b| b.axis == joint.axis);
                    state.edited.push(Edited {
                        joint: joint.id,
                        before: before.map(|before| before.resolved(self.parameters()).0.set_to()),
                    });
                }
                Some(DraftItem::Instance(instance)) => {
                    if let Some(stored) = self.instance(instance.id) {
                        let edits = session.map_or(&[][..], |s| s.positions);
                        state.edited = state.edited_inside(stored, edits, sources);
                    }
                }
                Some(DraftItem::MotionLink(_)) | None => {}
            }
        }
        let mut built = self.joined(&state, items.joints, &items.motion_links);
        built.name_conflicts();
        built.into_built(session.map(|s| s.hidden))
    }

    /// `state` with all `joints` applied to its parts, then all `links` between them.
    fn joined(
        &self,
        state: &BuildState,
        mut joints: Vec<Joint>,
        links: &[MotionLink],
    ) -> BuildState {
        let joined = |joints: &[Joint]| {
            let mut state = state.clone();
            for joint in joints {
                let (resolved, error) = joint.resolved(self.parameters());
                state.input_errors.extend(error.map(|e| (joint.id, e)));
                state.join(&resolved);
            }
            for link in links {
                state.link(link, joints);
            }
            state
        };
        let built = joined(&joints);
        // Only the state that is shown searches what its joints conflict with.
        let edited = (state.edited.iter().map(|edited| edited.joint))
            .find(|edited| joints.iter().any(|joint| joint.id == *edited));
        if let Some(edited) = edited.filter(|edited| built.others_open(*edited) > 0) {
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
    /// The parts come from `built`, a build of this assembly with any joint values, also those
    /// inside its flexible instances. Empty when
    /// `edited` fails.
    #[must_use]
    pub fn settled(&self, edited: &Joint, built: &BuiltAssembly) -> Vec<JointValue> {
        let mut state = BuildState {
            together: true,
            edited: vec![Edited {
                joint: edited.id,
                before: (self.joint(edited.id))
                    .map(|before| before.resolved(self.parameters()).0.set_to()),
            }],
            flexible: built.flexible.clone(),
            ..BuildState::default()
        };
        for instance in self.instances() {
            let part = built.model.occurrences.iter().find(|o| o.id == instance.id);
            let (resolved, _) = instance.resolved(self.parameters());
            if let Some(part) = part {
                state.add(Occurrence {
                    placement: isometry(&resolved.placement),
                    ..part.clone()
                });
            }
        }
        let mut joints = self.joints().to_vec();
        splice(&mut joints, edited, |j| j.id);
        state.open_flexible(&joints, &|id| around(self.instances(), id));
        let placed = state.stands.iter();
        state.placements = placed.map(|part| (part.id, part.placement)).collect();
        let links = if self.solves_together() {
            self.motion_links()
        } else {
            &[]
        };
        let mut state = self.joined(&state, joints, links);
        state.moves = state.jointed().hung();
        let bodies = Bodies::of(state.jointed());
        let Some(own) = state.applied.iter().position(|j| j.id == edited.id) else {
            return Vec::new();
        };
        let loops = bodies.loops.iter().find(|l| l.has(own));
        (state.applied.iter().enumerate())
            .filter(|(index, _)| *index == own || loops.is_some_and(|l| l.has(*index)))
            .filter(|(_, joint)| self.joint(joint.id).is_some())
            .map(|(_, joint)| {
                if bodies.stands_as_stored(joint) {
                    joint.value()
                } else {
                    bodies.value(joint)
                }
            })
            .collect()
    }
}

/// What a message calls the flexible one of `instances` with `id`, whose joints it names.
fn around(instances: &[Instance], id: Uuid) -> String {
    (instances.iter().find(|instance| instance.id == id))
        .filter(|instance| !instance.name.is_empty())
        .map_or_else(|| "a sub-assembly".into(), |i| i.name.clone())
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

/// The joints and motion links of the flexible `instance`'s assembly, and of flexible ones farther
/// down, that hold in its document but not in `inner`, see [`BuiltAssembly::position_failures`].
fn position_failures(
    instance: &Instance,
    inner: &BuiltAssembly,
    sources: &dyn Sources,
) -> Vec<(Vec<Uuid>, Uuid)> {
    if inner.joint_errors.is_empty()
        && inner.link_errors.is_empty()
        && inner.displacing.is_empty()
        && inner.position_failures.is_empty()
    {
        return Vec::new();
    }
    let Some(own) = sources.assembly(instance.source, PlacedWith::NOTHING) else {
        return Vec::new();
    };
    let here = (inner.joint_errors.iter())
        .filter(|(joint, _)| own.joint_errors.iter().all(|(failed, _)| failed != joint))
        .map(|(joint, _)| (vec![instance.id], *joint));
    let links = (inner.link_errors.iter())
        .filter(|(link, _)| own.link_errors.iter().all(|(failed, _)| failed != link))
        .map(|(link, _)| link)
        .chain(&inner.displacing)
        .map(|link| (vec![instance.id], *link));
    let farther = (inner.position_failures.iter())
        .filter(|failure| !own.position_failures.contains(failure))
        .map(|(path, joint)| ([&[instance.id], &path[..]].concat(), *joint));
    here.chain(links).chain(farther).collect()
}

#[derive(Clone, Default)]
pub(crate) struct BuildState {
    /// Whether every joint is solved with all others, see [`Joint::together`].
    together: bool,
    /// The joints whose values the open dialog sets, in an assembly solved together.
    edited: Vec<Edited>,
    /// The numbers of joints a flexible instance gives values of its own.
    positions: Vec<(Uuid, Number)>,
    /// The stored placements, in an assembly solved together.
    placements: HashMap<Uuid, Isometry3<f64>>,
    /// Placed instances in list order, as the joints find them.
    pub occurrences: Vec<Occurrence>,
    /// Where the joints applied so far put them.
    pub stands: Vec<Stand>,
    /// Parts joined so far, each pointing towards its rigid group's root.
    pub joined: HashMap<Uuid, Uuid>,
    /// Every joint applied so far, its axis found once all parts are placed.
    pub applied: Vec<AppliedJoint>,
    /// Per applied joint the part it moves.
    pub moves: Vec<(Uuid, Option<Uuid>)>,
    seated: Vec<Uuid>,
    instance_errors: Vec<(Uuid, SourceError)>,
    override_failures: Vec<(Uuid, Uuid)>,
    position_failures: Vec<(Vec<Uuid>, Uuid)>,
    joint_errors: Vec<(Uuid, JointError)>,
    /// The motion links applied so far.
    pub motion_links: Vec<AppliedLink>,
    link_errors: Vec<(Uuid, LinkError)>,
    displacing: Vec<Uuid>,
    /// The motion links that did not hold, as places in `link_errors`, whose cause isn't found yet.
    loose: Vec<(usize, LoopParts)>,
    /// The joints that closed no loop, as places in `joint_errors`, whose cause isn't found yet.
    open: Vec<(usize, LoopParts)>,
    joint_warnings: Vec<(Uuid, usize)>,
    input_errors: Vec<(Uuid, InputError)>,
    pub flexible: Vec<(Uuid, Arc<BuiltAssembly>)>,
    /// See [`BuiltAssembly::paths`].
    pub paths: Vec<(Uuid, Vec<Uuid>)>,
    /// Where the parts of opened instances lie in them without the joints around.
    pub inside: HashMap<Uuid, Isometry3<f64>>,
}

/// Two groups of parts with their joints, or one, whose last joint closes a loop.
#[derive(Clone)]
struct LoopParts {
    stands: Vec<Stand>,
    applied: Vec<AppliedJoint>,
    links: Vec<AppliedLink>,
    /// Whether the last of `links` is to hold, else the last joint.
    linking: bool,
    moves: Vec<(Uuid, Option<Uuid>)>,
    joined: HashMap<Uuid, Uuid>,
    placements: HashMap<Uuid, Isometry3<f64>>,
    edited: Vec<Edited>,
    positions: Vec<(Uuid, Number)>,
}

/// The loops that did not close lately, with why, since each frame of a drag elsewhere in the
/// assembly builds them again.
static OPEN: Mutex<VecDeque<(LoopParts, Failure)>> = Mutex::new(VecDeque::new());
/// The most loops [`OPEN`] keeps.
const MOST_OPEN: usize = 16;

fn open() -> std::sync::MutexGuard<'static, VecDeque<(LoopParts, Failure)>> {
    OPEN.lock()
        .expect("no code panics while holding the open loops")
}

impl LoopParts {
    fn jointed(&self) -> Jointed<'_> {
        Jointed {
            stands: &self.stands,
            applied: &self.applied,
            moves: &self.moves,
            joined: &self.joined,
            links: &self.links,
        }
    }

    fn before(&self) -> Before<'_> {
        Before {
            placements: &self.placements,
            edited: &self.edited,
            positions: &self.positions,
        }
    }

    /// Whether the solver gives the same for `other`.
    fn same(&self, other: &Self) -> bool {
        self.applied == other.applied
            && self.links == other.links
            && self.linking == other.linking
            && self.moves == other.moves
            && self.joined == other.joined
            && self.placements == other.placements
            && self.edited == other.edited
            && self.positions == other.positions
            && self.stands == other.stands
    }

    /// Why its last joint or motion link doesn't hold, if that was found lately.
    fn known(&self) -> Option<Failure> {
        (open().iter())
            .find(|(parts, _)| parts.same(self))
            .map(|(_, why)| why.clone())
    }

    /// Finds why its last joint or motion link doesn't hold.
    fn why_open(self) -> Failure {
        let why = if self.linking {
            together::why_loose(self.jointed(), self.before())
        } else {
            together::why_open(self.jointed(), self.before())
        };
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
                self.add(Occurrence {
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

    fn add(&mut self, part: Occurrence) {
        self.stands.push(Stand::of(&part));
        self.occurrences.push(part);
    }

    /// How many joints but `edited` don't hold with the others.
    fn others_open(&self, edited: Uuid) -> usize {
        let open = |e: &JointError| matches!(e, JointError::Conflict(_) | JointError::Limits(_));
        (self.joint_errors.iter())
            .filter(|(joint, e)| *joint != edited && open(e))
            .count()
    }

    pub fn jointed(&self) -> Jointed<'_> {
        Jointed {
            stands: &self.stands,
            applied: &self.applied,
            moves: &self.moves,
            joined: &self.joined,
            links: &self.motion_links,
        }
    }

    pub fn occurrence(&self, instance: Uuid) -> Option<&Occurrence> {
        self.occurrences.iter().find(|o| o.id == instance)
    }

    fn group_of(&self, instance: Uuid) -> Uuid {
        self.jointed().group_of(instance)
    }

    /// The frame of `snap`, which holds `part`.
    fn snap_world_frame(&self, snap: &Snap, part: Uuid) -> Result<Isometry3<f64>, JointError> {
        let occurrence = self
            .occurrence(snap.instance)
            .ok_or(JointError::MissingPart)?;
        let placed = Occurrence {
            placement: (self.inside.get(&part)).map_or_else(
                || self.pose(part),
                |inside| self.pose(part) * inside.inverse(),
            ),
            ..occurrence.clone()
        };
        Ok(snap.frame_on(&placed)?)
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
        let parts = [first, second].map(|snap| self.part_of(snap));
        let frames = self
            .snap_world_frame(first, parts[0])
            .and_then(|f| Ok((f, self.snap_world_frame(second, parts[1])?)));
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
        let frames = [
            self.pose(parts[0]).inverse() * first_frame,
            self.pose(parts[1]).inverse() * second_frame,
        ];
        let applied = AppliedJoint::of(joint, parts, frames, seated);
        let constraint = &applied.constraint;
        let (mut moving_group, mut fixed_group) =
            (self.group_of(parts[0]), self.group_of(parts[1]));
        let grounded = [
            self.jointed().group_grounded(moving_group),
            self.jointed().group_grounded(fixed_group),
        ];
        let mut moved = None;
        if moving_group != fixed_group && !(grounded[0] && grounded[1]) {
            let mut delta =
                second_frame * constraint.rest * constraint.facing * first_frame.inverse();
            moved = Some(parts[0]);
            if grounded[0] {
                std::mem::swap(&mut moving_group, &mut fixed_group);
                delta = delta.inverse();
                moved = Some(parts[1]);
            }
            for index in 0..self.stands.len() {
                if self.group_of(self.stands[index].id) == moving_group {
                    let stand = &mut self.stands[index];
                    stand.placement = delta * stand.placement;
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
        self.moves.push((joint.id, moved));
        self.applied.push(applied);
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
        self.applied[holding].name.clone()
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
        let closing = self.with(applied);
        let known = closing.known();
        let goes = if known.is_none() {
            together::close(closing.jointed(), closing.before())
        } else {
            None
        };
        let Some(goes) = goes else {
            let holding = self.holding(parts);
            let why = if let Some(known) = known {
                known.of_joint(holding)
            } else {
                self.open.push((self.joint_errors.len(), closing));
                JointError::Conflict(holding)
            };
            self.joint_errors.push((joint.id, why));
            return;
        };
        let [first, second] = parts.map(|part| self.group_of(part));
        if first != second {
            self.joined.insert(first, second);
        }
        self.moves.push((joint.id, None));
        self.applied.extend(closing.applied.into_iter().next_back());
        self.go(goes);
    }

    fn go(&mut self, goes: Closed) {
        for stand in &mut self.stands {
            if let Some(place) = goes.places.get(&stand.id) {
                stand.placement = *place;
            }
        }
        for (joint, angle) in goes.angles {
            let applied = self.applied.iter_mut().find(|j| j.id == joint);
            applied.expect("a loop turns applied joints").counted_deg = Some(angle);
        }
    }

    /// Applies `link`, moving the parts of its joints so that it holds with all of them within
    /// their limits. Leaves them where they were when they can't.
    fn link(&mut self, link: &MotionLink, joints: &[Joint]) {
        if link.motion.both().is_none() {
            return;
        }
        if !self.together {
            self.link_errors.push((link.id, LinkError::NotTogether));
            return;
        }
        if let Err(e) = self.try_link(link, joints) {
            self.link_errors.push((link.id, e));
        }
    }

    fn try_link(&mut self, link: &MotionLink, joints: &[Joint]) -> Result<(), LinkError> {
        let mut groups = Vec::new();
        for side in link.motion.sides.iter().flatten() {
            let joint = joints.iter().find(|joint| joint.id == side.joint);
            let joint = joint.ok_or(LinkError::MissingJoint)?;
            if !joint.motions().contains(&side.number) {
                let name = joint.name.clone();
                return Err(match side.number {
                    _ if joint.kind.swings() => LinkError::Ball(name),
                    Number::Angle => LinkError::NoAngle(name),
                    _ if joint.kind.slides_across() => LinkError::Across(name),
                    _ => LinkError::NoOffset(name),
                });
            }
            let applied = self.applied.iter().position(|j| j.id == side.joint);
            let applied = applied.ok_or_else(|| LinkError::FailedJoint(joint.name.clone()))?;
            if Bodies::of(self.jointed()).between_fixed(applied) {
                return Err(LinkError::Fixed(joint.name.clone()));
            }
            if !(side.per.is_finite() && side.per > 0.0) {
                return Err(LinkError::Ratio);
            }
            groups.push(self.group_of(self.applied[applied].parts()[0]));
        }
        if let Some([first, second]) = link.motion.both() {
            if (first.joint, first.number) == (second.joint, second.number) {
                return Err(LinkError::SameMotion);
            }
        }
        let mut parts = self.of_groups(groups);
        parts.links.push(AppliedLink {
            id: link.id,
            name: link.name.clone(),
            motion: link.motion.clone(),
        });
        parts.linking = true;
        let known = parts.known();
        let goes = if known.is_none() {
            together::link(parts.jointed(), parts.before())
        } else {
            None
        };
        let Some(goes) = goes else {
            return Err(known.map_or_else(
                || {
                    self.loose.push((self.link_errors.len(), parts));
                    Failure::Conflict(None).of_link()
                },
                Failure::of_link,
            ));
        };
        let stood = self.at_positions();
        self.go(goes);
        let stand = self.at_positions();
        if stood.iter().any(|position| !stand.contains(position)) {
            self.displacing.push(link.id);
        }
        self.motion_links.extend(parts.links.pop());
        Ok(())
    }

    /// The positions a flexible instance gives joints that they stand at.
    fn at_positions(&self) -> Vec<(Uuid, Number)> {
        let bodies = Bodies::of(self.jointed());
        let stands = |(joint, number): &(Uuid, Number)| {
            let applied = self.applied.iter().find(|applied| applied.id == *joint);
            applied.is_some_and(|applied| bodies.number_as_stored(applied, *number))
        };
        self.positions.iter().copied().filter(stands).collect()
    }

    /// The groups of the parts of `closing` with their joints and it as the last.
    fn with(&self, closing: AppliedJoint) -> LoopParts {
        let groups = closing.parts().map(|part| self.group_of(part));
        let mut parts = self.of_groups(groups.to_vec());
        parts.moves.push((closing.id, None));
        parts.applied.push(closing);
        parts.moves = parts.jointed().hung();
        parts
    }

    /// `groups` and those motion links hold with them, with their joints and links.
    fn of_groups(&self, groups: Vec<Uuid>) -> LoopParts {
        let groups = self.jointed().linked_groups(groups);
        let within = |part: Uuid| groups.contains(&self.group_of(part));
        let mut parts = LoopParts {
            stands: (self.stands.iter().filter(|part| within(part.id)))
                .cloned()
                .collect(),
            applied: Vec::new(),
            links: Vec::new(),
            linking: false,
            moves: Vec::new(),
            joined: (self.joined.iter().filter(|(part, _)| within(**part)))
                .map(|(part, on)| (*part, *on))
                .collect(),
            placements: (self.placements.iter().filter(|(part, _)| within(**part)))
                .map(|(part, at)| (*part, *at))
                .collect(),
            edited: self.edited.clone(),
            positions: self.positions.clone(),
        };
        for (applied, moves) in self.applied.iter().zip(&self.moves) {
            if within(applied.parts()[0]) {
                parts.applied.push(applied.clone());
                parts.moves.push(*moves);
            }
        }
        for link in &self.motion_links {
            let sides = link.motion.sides.iter().flatten();
            if (parts.applied.iter()).any(|joint| sides.clone().any(|s| s.joint == joint.id)) {
                parts.links.push(link.clone());
            }
        }
        parts.moves = parts.jointed().hung();
        parts
    }

    /// Finds which joints or limits each joint that closed no loop and each motion link that
    /// moved nothing can't hold with.
    fn name_conflicts(&mut self) {
        for (index, parts) in std::mem::take(&mut self.open) {
            if let JointError::Conflict(holding) = &mut self.joint_errors[index].1 {
                let holding = std::mem::take(holding);
                self.joint_errors[index].1 = parts.why_open().of_joint(holding);
            }
        }
        for (index, parts) in std::mem::take(&mut self.loose) {
            self.link_errors[index].1 = parts.why_open().of_link();
        }
    }

    pub fn pose(&self, part: Uuid) -> Isometry3<f64> {
        (self.jointed().stand(part)).map_or_else(Isometry3::identity, |part| part.placement)
    }

    fn poses(&self) -> BTreeMap<Uuid, Isometry3<f64>> {
        (self.stands.iter())
            .map(|part| (part.id, part.placement))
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
        let free: Vec<Uuid> = (self.stands.iter())
            .map(|part| part.id)
            .filter(|p| groups.contains(&self.group_of(*p)) && !self.jointed().grounded(*p))
            .collect();
        let mut poses = self.poses();
        if !joint_solver::solve(&joints, &mut poses, &free) {
            return false;
        }
        for stand in &mut self.stands {
            stand.placement = poses[&stand.id];
        }
        true
    }

    fn into_built(mut self, hidden: Option<&BTreeSet<Uuid>>) -> BuiltAssembly {
        self.moves = self.jointed().hung();
        self.pose_opened();
        for index in 0..self.occurrences.len() {
            self.occurrences[index].placement = self.pose(self.occurrences[index].id);
        }
        let around = |part: Uuid| {
            let path = self.paths.iter().find(|(id, _)| *id == part);
            path.map_or(part, |(_, path)| path[0])
        };
        let joint_moves = (self.moves.iter())
            .filter(|(joint, _)| around(*joint) == *joint)
            .map(|(joint, moved)| (*joint, moved.map(around)))
            .collect();
        let shown = |part: Uuid| hidden.is_none_or(|h| !h.contains(&part));
        let (model, misplaced) = placed_model(self.occurrences, &shown);
        self.instance_errors
            .extend(misplaced.map(|part| (part, SourceError::Placement)));
        let mut built = BuiltAssembly {
            model: Arc::new(model),
            instance_errors: self.instance_errors,
            override_failures: self.override_failures,
            position_failures: self.position_failures,
            joint_errors: self.joint_errors,
            link_errors: self.link_errors,
            displacing: self.displacing,
            joint_warnings: self.joint_warnings,
            input_errors: self.input_errors,
            joint_moves,
            seated: self.seated,
            stands: self.stands,
            joined: self.joined,
            applied: self.applied,
            moves: self.moves,
            paths: self.paths,
            motion_links: self.motion_links,
            flexible: self.flexible,
            freedoms: OnceLock::new(),
            held: OnceLock::new(),
        };
        built.find_axes();
        built
    }
}

/// `occurrences` as one compound of those `shown`, and the ones the kernel can't place.
fn placed_model(
    mut occurrences: Vec<Occurrence>,
    shown: &dyn Fn(Uuid) -> bool,
) -> (BuiltModel, impl Iterator<Item = Uuid>) {
    let mut shape = Compound::builder();
    let mut names = Vec::new();
    let mut misplaced = Vec::new();
    for occurrence in &mut occurrences {
        occurrence.shown = false;
        if !shown(occurrence.id) {
            continue;
        }
        if let Some((placed, placed_names)) = occurrence.placed() {
            shape.add(&placed);
            names.push(placed_names);
            occurrence.shown = true;
        } else {
            misplaced.push(occurrence.id);
        }
    }
    let model = BuiltModel {
        shape: shape.build(),
        occurrences,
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
    };
    (model, misplaced.into_iter())
}

impl BuiltAssembly {
    /// This assembly without a session, its instances at `occurrences` and their parts at `stands`.
    pub(crate) fn with_parts(
        &self,
        occurrences: Vec<Occurrence>,
        stands: Vec<Stand>,
        applied: Vec<AppliedJoint>,
        flexible: Vec<(Uuid, Arc<Self>)>,
    ) -> Self {
        let (model, _) = placed_model(occurrences, &|_| true);
        let mut built = Self {
            model: Arc::new(model),
            stands,
            applied,
            flexible,
            freedoms: OnceLock::new(),
            held: OnceLock::new(),
            ..self.clone()
        };
        built.find_axes();
        built
    }

    /// Finds the axes of the applied joints where the parts lie.
    fn find_axes(&mut self) {
        for index in 0..self.applied.len() {
            let joint = &self.applied[index];
            let constraint = &joint.constraint;
            let part = constraint.parts[1];
            let second = (self.jointed().stand(part))
                .map_or_else(Isometry3::identity, |part| part.placement)
                * constraint.frames[1];
            let mut axis =
                second * Isometry3::from_parts(constraint.rest.translation, constraint.axis);
            let mut across = (joint.along.across()).map(|axis| second.rotation * axis.direction());
            let reversed = self.moves[index].1 == Some(part);
            let ball = joint.kind().swings().then_some(BallFrame {
                frame: axis,
                reversed,
            });
            if ball.is_some() {
                axis *= joint.swing.rotation();
            }
            if reversed {
                axis *= UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI);
                across = across.map(std::ops::Neg::neg);
            }
            let joint = &mut self.applied[index];
            (joint.axis, joint.across, joint.ball) = (axis, across, ball);
        }
    }
}
