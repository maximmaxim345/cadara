//! Building an assembly: its instances placed, its joints solved and its patterns filled.

use crate::assembly::{Assembly, AssemblyTransaction, ImportedFile, Instance, InstanceTarget};
use crate::explosion::{Exploded, Explosion, Extent, Places, Trails};
use crate::flexible::{Flexible, PlacedWith};
use crate::freedom::Freedoms;
use crate::held::HeldNumber;
use crate::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits, Limits, Snap};
use crate::joint_solver::{self, JointConstraint, Solved, JOINT_TOLERANCE};
use crate::linkage::{
    standing, AppliedLink, Before, Bodies, Closed, Edited, JointValue, Jointed, Stand,
};
use crate::motion_link::{LinkError, MotionLink};
use crate::number::{axis_index, Expressions, Number, Numbered};
use crate::pattern::{
    copy_id, held_elsewhere, CopyKey, InstancePattern, InstancePatternKind, PatternError,
    PlacedCopy, MAX_COPIES,
};
use crate::session::{splice, AssemblySession, DraftItem, Items, ShownSession};
use crate::shared_data::OthersDraft;
use crate::swing::{BallTurn, Swing, MOST_TILT};
use crate::together;
use modeling_module::assembly_fault::AssemblyFault;
use modeling_module::body::{BodyId, FileColor};
use modeling_module::expression::Values;
use modeling_module::holes::ModelHoles;
use modeling_module::model_names::ModelNames;
use modeling_module::number::Unit;
use modeling_module::occurrence::{isometry, placement, CopyOf, Occurrence};
use modeling_module::operation::import::placement_colors;
use modeling_module::persistent_data::{BuiltModel, Derived, Lookups, ModelBounds};
use modeling_module::placement::Placement;
use modeling_module::snap::{found_on_wall, SnapError, SnapGeometry};
use modeling_module::step_error::{InputError, StepError};
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use module::DataSection;
use nalgebra::{Isometry3, Point3, Translation3, UnitQuaternion, Vector3};
use occara::shape::{Compound, Shape};
use occara::step::Srgb;
use project::{Attachment, AttachmentId, DataId};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use uuid::Uuid;

/// The most faces the shown parts of an assembly place. A page has at most 4 GB, so the web takes fewer.
pub const MAX_FACES: usize = if cfg!(target_family = "wasm") {
    50_000
} else {
    200_000
};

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

    /// The file `id` of the project, `None` when it holds none.
    fn attachment(&self, _id: AttachmentId) -> Option<Arc<Attachment>> {
        None
    }

    /// What fails inside `data` when it is an assembly, once [`Self::built`] built it.
    fn failures(&self, data: DataId) -> Vec<Failure> {
        let _ = data;
        Vec::new()
    }
}

fn too_many_faces() -> String {
    let desktop = if cfg!(target_family = "wasm") {
        " The desktop app shows more."
    } else {
        ""
    };
    let thousands = MAX_FACES / 1_000;
    format!("Not shown, since an assembly shows at most {thousands},000 faces. Hide or delete other parts to make room.{desktop}")
}

/// The colors the imported files of an assembly give its instances, each file read once.
struct FileColors<'a> {
    files: &'a [ImportedFile],
    read: HashMap<Uuid, HashMap<(String, u32), Srgb>>,
}

impl FileColors<'_> {
    fn of(&mut self, instance: &Instance, sources: &dyn Sources) -> Option<FileColor> {
        let origin = instance.origin.as_ref()?;
        let file = self.files.iter().find(|file| file.id == origin.file)?;
        let colors = self.read.entry(file.id).or_insert_with(|| {
            sources
                .attachment(file.attachment)
                .map_or_default(|contents| placement_colors(&contents, file.part.as_ref()))
        });
        if colors.is_empty() {
            return None;
        }
        let color = colors.get(&(origin.occurrence.clone(), origin.nth))?;
        Some(FileColor {
            color: *color,
            file: file.file_name.clone(),
        })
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
    #[error("This part has no body. Open it to model one or to bring back a suppressed step.")]
    Empty,
    #[error("The placed part doesn't build. Open it to fix it.")]
    Fails,
    #[error("The placed part builds nothing with these values. Change its parameters.")]
    NothingWithValues,
    #[error("The placed body is no longer in its part. Delete the row from the Parts panel.")]
    MissingBody,
    #[error("The part could not be placed there. Try another placement.")]
    Placement,
    #[error("{}", too_many_faces())]
    TooManyFaces,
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
    /// How far the snaps stay apart and what would close the joint.
    #[error("{0}, or pick another snap.")]
    Apart(String),
    #[error("This joint closes a loop of too many parts to solve. Build some of them as an assembly of their own.")]
    TooLarge,
}

#[derive(Debug, Clone)]
pub struct BuiltAssembly {
    /// The placed instances and copies as one compound, `occurrences` holding each instance and
    /// then each copy where it shows, which an exploded view moves away from [`Self::placement`].
    pub model: Arc<BuiltModel>,
    pub instance_errors: Vec<(Uuid, SourceError)>,
    /// What fails in and below the instances, without the parts that have no design yet.
    pub failures: Vec<Failure>,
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
    /// The copies the patterns placed, in the order of the model's occurrences.
    pub copies: Vec<PlacedCopy>,
    /// How many parts each pattern copies to a place, with those it copies from places left out.
    pub(crate) each_place: Vec<(Uuid, usize)>,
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
    /// Where the parts an exploded view moved stand when put together.
    pub(crate) together: Places,
    /// The way each of those parts took, empty while the exploded view shows no lines.
    pub trails: Trails,
    /// The flexible instances, each with its source as it places it.
    pub(crate) flexible: Vec<(Uuid, Arc<Self>)>,
    /// How far each instance and copy can move, found when a view first asks.
    pub(crate) freedoms: OnceLock<Freedoms>,
    /// The body of each part, found when a view first asks for the gears of a link.
    pub(crate) bodies: OnceLock<HashMap<Uuid, Option<Uuid>>>,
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
    failures: Vec<Failure>,
    override_failures: Vec<(Uuid, Uuid)>,
    position_failures: Vec<(Vec<Uuid>, Uuid)>,
    joint_errors: Vec<(Uuid, JointError)>,
    link_errors: Vec<(Uuid, LinkError)>,
    displacing: Vec<Uuid>,
    joint_warnings: Vec<(Uuid, usize)>,
    pub(crate) copies: Vec<PlacedCopy>,
    each_place: Vec<(Uuid, usize)>,
    pattern_errors: Vec<(Uuid, PatternError)>,
    pattern_warnings: Vec<Uuid>,
    input_errors: Vec<(Uuid, InputError)>,
    joint_moves: Vec<(Uuid, Option<Uuid>)>,
    seated: Vec<Uuid>,
    conflicts: Vec<(Uuid, Uuid, Isometry3<f64>)>,
    drafted_joint: Option<Joint>,
    stands: Vec<Stand>,
    joined: Vec<(Uuid, Uuid)>,
    applied: Vec<AppliedJoint>,
    moves: Vec<(Uuid, Option<Uuid>)>,
    paths: Vec<(Uuid, Vec<Uuid>)>,
    motion_links: Vec<AppliedLink>,
    together: Vec<(Uuid, Isometry3<f64>)>,
    trails: Vec<(Uuid, Vec<Vector3<f64>>)>,
    flexible: Vec<(Uuid, Self)>,
}

/// The way a part took in an exploded view, with its id.
pub type Trail = (Uuid, Vec<[f64; 3]>);

impl BuiltAssembly {
    /// The assembly the flexible `instance` places, in that assembly's own coordinates.
    #[must_use]
    pub fn inside(&self, instance: Uuid) -> Option<&Arc<Self>> {
        let (_, inner) = self.flexible.iter().find(|(id, _)| *id == instance)?;
        Some(inner)
    }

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

    /// Every placed part where it really stands.
    #[must_use]
    pub fn standing_parts(&self) -> Vec<Occurrence> {
        let mut parts = self.model.occurrences.clone();
        for part in &mut parts {
            part.placement = *self.together.get(&part.id).unwrap_or(&part.placement);
        }
        parts
    }

    /// Every placed part where the whole of `explosion` moves it, and the ways they took there,
    /// each from the middle of its part, without any when `explosion` shows none.
    #[must_use]
    pub fn apart(&self, explosion: &Explosion) -> (Vec<Occurrence>, Vec<Trail>) {
        let mut parts = self.standing_parts();
        let places = places(&parts);
        let middle = |part| self.middle(part);
        let mut ways = explosion.trails(&places, Extent::APART, &middle);
        ways.retain(|_, _| explosion.trails);
        let shifts = explosion.shifts(&places, Extent::APART, &middle);
        let mut trails = Vec::new();
        for part in &mut parts {
            let way = ways.get(&part.id).and_then(|way| -> Option<Vec<[f64; 3]>> {
                let from = self.middle(part.id)?;
                Some(way.iter().map(|by| (from + by).into()).collect())
            });
            trails.extend(way.map(|way| (part.id, way)));
            if let Some(shift) = shifts.get(&part.id) {
                part.placement.translation.vector += shift;
            }
        }
        (parts, trails)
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
            position_failures: self.position_failures.clone(),
            joint_errors: self.joint_errors.clone(),
            link_errors: self.link_errors.clone(),
            displacing: self.displacing.clone(),
            joint_warnings: self.joint_warnings.clone(),
            copies: self.copies.clone(),
            each_place: self.each_place.clone(),
            pattern_errors: self.pattern_errors.clone(),
            pattern_warnings: self.pattern_warnings.clone(),
            input_errors: self.input_errors.clone(),
            joint_moves: self.joint_moves.clone(),
            seated: self.seated.clone(),
            conflicts: self.conflicts.clone(),
            drafted_joint: self.drafted_joint.clone(),
            stands: self.stands.clone(),
            joined: self.joined.iter().map(|(a, b)| (*a, *b)).collect(),
            applied: self.applied.clone(),
            moves: self.moves.clone(),
            paths: self.paths.clone(),
            motion_links: self.motion_links.clone(),
            together: self.together.iter().map(|(a, b)| (*a, *b)).collect(),
            trails: self.trails.clone().into_iter().collect(),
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
            failures: self.failures,
            override_failures: self.override_failures,
            position_failures: self.position_failures,
            joint_errors: self.joint_errors,
            link_errors: self.link_errors,
            displacing: self.displacing,
            joint_warnings: self.joint_warnings,
            copies: self.copies,
            each_place: self.each_place,
            pattern_errors: self.pattern_errors,
            pattern_warnings: self.pattern_warnings,
            input_errors: self.input_errors,
            joint_moves: self.joint_moves,
            seated: self.seated,
            conflicts: self.conflicts,
            drafted_joint: self.drafted_joint,
            stands: self.stands,
            joined: self.joined.into_iter().collect(),
            applied: self.applied,
            moves: self.moves,
            paths: self.paths,
            motion_links: self.motion_links,
            together: self.together.into_iter().collect(),
            trails: self.trails.into_iter().collect(),
            flexible: (self.flexible.into_iter())
                .map(|(id, inner)| Some((id, Arc::new(inner.read(reader)?))))
                .collect::<Option<_>>()?,
            freedoms: OnceLock::new(),
            bodies: OnceLock::new(),
            held: OnceLock::new(),
        })
    }
}

impl Assembly {
    /// Places the instances and applies the joints in creation order, then the motion links, and
    /// fills the patterns. With a session, its draft, dragged item and animated joints are spliced
    /// in, what it hides is left out of the shape and its exploded view moves the parts apart.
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
        let built = self.solved(session, positions, sources);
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
                _ => None,
            },
            ..built.into_built(session, exploded.zip(shown))
        }
    }

    /// The assembly with a draft somebody else has open, showing only the parts that the draft
    /// adds, changes or places elsewhere.
    #[must_use]
    pub fn build_others(&self, draft: &OthersDraft, sources: &dyn Sources) -> BuiltAssembly {
        let mut stored = self.solved(None, Vec::new(), sources);
        stored.stand_occurrences();
        let stored: HashMap<_, _> = stored.occurrences.iter().map(|o| (o.id, o)).collect();
        let mut drafted = self.solved(Some(draft.shown()), Vec::new(), sources);
        drafted.stand_occurrences();
        let same = drafted.occurrences.iter().filter(|o| {
            stored.get(&o.id).is_some_and(|before| {
                Arc::ptr_eq(&before.source, &o.source) && near(&before.placement, &o.placement)
            })
        });
        let same = same.map(|o| o.id).collect();
        let shown = ShownSession {
            hidden: &same,
            ..draft.shown()
        };
        drafted.into_built(Some(shown), None)
    }

    /// The placed and joined parts, before anything is hidden or taken apart.
    fn solved(
        &self,
        session: Option<ShownSession<'_>>,
        positions: Vec<(Uuid, Number)>,
        sources: &dyn Sources,
    ) -> BuildState {
        let mut items = Items::of(self);
        let draft = session.and_then(|s| s.draft);
        for shown in draft.into_iter().chain(session.iter().flat_map(|s| s.drag)) {
            shown.splice_into(&mut items);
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
        let values = Values::new(self.parameters());
        for instance in &items.instances {
            let (resolved, error) = instance.resolved(&values);
            state.input_errors.extend(error.map(|e| (instance.id, e)));
            state.place(&resolved, sources);
        }
        // Once every source is built, since the Import steps of the parts read the files.
        let mut colors = FileColors {
            files: self.files(),
            read: HashMap::new(),
        };
        let placed: HashMap<Uuid, &Instance> = items.instances.iter().map(|i| (i.id, i)).collect();
        for occurrence in &mut state.occurrences {
            occurrence.file_color = colors.of(placed[&occurrence.id], sources);
        }
        state.together = self.solves_together();
        if state.together {
            state.open_flexible(&items.joints, &|id| around(&items.instances, id), &|id| {
                copied(&items.instances, &items.patterns, id)
            });
            let placed = state.stands.iter();
            state.placements = placed.map(|part| (part.id, part.placement)).collect();
            match session.and_then(|s| s.draft) {
                Some(DraftItem::Joint(joint)) => {
                    let before = self.joint(joint.id).filter(|b| b.axis == joint.axis);
                    state.edited.push(Edited {
                        joint: joint.id,
                        before: before.map(|before| before.resolved(&values).0.set_to()),
                    });
                }
                Some(DraftItem::Instance(instance)) => {
                    if let Some(stored) = self.instance(instance.id) {
                        let edits = session.map_or(&[][..], |s| s.positions);
                        state.edited = state.edited_inside(stored, edits, sources);
                    }
                }
                Some(DraftItem::MotionLink(link)) => state.drafted_link = Some(link.id),
                Some(DraftItem::Pattern(_) | DraftItem::Explosion(_)) | None => {}
            }
        }
        let mut built = self.joined(&state, &mut items, None);
        // A joint on ordinary parts ran before those on copies, even when sorted last.
        // In the dialog alone, try it after them if the patterns don't depend on it.
        if let Some(DraftItem::Joint(joint)) = draft {
            if built.can_wait_for_copies(joint.id, &items) {
                let last = self.joined(&state, &mut items, Some(joint.id));
                if last.others_open(joint.id) < built.others_open(joint.id)
                    && last.joint_errors.iter().any(|(id, _)| *id == joint.id)
                    && last.same_patterns(&built)
                {
                    built = last;
                }
            }
        }
        if let Some((next, session)) = session.and_then(|shown| {
            let next = self.kept_beside(shown.draft?, &built)?;
            let draft = None;
            Some((next, ShownSession { draft, ..shown }))
        }) {
            let positions = std::mem::take(&mut state.positions);
            return next.solved(Some(session), positions, sources);
        }
        built.name_conflicts();
        built.find_holes(&items.joints);
        built
    }

    /// `state` with all joints of `items` applied to its parts, its patterns filled and all its
    /// motion links applied. The copies follow the parts where the links move them.
    /// The joint `after_copies` and its motion links wait until all copies are placed.
    fn joined(
        &self,
        state: &BuildState,
        items: &mut Items,
        after_copies: Option<Uuid>,
    ) -> BuildState {
        let Items {
            instances,
            joints,
            patterns,
            motion_links,
        } = items;
        // Joints on copies wait for the pattern placing them, with their motion links.
        let on_instances = |joint: &Joint| {
            let snaps = [&joint.first, &joint.second].into_iter().flatten();
            let mut on = snaps.map(|snap| snap.instance);
            on.all(|id| instances.iter().any(|i| i.id == id))
        };
        let waits = |link: &MotionLink, waiting: &[Cow<'_, Joint>]| {
            let mut sides = link.motion.sides.iter().flatten();
            sides.any(|side| waiting.iter().any(|joint| joint.id == side.joint))
        };
        let values = Values::new(self.parameters());
        let joined = |joints: &[Joint]| {
            let mut state = state.clone();
            let mut waiting = Vec::new();
            for joint in joints {
                let (resolved, error) = joint.resolved(&values);
                state.input_errors.extend(error.map(|e| (joint.id, e)));
                if after_copies != Some(joint.id) && (patterns.is_empty() || on_instances(joint)) {
                    state.join(&resolved);
                } else {
                    waiting.push(resolved);
                }
            }
            let (mut linking, links): (Vec<&MotionLink>, Vec<&MotionLink>) =
                (motion_links.iter()).partition(|link| waits(link, &waiting));
            for link in links {
                state.link_motion(link, joints);
            }
            for pattern in patterns.iter() {
                let (resolved, error) = pattern.resolved(&values);
                state.input_errors.extend(error.map(|e| (pattern.id, e)));
                if let Err(error) = state.fill(&resolved, instances, joints) {
                    state.pattern_errors.push((pattern.id, error));
                }
                if state.together {
                    for part in &state.stands {
                        (state.placements.entry(part.id)).or_insert(part.placement);
                    }
                }
                waiting.retain(|joint| {
                    let placed = after_copies != Some(joint.id) && state.places_both(joint);
                    if placed {
                        state.join(joint);
                    }
                    !placed
                });
                linking.retain(|link| {
                    let waiting = waits(link, &waiting);
                    if !waiting {
                        state.link_motion(link, joints);
                    }
                    waiting
                });
            }
            for joint in &waiting {
                state.join(joint);
            }
            for link in linking {
                state.link_motion(link, joints);
            }
            state
        };
        let built = joined(joints);
        if after_copies.is_some() {
            return built;
        }
        // Only the state that is shown searches what its joints conflict with.
        let edited = (state.edited.iter().map(|edited| edited.joint))
            .find(|edited| joints.iter().any(|joint| joint.id == *edited));
        if let Some(edited) = edited.filter(|edited| built.others_open(*edited) > 0) {
            // The joint being edited counts as the last, so an edit is to blame, not what it breaks.
            joints.sort_by_key(|joint| joint.id == edited);
            let blamed = joined(joints);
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
        let values = Values::new(self.parameters());
        let mut state = BuildState {
            together: true,
            edited: vec![Edited {
                joint: edited.id,
                before: (self.joint(edited.id)).map(|before| before.resolved(&values).0.set_to()),
            }],
            flexible: built.flexible.clone(),
            ..BuildState::default()
        };
        for instance in self.instances() {
            let part = built.model.occurrences.iter().find(|o| o.id == instance.id);
            let (resolved, _) = instance.resolved(&values);
            if let Some(part) = part {
                state.add(Occurrence {
                    placement: isometry(&resolved.placement),
                    ..part.clone()
                });
            }
        }
        let mut items = Items::of(self);
        splice(&mut items.joints, edited, |j| j.id);
        state.open_flexible(&items.joints, &|id| around(self.instances(), id), &|id| {
            copied(self.instances(), self.patterns(), id)
        });
        let placed = state.stands.iter();
        state.placements = placed.map(|part| (part.id, part.placement)).collect();
        if !self.solves_together() {
            items.motion_links.clear();
        }
        let mut state = self.joined(&state, &mut items, None);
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
        let kept = next.kept_as(&Shown::of(built.places(), &built.joint_moves), placed);
        next.with_flexed(kept, built)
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
        kept.map_or_default(|(next, kept)| next.with_flexed(kept, built))
    }

    /// The changes `kept`, with those storing where the joints inside the flexible instances of
    /// this assembly stand in `built` that moved with the joints that let go.
    fn with_flexed(&self, kept: Kept, built: &BuiltAssembly) -> Vec<AssemblyTransaction> {
        let Kept { mut changes, gone } = kept;
        let flexed = built.flexed_with(&gone).into_iter().filter(|tx| match tx {
            // A flexible instance that goes as well has no positions left to store.
            AssemblyTransaction::EditInstance { id, .. } => self.instance(*id).is_some(),
            _ => true,
        });
        changes.extend(flexed);
        changes
    }

    /// This assembly with `item` and what keeps the parts it frees, `None` when it frees none.
    /// `state` is the assembly with `item` as it builds without that.
    fn kept_beside(&self, item: &DraftItem, state: &BuildState) -> Option<Self> {
        let lost = |(_, error): &(Uuid, JointError)| *error == JointError::MissingPart;
        if !state.joint_errors.iter().any(lost) {
            return None;
        }
        let (mut next, kept) = self.kept_with(item, &state.occurrences)?;
        if kept.changes.is_empty() {
            return None;
        }
        for tx in kept.changes {
            next.apply(tx);
        }
        Some(next)
    }

    /// This assembly with the edited pattern `item`, and the changes that keep the parts it frees.
    fn kept_with(&self, item: &DraftItem, placed: &[Occurrence]) -> Option<(Self, Kept)> {
        let DraftItem::Pattern(pattern) = item else {
            return None;
        };
        let next = self.with_pattern(pattern)?;
        let before = self.joined_as_stored(placed);
        let shown = Shown::of(before.poses(), &before.moves);
        let kept = next.kept_as(&shown, placed);
        Some((next, kept))
    }

    /// The changes that keep this assembly's parts where they are `shown`, empty when every joint
    /// that held there still does. The parts come from `placed`.
    fn kept_as(&self, shown: &Shown, placed: &[Occurrence]) -> Kept {
        let mut next = self.clone();
        let mut kept = Vec::new();
        // A joint that failed as shown held nothing, so what it does next is its own.
        let mut open = shown.held.clone();
        let mut state = next.joined_as_stored(placed);
        let holds = |id: &&Uuid| state.moves.iter().any(|(joint, _)| joint == *id);
        let gone: Vec<Uuid> = (shown.held.iter())
            .filter(|id| !holds(id))
            .copied()
            .collect();
        if gone.is_empty() {
            return Kept::default();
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
            let joints = || state.moves.iter().zip(&state.applied);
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
                return Kept {
                    changes: kept,
                    gone,
                };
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
    /// its patterns filled. A flexible instance is one part, as the joints inside it stand there,
    /// and the motion links move nothing.
    fn joined_as_stored(&self, placed: &[Occurrence]) -> BuildState {
        let mut state = BuildState::default();
        let values = Values::new(self.parameters());
        for instance in self.instances() {
            if let Some(shown) = placed.iter().find(|o| o.id == instance.id) {
                let (resolved, _) = instance.resolved(&values);
                state.add(Occurrence {
                    placement: isometry(&resolved.placement),
                    grounded: resolved.grounded,
                    ..shown.clone()
                });
            }
        }
        state.together = self.solves_together();
        state.placements = state.poses().into_iter().collect();
        let mut items = Items::of(self);
        items.motion_links.clear();
        self.joined(&state, &mut items, None)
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
        let (joint, _) = joint.resolved(&Values::new(self.parameters()));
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
        let values = Values::new(self.parameters());
        (state.stands.iter())
            .filter(|o| state.group_of(o.id) == o.id && !state.group_grounded(o.id))
            .filter_map(|o| {
                let shown = (shown.get(&o.id)).filter(|shown| !near(&o.placement, shown))?;
                let (instance, _) = self.instance(o.id)?.resolved(&values);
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

/// What keeps parts where they are shown.
#[derive(Default)]
struct Kept {
    changes: Vec<AssemblyTransaction>,
    /// The joints that held as shown and no longer do.
    gone: Vec<Uuid>,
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

/// Whether `id` is a copy that one of `patterns` places, as it is none of the `instances`.
fn copied(instances: &[Instance], patterns: &[InstancePattern], id: Uuid) -> bool {
    !patterns.is_empty() && instances.iter().all(|instance| instance.id != id)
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
    let corner = source
        .and_then(BuiltModel::bounds)
        .map_or([0.0; 3], |(min, _)| min);
    corner_beside(scene, corner)
}

/// Where a new instance of a part goes whose box starts at `corner`: the origin, or beside the
/// parts of `scene` on +X.
#[must_use]
pub fn corner_beside(scene: &BuiltModel, corner: [f64; 3]) -> Placement {
    let Some((_, scene_max)) = scene.bounds() else {
        return Placement::default();
    };
    beside(scene_max[0], corner)
}

/// Like [`placement_beside`], for a part `scene` may hold already as `instance`.
#[must_use]
pub fn placement_beside_others(
    scene: &BuiltModel,
    instance: Uuid,
    source: Option<&BuiltModel>,
) -> Placement {
    if scene.occurrences.iter().all(|o| o.id != instance) {
        return placement_beside(scene, source);
    }
    let corner = source
        .and_then(BuiltModel::bounds)
        .map_or([0.0; 3], |(min, _)| min);
    let others = scene.occurrences.iter();
    let edge = others
        .filter(|o| o.shown && o.id != instance)
        .filter_map(|o| Some(o.placed_shape()?.exact_box()?.1[0]))
        .reduce(f64::max);
    edge.map_or_else(Placement::default, |edge| beside(edge, corner))
}

/// Where a part goes whose box starts at `corner`, beside parts that end at `edge`.
fn beside(edge: f64, corner: [f64; 3]) -> Placement {
    Placement {
        translation: [edge + INSERT_GAP - corner[0], 0.0, 0.0],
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
    let mut names = built.names.emptied();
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
    let mut gears = built.gears.clone();
    gears.retain(|gear| body.has_gear(gear.step));
    let model = Arc::new(BuiltModel {
        shape: body.shape.clone(),
        occurrences: Vec::new(),
        names: names.into(),
        gears,
        bodies: vec![body],
        unpreviewed_bodies: None,
        // It places this body alone, which is whole.
        left_out: Vec::new(),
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
            .built(instance.source, PlacedWith::NOTHING)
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

/// A part a pattern can copy: an instance or an earlier copy, which may be left out.
#[derive(Clone, Copy)]
struct Original {
    id: Uuid,
    /// The instance it is or copies.
    of: Uuid,
}

#[derive(Clone, Default)]
pub(crate) struct BuildState {
    /// Whether every joint is solved with all others, see [`Joint::together`].
    together: bool,
    /// The joints whose values the open dialog sets, in an assembly solved together.
    edited: Vec<Edited>,
    /// The motion link in the open dialog, which moves its second joint rather than its first.
    drafted_link: Option<Uuid>,
    /// The numbers of joints a flexible instance gives values of its own.
    positions: Vec<(Uuid, Number)>,
    /// The stored placements, in an assembly solved together.
    placements: HashMap<Uuid, Isometry3<f64>>,
    /// Placed instances in list order, then the copies, as the joints find them.
    pub occurrences: Vec<Occurrence>,
    pub(crate) copies: Vec<PlacedCopy>,
    /// See [`BuiltAssembly::each_place`].
    each_place: Vec<(Uuid, usize)>,
    pattern_errors: Vec<(Uuid, PatternError)>,
    pattern_warnings: Vec<Uuid>,
    /// Parts a filled pattern read, each with the name of the pattern. Nothing moves them later.
    followed: Vec<(Uuid, String)>,
    /// What each filled pattern places, the parts it copies and its copies.
    filled: HashMap<Uuid, Vec<Original>>,
    /// The highest number a placement of each copied instance has.
    numbers: HashMap<Uuid, u32>,
    /// Where the joints applied so far put them.
    pub stands: Vec<Stand>,
    /// Parts joined so far, each pointing towards its rigid group's root.
    pub joined: HashMap<Uuid, Uuid>,
    /// Every joint applied so far, its axis found once all parts are placed.
    pub applied: Vec<AppliedJoint>,
    /// Per applied joint the part it moves.
    pub moves: Vec<(Uuid, Option<Uuid>)>,
    seated: Vec<Uuid>,
    conflicts: Vec<(Uuid, Uuid, Isometry3<f64>)>,
    instance_errors: Vec<(Uuid, SourceError)>,
    failures: Vec<Failure>,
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
    /// The parts that count as grounded only since a pattern read them, see [`BuildState::followed`].
    followed: Vec<(Uuid, String)>,
}

/// The loops that did not close lately, with why, since each frame of a drag elsewhere in the
/// assembly builds them again.
static OPEN: Mutex<VecDeque<(LoopParts, together::Failure)>> = Mutex::new(VecDeque::new());
/// The most loops [`OPEN`] keeps.
const MOST_OPEN: usize = 16;

fn open() -> std::sync::MutexGuard<'static, VecDeque<(LoopParts, together::Failure)>> {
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
            copies: &[],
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
            && self.followed == other.followed
    }

    /// Why its last joint or motion link doesn't hold, if that was found lately.
    fn known(&self) -> Option<together::Failure> {
        (open().iter())
            .find(|(parts, _)| parts.same(self))
            .map(|(_, why)| why.clone())
    }

    /// Why its last joint doesn't hold when a followed part moves where the loop closes once those
    /// parts can.
    fn would_move(&self) -> Option<together::Failure> {
        if self.followed.is_empty() {
            return None;
        }
        let mut freed = self.clone();
        for stand in &mut freed.stands {
            let id = stand.id;
            stand.grounded &= self.followed.iter().all(|(part, _)| *part != id);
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
        let goes = together::close(freed.jointed(), freed.before())?;
        first_moved(&self.followed, |part| {
            let from = freed.jointed().stand(part);
            (from.zip(goes.places.get(&part))).is_some_and(|(from, to)| !stays(&from.placement, to))
        })
    }

    /// Finds why its last joint or motion link doesn't hold.
    fn why_open(self) -> together::Failure {
        let why = if self.linking {
            together::why_loose(self.jointed(), self.before())
        } else {
            (self.would_move()).unwrap_or_else(|| together::why_open(self.jointed(), self.before()))
        };
        let mut open = open();
        open.truncate(MOST_OPEN - 1);
        open.push_front((self, why.clone()));
        why
    }
}

/// Names the first of the `followed` parts a joint `moves`.
fn first_moved(
    followed: &[(Uuid, String)],
    moves: impl Fn(Uuid) -> bool,
) -> Option<together::Failure> {
    let (part, pattern) = followed.iter().find(|(part, _)| moves(*part))?;
    Some(together::Failure::Followed {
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
    /// Puts the placed parts where the joints applied so far have them, with those inside opened
    /// instances.
    fn stand_occurrences(&mut self) {
        self.pose_opened();
        for index in 0..self.occurrences.len() {
            self.occurrences[index].placement = self.pose(self.occurrences[index].id);
        }
    }

    fn place(&mut self, instance: &Instance, sources: &dyn Sources) {
        let built = sources.built(instance.source, instance.placed_with());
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
                    data: instance.source,
                    source,
                    drawn: None,
                    placement: isometry(&instance.placement),
                    grounded: instance.grounded,
                    shown: false,
                    file_color: None,
                    copy: None,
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

    /// Only retry a working draft against a failed joint on a copy. A pattern filling
    /// holes needs the joint it follows before it can place any copies.
    fn can_wait_for_copies(&self, draft: Uuid, items: &Items) -> bool {
        if self.copies.is_empty()
            || self.others_open(draft) == 0
            || !self.applied.iter().any(|applied| applied.id == draft)
            || items.patterns.iter().any(|pattern| {
                matches!(pattern.kind, InstancePatternKind::Holes { joint: Some(id) } if id == draft)
            })
        {
            return false;
        }
        items.joints.iter().any(|joint| {
            self.joint_errors.iter().any(|(id, _)| *id == joint.id)
                && [&joint.first, &joint.second]
                    .into_iter()
                    .flatten()
                    .any(|snap| self.copies.iter().any(|copy| copy.id == snap.instance))
        })
    }

    /// Whether a different joint order kept the patterns and everything they follow in place.
    fn same_patterns(&self, before: &Self) -> bool {
        self.pattern_errors == before.pattern_errors
            && self.copies == before.copies
            && before
                .followed
                .iter()
                .all(|(part, _)| stays(&self.pose(*part), &before.pose(*part)))
    }

    /// How many joints but `edited` don't hold with the others.
    fn others_open(&self, edited: Uuid) -> usize {
        let open = |e: &JointError| {
            matches!(
                e,
                JointError::Conflict(_)
                    | JointError::Limits(_)
                    | JointError::Apart(_)
                    | JointError::Followed { .. }
            )
        };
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
            copies: &self.copies,
        }
    }

    pub fn occurrence(&self, instance: Uuid) -> Option<&Occurrence> {
        self.occurrences.iter().find(|o| o.id == instance)
    }

    fn group_of(&self, instance: Uuid) -> Uuid {
        self.jointed().group_of(instance)
    }

    /// The instance `part` is or lies in, and that has the joint `part` when it is one.
    fn around(&self, part: Uuid) -> Uuid {
        let path = self.paths.iter().find(|(id, _)| *id == part);
        path.map_or(part, |(_, path)| path[0])
    }

    /// `why` with the instances it names in place of the parts inside them.
    fn seen_outside(&self, why: JointError) -> JointError {
        match why {
            JointError::Followed { part, pattern } => JointError::Followed {
                part: self.around(part),
                pattern,
            },
            JointError::CopyHeld { copy, other } => JointError::CopyHeld {
                copy,
                other: self.around(other),
            },
            why => why,
        }
    }

    /// Whether `group` holds a grounded instance. A copy holds still too, but goes along with the
    /// parts its pattern reads.
    fn group_grounded(&self, group: Uuid) -> bool {
        (self.occurrences.iter())
            .any(|o| o.grounded && o.copy.is_none() && self.group_of(o.id) == group)
    }

    /// Whether `group` holds a part nothing moves.
    fn group_held(&self, group: Uuid) -> bool {
        let grounded = self.stands.iter().filter(|part| part.grounded);
        let mut held = grounded
            .map(|part| part.id)
            .chain(self.followed.iter().map(|f| f.0));
        held.any(|part| self.group_of(part) == group)
    }

    /// Whether both parts of `joint` are placed.
    fn places_both(&self, joint: &Joint) -> bool {
        let mut snaps = [&joint.first, &joint.second].into_iter().flatten();
        snaps.all(|snap| self.occurrence(snap.instance).is_some())
    }

    /// The parts of `groups` that only a pattern following them keeps still.
    fn followed_in(&self, groups: &[Uuid]) -> Vec<(Uuid, String)> {
        let followed = self.followed.iter().filter(|(part, _)| {
            groups.contains(&self.group_of(*part)) && !self.part_grounded(*part)
        });
        followed.cloned().collect()
    }

    /// The error naming a followed part that moves where `added` between `groups` holds once those
    /// parts can.
    fn would_move(&self, added: &JointConstraint, groups: [Uuid; 2]) -> Option<JointError> {
        let followed = self.followed_in(&groups);
        if followed.is_empty() {
            return None;
        }
        let failure = if let Some(group) = self.jointed().group_free_to_go(added.parts) {
            first_moved(&followed, |part| self.group_of(part) == group)
        } else {
            let places = self
                .solved(added, groups, |part| self.part_grounded(part))
                .ok()?;
            first_moved(&followed, |part| !stays(&self.pose(part), &places[&part]))
        };
        failure.map(|why| why.of_joint(String::new()))
    }

    /// The error of a joint that doesn't hold between two `parts` nothing moves.
    fn held_error(&self, parts: [Uuid; 2]) -> JointError {
        let follows = |part| parts.contains(&part) && !self.part_grounded(part);
        if let Some(why) = first_moved(&self.followed, follows) {
            return self.seen_outside(why.of_joint(String::new()));
        }
        let [first, second] = parts;
        let copied = parts.map(|part| self.copies.iter().any(|c| c.id == part));
        let (copy, other) = match copied {
            [true, false] => (first, second),
            [false, true] => (second, first),
            _ => return JointError::BothGrounded,
        };
        self.seen_outside(JointError::CopyHeld { copy, other })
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
    /// name, or was repaired after its name went, or the snap holds to a wall whose rim is gone.
    fn found_by_position(&self, snap: &Snap) -> bool {
        self.occurrence(snap.instance).is_some_and(|o| {
            let names = &o.source.names;
            snap.at
                .references()
                .into_iter()
                .chain(snap.on.as_ref())
                .map(|r| o.placed_reference(r))
                .filter(|r| names.rounded_rim(r).is_none())
                .any(|r| names.found_by_fingerprint(&r) || names.repaired_by_neighbors(&r))
                || found_on_wall(names, &snap.at.map(|r| o.placed_reference(r)))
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
        let grounded = [self.group_held(moving_group), self.group_held(fixed_group)];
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
            let groups = [moving_group, fixed_group];
            if parts.iter().all(|p| self.part_held(*p)) {
                self.joint_errors.push((joint.id, self.held_error(parts)));
                return;
            }
            match self.solve_joints(constraint, groups) {
                Solved::Holds => {}
                Solved::TooLarge => {
                    self.joint_errors.push((joint.id, JointError::TooLarge));
                    return;
                }
                Solved::Apart => {
                    let why = self
                        .would_move(constraint, groups)
                        .unwrap_or_else(|| JointError::Conflict(self.holding(parts)));
                    self.conflict(joint.id, parts, applied.first(), why);
                    return;
                }
            }
        }
        if moving_group != fixed_group {
            self.link(moving_group, fixed_group, moved.is_none());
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

    /// Fails joint `id` between `parts` with `why`, and notes where it alone would place the first
    /// part, `first` in the frame of the second, else the second when the first is grounded.
    fn conflict(&mut self, id: Uuid, parts: [Uuid; 2], first: Isometry3<f64>, why: JointError) {
        self.joint_errors.push((id, self.seen_outside(why)));
        let (part, at) = if self.part_grounded(parts[0]) {
            (parts[1], self.pose(parts[0]) * first.inverse())
        } else {
            (parts[0], self.pose(parts[1]) * first)
        };
        let inside = self.inside.get(&part);
        let at = inside.map_or(at, |inside| at * inside.inverse());
        self.conflicts.push((id, self.around(part), at));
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

    /// Notes that `pattern` reads where the parts `read` stand.
    fn follow(&mut self, read: impl Iterator<Item = Uuid>, pattern: &InstancePattern) {
        for id in read {
            // The copies show the parts inside an opened instance where they stand now.
            let within = self.paths.iter().filter(|(_, path)| path[0] == id);
            for part in std::iter::once(id).chain(within.map(|(part, _)| *part)) {
                if !self.followed.iter().any(|(known, _)| *known == part) {
                    self.followed.push((part, pattern.name.clone()));
                }
            }
        }
    }

    /// What `pattern` repeats: its parts and, of a pattern among them, all that one filled.
    fn originals(&self, pattern: &InstancePattern, instances: &[Instance]) -> Vec<Original> {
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
        originals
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
        let originals = self.originals(pattern, instances);
        if originals.iter().all(|o| self.occurrence(o.id).is_none()) {
            return Err(PatternError::NoParts);
        }
        let ids: Vec<Uuid> = originals.iter().map(|o| o.id).collect();
        self.stand_occurrences();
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
        self.each_place.push((pattern.id, going.len()));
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
        self.follow(ids.iter().copied().chain(on), pattern);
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
                    file_color: from.file_color.clone(),
                    drawn: None,
                    placement: motion * from.placement,
                    grounded: true,
                    shown: false,
                    copy: Some(CopyOf {
                        instance: original.of,
                        number,
                        pattern: pattern.id,
                        from: original.id,
                    }),
                    document: from.document.clone(),
                };
                self.add(copy);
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
        self.jointed().grounded(instance)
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
        let mut closing = self.with(applied);
        if held {
            // Its own limits alone keep it from holding.
            closing.followed.clear();
        }
        let known = closing.known();
        let goes = if known.is_none() {
            together::close(closing.jointed(), closing.before())
        } else {
            None
        };
        let Some(goes) = goes else {
            // Held parts leave only its own limits to keep it from holding.
            let holding = if held {
                String::new()
            } else {
                self.holding(parts)
            };
            let why = if let Some(known) = known {
                known.of_joint(holding)
            } else {
                self.open.push((self.joint_errors.len(), closing));
                JointError::Conflict(holding)
            };
            if held {
                self.joint_errors.push((joint.id, self.seen_outside(why)));
            } else {
                self.conflict(joint.id, parts, place, why);
            }
            return;
        };
        let [first, second] = groups;
        if first != second {
            self.link(first, second, true);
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
    fn link_motion(&mut self, link: &MotionLink, joints: &[Joint]) {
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
            let held = |part: &Uuid| self.part_held(*part);
            if Bodies::of(self.jointed()).between_fixed(applied)
                || self.applied[applied].parts().iter().all(held)
            {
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
        if self.drafted_link == Some(link.id) {
            parts.edited.extend(link.motion.sides[0].map(|side| Edited {
                joint: side.joint,
                before: None,
            }));
        }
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
                    together::Failure::Conflict(None).of_link()
                },
                together::Failure::of_link,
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

    /// The groups of the parts of `closing` with their joints and it as the last, those that hold
    /// still for a pattern as grounded.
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
                .map(|part| Stand {
                    grounded: self.part_held(part.id),
                    ..part.clone()
                })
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
            followed: self.followed_in(&groups),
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
        parts.moves = parts.jointed().hung_on_grounded();
        parts
    }

    /// Finds which joints or limits each joint that closed no loop and each motion link that
    /// moved nothing can't hold with.
    fn name_conflicts(&mut self) {
        for (index, parts) in std::mem::take(&mut self.open) {
            if let JointError::Conflict(holding) = &mut self.joint_errors[index].1 {
                let holding = std::mem::take(holding);
                let why = parts.why_open().of_joint(holding);
                self.joint_errors[index].1 = self.seen_outside(why);
            }
        }
        for (index, parts) in std::mem::take(&mut self.loose) {
            self.link_errors[index].1 = parts.why_open().of_link();
        }
    }

    pub fn pose(&self, part: Uuid) -> Isometry3<f64> {
        (self.jointed().stand(part)).map_or_else(Isometry3::identity, |part| part.placement)
    }

    fn poses(&self) -> Places {
        (self.stands.iter())
            .map(|part| (part.id, part.placement))
            .collect()
    }

    /// Solves `added` with every joint already holding the instances of
    /// `groups`, moving those nothing holds. Leaves the placements
    /// as they were unless the joints all hold.
    fn solve_joints(&mut self, added: &JointConstraint, groups: [Uuid; 2]) -> Solved {
        let poses = match self.solved(added, groups, |part| self.part_held(part)) {
            Ok(poses) => poses,
            Err(why) => return why,
        };
        for stand in &mut self.stands {
            stand.placement = poses[&stand.id];
        }
        Solved::Holds
    }

    /// Where all parts are once `added` holds with every joint of `groups`, those `held` staying
    /// where they are.
    ///
    /// # Errors
    /// Returns how the loop ended when its joints don't all hold.
    fn solved(
        &self,
        added: &JointConstraint,
        groups: [Uuid; 2],
        held: impl Fn(Uuid) -> bool,
    ) -> Result<Places, Solved> {
        let joints: Vec<&JointConstraint> = self
            .applied
            .iter()
            .map(|j| &j.constraint)
            .filter(|j| groups.contains(&self.group_of(j.parts[0])))
            .chain([added])
            .collect();
        let free: Vec<Uuid> = (self.stands.iter())
            .map(|part| part.id)
            .filter(|p| groups.contains(&self.group_of(*p)) && !held(*p))
            .collect();
        let mut poses = self.poses();
        match joint_solver::solve(&joints, &mut poses, &free) {
            Solved::Holds => Ok(poses),
            why => Err(why),
        }
    }

    /// Moves the parts of `explosion` apart, over what the joints hold. Returns where they stood
    /// and the way they took.
    fn explode(&mut self, explosion: &Explosion, extent: Extent) -> (Places, Trails) {
        let mut together = places(&self.occurrences);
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
        session: Option<ShownSession<'_>>,
        exploded: Option<(&Explosion, Exploded)>,
    ) -> BuiltAssembly {
        self.moves = self.jointed().hung();
        self.stand_occurrences();
        let joint_moves = (self.moves.iter())
            .filter(|(joint, _)| self.around(*joint) == *joint)
            .map(|(joint, moved)| (*joint, moved.map(|part| self.around(part))))
            .collect();
        let (together, trails) =
            exploded.map_or_default(|(explosion, shown)| self.explode(explosion, shown.extent));
        let shown = |part: Uuid| session.is_none_or(|s| !s.hidden.contains(&part));
        if let Some(session) = session.filter(|s| !s.hidden_inside.is_empty()) {
            for occurrence in &mut self.occurrences {
                let inside: Vec<Vec<Uuid>> = (session.hidden_inside.iter())
                    .filter_map(|path| path.split_first())
                    .filter(|(id, _)| **id == occurrence.id)
                    .map(|(_, below)| below.to_vec())
                    .collect();
                occurrence.hide_inside(&inside);
            }
        }
        let (model, misplaced) = placed_model(self.occurrences, &shown);
        for (instance, source, error) in misplaced {
            self.instance_errors.push((instance, error));
            self.failures.push(Failure {
                instance,
                source,
                inside: None,
                missing: true,
                reason: FailureReason::Source(error),
            });
        }
        let mut built = BuiltAssembly {
            model: Arc::new(model),
            instance_errors: self.instance_errors,
            failures: self.failures,
            override_failures: self.override_failures,
            position_failures: self.position_failures,
            joint_errors: self.joint_errors,
            link_errors: self.link_errors,
            displacing: self.displacing,
            joint_warnings: self.joint_warnings,
            copies: self.copies,
            each_place: self.each_place,
            pattern_errors: self.pattern_errors,
            pattern_warnings: self.pattern_warnings,
            input_errors: self.input_errors,
            joint_moves,
            seated: self.seated,
            conflicts: self.conflicts,
            drafted_joint: None,
            stands: self.stands,
            joined: self.joined,
            applied: self.applied,
            moves: self.moves,
            paths: self.paths,
            motion_links: self.motion_links,
            together,
            trails,
            flexible: self.flexible,
            freedoms: OnceLock::new(),
            bodies: OnceLock::new(),
            held: OnceLock::new(),
        };
        built.find_axes();
        built.tell_faults();
        built
    }
}

/// `occurrences` as one compound of those `shown`, and the ones it leaves out, which the kernel
/// can't place or which take it past [`MAX_FACES`].
fn placed_model(
    mut occurrences: Vec<Occurrence>,
    shown: &dyn Fn(Uuid) -> bool,
) -> (BuiltModel, Vec<(Uuid, DataId, SourceError)>) {
    let mut shape = Compound::builder();
    let mut placed = Vec::new();
    let mut misplaced = Vec::new();
    let mut faces_of = HashMap::new();
    let mut room = MAX_FACES;
    for occurrence in &mut occurrences {
        occurrence.shown = false;
        if !shown(occurrence.id) {
            continue;
        }
        let source = occurrence.shown_source();
        let faces = *faces_of
            .entry(Arc::as_ptr(source))
            .or_insert_with(|| source.shape.faces().count());
        let error = if faces > room {
            SourceError::TooManyFaces
        } else {
            room -= faces;
            if let Some(moved) = occurrence.placed_shape() {
                shape.add(&moved);
                occurrence.shown = true;
                placed.push((occurrence.clone(), moved));
                continue;
            }
            SourceError::Placement
        };
        misplaced.push((occurrence.id, occurrence.data, error));
    }
    let model = BuiltModel {
        shape: shape.build(),
        occurrences,
        names: ModelNames::placed(placed),
        errors: Vec::new(),
        warnings: Vec::new(),
        notes: Vec::new(),
        lost_picks: Vec::new(),
        left_out: Vec::new(),
        faults: Vec::new(),
        next_sides: Vec::new(),
        sketch_frames: Vec::new(),
        sketches: Vec::new(),
        datum_frames: Vec::new(),
        gears: Vec::new(),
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
        bounds: ModelBounds::default(),
        derived: Derived::default(),
        lookups: Lookups::default(),
    };
    (model, misplaced)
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
            bodies: OnceLock::new(),
            held: OnceLock::new(),
            ..self.clone()
        };
        built.find_axes();
        built.tell_faults();
        built
    }

    /// Keeps what fails in the assembly on its model, where those that place, draw or export it
    /// look.
    fn tell_faults(&mut self) {
        let faults = self.faults();
        let model = Arc::get_mut(&mut self.model).expect("it was just built, so nobody shares it");
        model.faults = faults;
    }

    /// What fails here, not in the parts and assemblies it places, whose models tell of it.
    fn faults(&self) -> Vec<AssemblyFault> {
        let step = |instance: Uuid| {
            // The step of a part that builds with its own values is not to blame.
            let overridden = (self.override_failures.iter()).any(|(id, _)| *id == instance);
            let mut failures = self.failures.iter().filter(|f| f.instance == instance);
            failures.find_map(|failure| match &failure.reason {
                FailureReason::Step(error) if !overridden => Some((failure.source, error.step)),
                FailureReason::Step(_) | FailureReason::Source(_) => None,
            })
        };
        // A part nobody modeled yet has not failed.
        let unplaced = (self.instance_errors.iter())
            .filter(|(_, error)| *error != SourceError::Empty)
            .map(|(instance, _)| AssemblyFault::Unplaced {
                instance: *instance,
                step: step(*instance),
            });
        let joints = self.joint_errors.iter().map(|(id, _)| *id);
        let positions = self.position_failures.iter().cloned();
        // A link of a failed joint fails with it.
        let links = (self.link_errors.iter())
            .filter(|(_, error)| !matches!(error, LinkError::FailedJoint(_)))
            .map(|(id, _)| *id);
        let patterns = self.pattern_errors.iter().map(|(id, _)| *id);
        let inputs = self.input_errors.iter().map(|(id, _)| *id);
        let mut snapped: Vec<Uuid> = self.joint_warnings.iter().map(|(id, _)| *id).collect();
        snapped.dedup();
        let axes = self.pattern_warnings.iter().copied();
        unplaced
            .chain(joints.map(AssemblyFault::Joint))
            .chain(positions.map(|(path, joint)| AssemblyFault::Position { path, joint }))
            .chain(links.map(AssemblyFault::Link))
            .chain(patterns.map(AssemblyFault::Pattern))
            .chain(inputs.map(AssemblyFault::Input))
            .chain(snapped.into_iter().map(AssemblyFault::JointSnap))
            .chain(axes.map(AssemblyFault::PatternAxis))
            .collect()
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
