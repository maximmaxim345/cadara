//! Building an assembly: its instances placed and its joints solved.

use crate::assembly::{Assembly, Instance, InstanceTarget};
use crate::explosion::{Exploded, Explosion, Places};
use crate::joint::{Joint, JointKind, Snap};
use crate::joint_solver::{self, JointConstraint};
use crate::number::{Expressions, Numbered};
use crate::session::{splice, AssemblySession, ShownSession};
use modeling_module::body::BodyId;
use modeling_module::expression::ParameterOverrides;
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
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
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
}

#[derive(Debug, Clone)]
pub struct BuiltAssembly {
    /// The placed instances as one compound, `occurrences` holding each instance where it
    /// shows, which an exploded view moves away from [`Self::placement`].
    pub model: Arc<BuiltModel>,
    pub instance_errors: Vec<(Uuid, SourceError)>,
    /// Instances whose part fails at a step only with their overrides, each with that step.
    pub override_failures: Vec<(Uuid, Uuid)>,
    pub joint_errors: Vec<(Uuid, JointError)>,
    /// Joints with a snap found by its position instead of its name, which may be the wrong one, each with that snap's index.
    pub joint_warnings: Vec<(Uuid, usize)>,
    /// Instances and joints with an expression that does not evaluate, which keep their stored value.
    pub input_errors: Vec<(Uuid, InputError)>,
    /// Per applied joint, the instance whose group it moved, `None` when it closed a loop.
    pub joint_moves: Vec<(Uuid, Option<Uuid>)>,
    /// Joints whose cylinder end seats a boss in a hole, see [`Joint::seats_inside`].
    pub seated: Vec<Uuid>,
    /// Instances joined into a group, each pointing towards its group's root.
    pub(crate) joined: HashMap<Uuid, Uuid>,
    /// The applied joints in the order of `joint_moves`.
    pub(crate) applied: Vec<AppliedJoint>,
    /// Where the parts an exploded view moved stand when put together.
    pub(crate) together: Places,
}

/// A joint as it holds the built placements.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct AppliedJoint {
    pub kind: JointKind,
    pub parts: [Uuid; 2],
    /// Z along the joint axis through the offset second snap, reversed when the
    /// second snap's part moved, so a positive turn or slide about Z moves
    /// that part as a growing angle or offset does.
    pub axis: Isometry3<f64>,
}

/// A [`BuiltAssembly`] in a message, its model among the message's models.
#[derive(Debug, Serialize, Deserialize)]
pub struct WrittenAssembly {
    model: ModelIndex,
    instance_errors: Vec<(Uuid, SourceError)>,
    override_failures: Vec<(Uuid, Uuid)>,
    joint_errors: Vec<(Uuid, JointError)>,
    joint_warnings: Vec<(Uuid, usize)>,
    input_errors: Vec<(Uuid, InputError)>,
    joint_moves: Vec<(Uuid, Option<Uuid>)>,
    seated: Vec<Uuid>,
    joined: Vec<(Uuid, Uuid)>,
    applied: Vec<AppliedJoint>,
    together: Vec<(Uuid, Isometry3<f64>)>,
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

    /// Every placed part where it really stands.
    #[must_use]
    pub fn standing(&self) -> Vec<Occurrence> {
        let mut parts = self.model.occurrences.clone();
        for part in &mut parts {
            part.placement = *self.together.get(&part.id).unwrap_or(&part.placement);
        }
        parts
    }

    /// Every placed part where the whole of `explosion` moves it, and the ways they took there,
    /// each from the middle of its part, without any when `explosion` shows none.
    #[must_use]
    pub fn apart(&self, explosion: &Explosion) -> (Vec<Occurrence>, Vec<Vec<[f64; 3]>>) {
        let mut parts = self.standing();
        let places = places(&parts);
        let mut ways = explosion.trails(&places);
        ways.retain(|_, _| explosion.trails);
        let shifts = explosion.shifts(&places, None);
        let mut trails = Vec::new();
        for part in &mut parts {
            let way = ways.get(&part.id).and_then(|way| -> Option<Vec<[f64; 3]>> {
                let (low, high) = part.source.enclosing_box()?;
                let from = part.placement * nalgebra::center(&low.into(), &high.into());
                Some(way.iter().map(|by| (from + by).into()).collect())
            });
            trails.extend(way);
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
            override_failures: self.override_failures.clone(),
            joint_errors: self.joint_errors.clone(),
            joint_warnings: self.joint_warnings.clone(),
            input_errors: self.input_errors.clone(),
            joint_moves: self.joint_moves.clone(),
            seated: self.seated.clone(),
            joined: self.joined.iter().map(|(a, b)| (*a, *b)).collect(),
            applied: self.applied.clone(),
            together: self.together.iter().map(|(a, b)| (*a, *b)).collect(),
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
            joint_errors: self.joint_errors,
            joint_warnings: self.joint_warnings,
            input_errors: self.input_errors,
            joint_moves: self.joint_moves,
            seated: self.seated,
            joined: self.joined.into_iter().collect(),
            applied: self.applied,
            together: self.together.into_iter().collect(),
        })
    }
}

impl Assembly {
    /// Places the instances and applies the joints in creation order. With a session, its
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
        if let Some(draft) = session.and_then(|s| s.draft) {
            draft.splice_into(&mut instances, &mut joints);
        }
        if let Some(dragged) = session.and_then(|s| s.drag) {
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
        for joint in &joints {
            let (resolved, error) = joint.resolved(self.parameters());
            state.input_errors.extend(error.map(|e| (joint.id, e)));
            state.join(&resolved);
        }
        let shown = session.and_then(|s| s.exploded);
        let exploded = shown.and_then(|shown| {
            session
                .and_then(|s| s.draft?.explosion())
                .filter(|e| e.id == shown.explosion)
                .or_else(|| self.explosion(shown.explosion))
        });
        state.into_built(session.map(|s| s.hidden), exploded.zip(shown))
    }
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
    let own = sources
        .built(instance.source, &ParameterOverrides::new())
        .ok()?;
    built
        .errors
        .iter()
        .find(|e| own.errors.iter().all(|o| o.step != e.step))
        .map(|e| e.step)
}

#[derive(Default)]
struct BuildState {
    /// Placed instances in list order.
    occurrences: Vec<Occurrence>,
    /// Instances joined so far, each pointing towards its rigid group's root.
    joined: HashMap<Uuid, Uuid>,
    /// Name and constraint of every joint applied so far.
    joints: Vec<(String, JointConstraint)>,
    joint_moves: Vec<(Uuid, Option<Uuid>)>,
    seated: Vec<Uuid>,
    instance_errors: Vec<(Uuid, SourceError)>,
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
        let source = built.and_then(|built| select(&instance.target, built));
        match source {
            Ok(source) if source.shape.faces().next().is_none() => {
                self.instance_errors.push((instance.id, SourceError::Empty));
            }
            Ok(source) => self.occurrences.push(Occurrence {
                id: instance.id,
                source,
                placement: isometry(&instance.placement),
                grounded: instance.grounded,
                shown: false,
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
        let facing = joint.facing(seated);
        let rest = Isometry3::from_parts(
            Translation3::from(Vector3::from(joint.offset)),
            UnitQuaternion::from_scaled_axis(joint.axis.direction() * joint.angle_deg.to_radians()),
        );
        let parts = [first.instance, second.instance];
        let constraint = JointConstraint {
            kind: joint.kind,
            parts,
            frames: [
                self.pose(first.instance).inverse() * first_frame,
                self.pose(second.instance).inverse() * second_frame,
            ],
            rest,
            facing,
            axis: joint.axis.from_z(),
        };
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
            let mut delta = second_frame * rest * facing * first_frame.inverse();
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
            if !self.solve_joints(&constraint, groups) {
                let (holding, _) = self
                    .joints
                    .iter()
                    .rev()
                    .find(|(_, held)| {
                        groups.contains(&self.group_of(held.parts[0]))
                            && held
                                .parts
                                .iter()
                                .any(|p| parts.contains(p) && !self.part_grounded(*p))
                    })
                    .expect(
                        "a part of the pair that is not grounded was joined by an earlier joint",
                    );
                self.joint_errors
                    .push((joint.id, JointError::Conflict(holding.clone())));
                return;
            }
        }
        if moving_group != fixed_group {
            self.joined.insert(moving_group, fixed_group);
        }
        self.joint_moves.push((joint.id, moved));
        self.joints.push((joint.name.clone(), constraint));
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
            .map(|(_, j)| j)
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

    /// Moves the parts of `explosion` apart, over what the joints hold. Returns where they stood.
    fn explode(&mut self, explosion: &Explosion, until: Option<Uuid>) -> Places {
        let mut together = self.poses();
        let shifts = explosion.shifts(&together, until);
        for occurrence in &mut self.occurrences {
            if let Some(shift) = shifts.get(&occurrence.id) {
                occurrence.placement.translation.vector += shift;
            }
        }
        together.retain(|part, _| shifts.contains_key(part));
        together
    }

    fn into_built(
        mut self,
        hidden: Option<&BTreeSet<Uuid>>,
        exploded: Option<(&Explosion, Exploded)>,
    ) -> BuiltAssembly {
        let applied = self
            .joints
            .iter()
            .zip(&self.joint_moves)
            .map(|((_, joint), (_, moved))| {
                let mut axis = self.pose(joint.parts[1])
                    * joint.frames[1]
                    * Isometry3::from_parts(joint.rest.translation, joint.axis);
                if *moved == Some(joint.parts[1]) {
                    axis *=
                        UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI);
                }
                AppliedJoint {
                    kind: joint.kind,
                    parts: joint.parts,
                    axis,
                }
            })
            .collect();
        let together =
            exploded.map_or_default(|(explosion, shown)| self.explode(explosion, shown.until));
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
            joint_errors: self.joint_errors,
            joint_warnings: self.joint_warnings,
            input_errors: self.input_errors,
            joint_moves: self.joint_moves,
            seated: self.seated,
            joined: self.joined,
            applied,
            together,
        }
    }
}
