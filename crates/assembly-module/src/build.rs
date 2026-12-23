//! Building an assembly: its instances placed, its joints solved and its patterns filled.

use crate::assembly::{Assembly, AssemblyTransaction, Instance, InstanceTarget};
use crate::joint::{Joint, JointChange, JointKind, Snap};
use crate::joint_solver::{self, JointConstraint};
use crate::number::{Expressions, Numbered};
use crate::pattern::{
    copy_id, held_elsewhere, CopyKey, InstancePattern, InstancePatternKind, PatternError,
    PlacedCopy, MAX_COPIES,
};
use crate::session::{splice, AssemblySession, DraftItem, ShownSession};
use modeling_module::body::BodyId;
use modeling_module::expression::ParameterOverrides;
use modeling_module::holes::ModelHoles;
use modeling_module::occurrence::{isometry, joined_names, placement, CopyOf, Occurrence};
use modeling_module::persistent_data::{BuiltModel, Derived};
use modeling_module::placement::Placement;
use modeling_module::snap::{SnapError, SnapGeometry};
use modeling_module::step_error::InputError;
use modeling_module::topo::registry::NameRegistry;
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use module::DataSection;
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use occara::shape::{Compound, Shape};
use project::DataId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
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
    /// The joint is on a copy or was reached after `pattern` read `part`.
    #[error("This joint would move a part {pattern} follows. Edit one of them.")]
    Followed { part: Uuid, pattern: String },
    /// The joint is between the copy `copy` and the grounded part `other`.
    #[error("A copy holds still and the other part is grounded, so the joint can't move either.")]
    CopyHeld { copy: Uuid, other: Uuid },
}

#[derive(Debug, Clone)]
pub struct BuiltAssembly {
    /// The placed instances and copies as one compound, `occurrences` holding each instance and
    /// then each copy.
    pub model: Arc<BuiltModel>,
    pub instance_errors: Vec<(Uuid, SourceError)>,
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
    /// Instances joined into a group, each pointing towards its group's root.
    pub(crate) joined: HashMap<Uuid, Uuid>,
    /// The applied joints in the order of `joint_moves`.
    pub(crate) applied: Vec<AppliedJoint>,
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
    copies: Vec<PlacedCopy>,
    pattern_errors: Vec<(Uuid, PatternError)>,
    pattern_warnings: Vec<Uuid>,
    input_errors: Vec<(Uuid, InputError)>,
    joint_moves: Vec<(Uuid, Option<Uuid>)>,
    seated: Vec<Uuid>,
    joined: Vec<(Uuid, Uuid)>,
    applied: Vec<AppliedJoint>,
}

impl BuiltAssembly {
    /// Writes the model into `writer` and keeps the rest for the message's content.
    #[must_use]
    pub fn write(&self, writer: &mut Writer) -> WrittenAssembly {
        WrittenAssembly {
            model: writer.model(&self.model),
            instance_errors: self.instance_errors.clone(),
            override_failures: self.override_failures.clone(),
            joint_errors: self.joint_errors.clone(),
            joint_warnings: self.joint_warnings.clone(),
            copies: self.copies.clone(),
            pattern_errors: self.pattern_errors.clone(),
            pattern_warnings: self.pattern_warnings.clone(),
            input_errors: self.input_errors.clone(),
            joint_moves: self.joint_moves.clone(),
            seated: self.seated.clone(),
            joined: self.joined.iter().map(|(a, b)| (*a, *b)).collect(),
            applied: self.applied.clone(),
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
            copies: self.copies,
            pattern_errors: self.pattern_errors,
            pattern_warnings: self.pattern_warnings,
            input_errors: self.input_errors,
            joint_moves: self.joint_moves,
            seated: self.seated,
            joined: self.joined.into_iter().collect(),
            applied: self.applied,
        })
    }
}

impl Assembly {
    /// Places the instances and applies the joints in creation order, then fills the patterns. With a session, its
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
        let mut patterns = self.patterns().to_vec();
        for shown in session
            .into_iter()
            .flat_map(|s| [s.draft, s.drag])
            .flatten()
        {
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
        let state = self.assemble(&instances, &joints, &patterns, |state, instance| {
            state.place(instance, sources);
        });
        if let Some((next, session)) = session.and_then(|shown| {
            let next = self.kept_beside(shown.draft?, &state)?;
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
        state.find_holes(&joints);
        state.into_built(session.map(|s| s.hidden))
    }

    /// Puts `instances` in with `place`, applies `joints` in creation order and fills `patterns`.
    fn assemble(
        &self,
        instances: &[Instance],
        joints: &[Joint],
        patterns: &[InstancePattern],
        place: impl Fn(&mut BuildState, &Instance),
    ) -> BuildState {
        let mut state = BuildState::default();
        for instance in instances {
            let (resolved, error) = instance.resolved(self.parameters());
            state.input_errors.extend(error.map(|e| (instance.id, e)));
            place(&mut state, &resolved);
        }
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
    /// parts otherwise to each other than shown, it stores the angle and offset that hold them so,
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
        next.kept_as(&Shown::of(placed, &built.joint_moves), placed)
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
        let shown = Shown::of(&before.occurrences, &before.joint_moves);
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
            let joints = || state.joint_moves.iter().zip(&state.joints);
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
                .filter(|(_, (_, constraint))| !as_shown(constraint))
                .map(|(_, (_, constraint))| group(constraint))
                .collect();
            let turned: Vec<(Uuid, JointChange)> = joints()
                .filter(|((joint, moved), _)| moved.is_some() && open.contains(joint))
                .filter(|(_, (_, constraint))| {
                    !as_shown(constraint) || whole_groups && off.contains(&group(constraint))
                })
                .flat_map(|((joint, _), (_, constraint))| {
                    next.held_as_shown(*joint, constraint, &shown.parts)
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
        self.assemble(self.instances(), self.joints(), self.patterns(), place)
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
        if !constraint.parts.iter().all(|part| shown.contains_key(part)) {
            return Vec::new();
        }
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
    parts: BTreeMap<Uuid, Isometry3<f64>>,
    /// The joints that hold.
    held: BTreeSet<Uuid>,
}

impl Shown {
    fn of(parts: &[Occurrence], joint_moves: &[(Uuid, Option<Uuid>)]) -> Self {
        Self {
            parts: parts.iter().map(|o| (o.id, o.placement)).collect(),
            held: joint_moves.iter().map(|(joint, _)| *joint).collect(),
        }
    }
}

/// Whether `a` and `b` place a part at the same spot.
fn near(a: &Isometry3<f64>, b: &Isometry3<f64>) -> bool {
    let step = a.inverse() * b;
    step.translation.vector.norm() < NOISE && step.rotation.angle() < NOISE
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
    /// Parts a filled pattern read, each with the name of the pattern. Nothing moves them later.
    followed: Vec<(Uuid, String)>,
    /// What each filled pattern places, the parts it copies and its copies.
    filled: HashMap<Uuid, Vec<Original>>,
    /// The highest number a placement of each copied instance has.
    numbers: HashMap<Uuid, u32>,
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

    /// The error of a joint that could hold only by moving a part of `groups` a pattern follows.
    fn moves_followed(&self, groups: [Uuid; 2]) -> Option<JointError> {
        let mut followed = self.followed.iter();
        let (part, pattern) = followed.find(|(part, _)| {
            groups.contains(&self.group_of(*part)) && !self.part_grounded(*part)
        })?;
        Some(JointError::Followed {
            part: *part,
            pattern: pattern.clone(),
        })
    }

    /// The error of a joint that doesn't hold between two `parts` nothing moves, of `groups`.
    fn held_error(&self, parts: [Uuid; 2], groups: [Uuid; 2]) -> JointError {
        if let Some(error) = self.moves_followed(groups) {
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
        let grounded = [self.group_held(moving_group), self.group_held(fixed_group)];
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
            let groups = [moving_group, fixed_group];
            if parts.iter().all(|p| self.part_held(*p)) {
                self.joint_errors
                    .push((joint.id, self.held_error(parts, groups)));
                return;
            }
            if !self.solve_joints(&constraint, groups) {
                if let Some(error) = self.moves_followed(groups) {
                    self.joint_errors.push((joint.id, error));
                    return;
                }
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
            self.link(moving_group, fixed_group, moved.is_none());
        }
        self.joint_moves.push((joint.id, moved));
        self.joints.push((joint.name.clone(), constraint));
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
        for id in ids.iter().copied().chain(on) {
            if !self.followed.iter().any(|(known, _)| *known == id) {
                self.followed.push((id, pattern.name.clone()));
            }
        }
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
            .filter(|p| groups.contains(&self.group_of(*p)) && !self.part_held(*p))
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
                let [first, second] = self.joints[*index].1.parts;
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

    fn into_built(mut self, hidden: Option<&BTreeSet<Uuid>>) -> BuiltAssembly {
        self.joint_moves = self.moves();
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
                holes: ModelHoles::default(),
                derived: Derived::default(),
            }),
            instance_errors: self.instance_errors,
            override_failures: self.override_failures,
            joint_errors: self.joint_errors,
            joint_warnings: self.joint_warnings,
            copies: self.copies,
            pattern_errors: self.pattern_errors,
            pattern_warnings: self.pattern_warnings,
            input_errors: self.input_errors,
            joint_moves: self.joint_moves,
            seated: self.seated,
            joined: self.joined,
            applied,
        }
    }
}
