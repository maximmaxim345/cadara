//! What Accept and a drag store of the build, so that later builds start from what the user saw.

use crate::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use crate::build::{AppliedJoint, BuiltAssembly};
use crate::flexible::Position;
use crate::joint::{Joint, JointChange};
use crate::linkage::{Bodies, JointValue, Stand};
use crate::number::{Number, Numbered};
use modeling_module::expression::Values;
use modeling_module::occurrence::{isometry, placement};
use module::DataSection;
use nalgebra::Isometry3;
use std::collections::{BTreeSet, HashMap, HashSet};
use uuid::Uuid;

/// The shift in millimeters and the turn in radians up to which a part lies where it is stored.
const NEAR: f64 = 1e-9;

impl BuiltAssembly {
    /// The angle and offset at which `joint` stands, `None` for a joint that failed.
    #[must_use]
    pub fn stands(&self, joint: Uuid) -> Option<JointValue> {
        let applied = self.applied.iter().find(|applied| applied.id == joint)?;
        let bodies = Bodies::of(self.jointed());
        Some(if bodies.stands_as_stored(applied) {
            applied.value()
        } else {
            bodies.value(applied)
        })
    }

    /// The changes giving `joint` the angle and offset at which it stands, none where it stands as
    /// stored and for a number with an expression.
    pub(crate) fn standing(&self, joint: &Joint) -> Vec<JointChange> {
        let bodies = Bodies::of(self.jointed());
        let applied = self.applied.iter().find(|applied| applied.id == joint.id);
        applied.map_or_else(Vec::new, |applied| standing(&bodies, applied, joint))
    }

    /// The changes to `assembly`, built with the accepted `joint`, that store where the build put
    /// the parts of its group and of those linked with it, for when a joint fails later, and the
    /// angles and offsets a loop or a motion link gave its joints, so it closes the same way
    /// again. A number with an expression keeps it, and a joint inside a flexible instance stands
    /// there for that instance alone.
    /// Empty for a joint that failed, and unless all joints are solved together: the solver of
    /// before would move the parts on from there.
    #[must_use]
    pub fn kept(&self, assembly: &Assembly, joint: Uuid) -> Vec<AssemblyTransaction> {
        if !assembly.solves_together() {
            return Vec::new();
        }
        let Some(accepted) = self.applied.iter().find(|applied| applied.id == joint) else {
            return Vec::new();
        };
        self.kept_around(assembly, accepted.parts()[0])
    }

    /// Like [`Self::kept`] for the group of `part`, with the accepted positions of an instance.
    pub(crate) fn kept_around(&self, assembly: &Assembly, part: Uuid) -> Vec<AssemblyTransaction> {
        let jointed = self.jointed();
        let groups = jointed.linked_groups(vec![jointed.group_of(part)]);
        self.stored(assembly, |part| groups.contains(&jointed.group_of(part)))
    }

    /// The changes to `assembly` that store where the parts go that `edits`, which move a part, set
    /// a joint or flex an instance, take along, for when a joint fails later. This is a build with these edits or
    /// others of the same drag. Empty unless all joints are solved together, like [`Self::kept`].
    #[must_use]
    pub fn taken_along(
        &self,
        assembly: &Assembly,
        edits: &[AssemblyTransaction],
    ) -> Vec<AssemblyTransaction> {
        if !assembly.solves_together() {
            return Vec::new();
        }
        let mut dropped = assembly.clone();
        let mut turned = HashSet::new();
        let mut inside: HashMap<Uuid, JointValue> = HashMap::new();
        let mut moved = HashSet::new();
        let mut flexed = HashSet::new();
        for edit in edits {
            if let AssemblyTransaction::EditInstance {
                id,
                change: InstanceChange::SetPosition(position),
            } = edit
            {
                let path = [&[*id], &position.path[..], &[position.joint]].concat();
                if let Some((joint, to)) = self.applied_at(&path).zip(position.value) {
                    let value = (inside.entry(joint.id)).or_insert_with(|| joint.value());
                    if Number::JOINT.contains(&position.number) {
                        *value.number(position.number) = to;
                    }
                }
            }
            match edit {
                AssemblyTransaction::EditJoint { id, .. } => turned.insert(*id),
                AssemblyTransaction::EditInstance {
                    id,
                    change: InstanceChange::SetPlacement(_) | InstanceChange::MoveNumbers(_),
                } => moved.insert(*id),
                AssemblyTransaction::EditInstance {
                    id,
                    change: InstanceChange::SetFlexible(_) | InstanceChange::SetPosition(_),
                } => flexed.insert(*id),
                _ => continue,
            };
            dropped.apply(edit.clone());
        }
        let jointed = self.jointed();
        let groups: HashSet<Uuid> = (self.applied.iter())
            .filter(|joint| turned.contains(&joint.id))
            .map(|joint| joint.parts()[0])
            .chain(moved.iter().chain(&flexed).copied())
            .map(|part| jointed.group_of(part))
            .collect();
        let values = Values::new(dropped.parameters());
        let resolved = |id: Uuid| Some(dropped.joint(id)?.resolved(&values).0);
        // Each part on the one its joint hangs it on, that one first.
        let mut stand: HashMap<Uuid, Isometry3<f64>> = HashMap::new();
        let mut left: Vec<&Stand> = (self.stands.iter())
            .filter(|part| groups.contains(&jointed.group_of(part.id)))
            .collect();
        let mut before = usize::MAX;
        while left.len() < before {
            before = left.len();
            left.retain(|part| {
                let hung = (self.moves.iter()).position(|(_, moved)| *moved == Some(part.id));
                let at = match hung.map(|index| &self.applied[index]) {
                    // Not from this build, which may be older than the last move of the part.
                    None => (dropped.instance(part.id)).map_or(part.placement, |instance| {
                        isometry(&instance.resolved(&values).0.placement)
                    }),
                    Some(joint) => {
                        let on = joint.other(part.id);
                        let (Some(at), Some(was)) = (stand.get(&on), jointed.stand(on)) else {
                            return true;
                        };
                        let edited =
                            (inside.get(&joint.id).map(|to| joint.at(*to))).or_else(|| {
                                let to = turned.contains(&joint.id).then(|| resolved(joint.id));
                                to.flatten().map(|to| self.set_to(joint, &to))
                            });
                        at * edited.map_or_else(
                            || was.placement.inv_mul(&part.placement),
                            |joint| joint.hangs(part.id),
                        )
                    }
                };
                stand.insert(part.id, at);
                false
            });
        }
        (self.stands.iter())
            .filter_map(|part| lies(dropped.instance(part.id)?, stand.get(&part.id)?))
            .collect()
    }

    /// The changes solving all joints of `assembly` together, which this is the build of. They
    /// store where the parts stand like [`Self::kept`], so a part moves only where a limit or a
    /// conflict that did not count before moves it. Empty when they already are.
    #[must_use]
    pub fn solve_together(&self, assembly: &Assembly) -> Vec<AssemblyTransaction> {
        let mut changes = assembly.solve_together();
        if !changes.is_empty() {
            let mut together = assembly.clone();
            for change in &changes {
                together.apply(change.clone());
            }
            changes.extend(self.stored(&together, |_| true));
        }
        changes
    }

    /// The changes to `assembly` storing where the parts `of` accepts stand.
    fn stored(&self, assembly: &Assembly, of: impl Fn(Uuid) -> bool) -> Vec<AssemblyTransaction> {
        let mut kept = Vec::new();
        if assembly.solves_together() {
            let bodies = Bodies::of(self.jointed());
            for applied in &self.applied {
                if !of(applied.parts()[0]) || bodies.stands_as_stored(applied) {
                    continue;
                }
                let Some(joint) = assembly.joint(applied.id) else {
                    kept.extend(self.positions(applied, bodies.value(applied)));
                    continue;
                };
                let changes = standing(&bodies, applied, joint).into_iter();
                kept.extend(changes.map(|change| AssemblyTransaction::EditJoint {
                    id: joint.id,
                    change,
                }));
            }
        }
        let parts = self.stands.iter().filter(|part| of(part.id));
        kept.extend(parts.filter_map(|part| lies(assembly.instance(part.id)?, &part.placement)));
        kept
    }

    /// The changes storing where the joints inside flexible instances stand that move with the
    /// parts of the joints `gone`, for when these go.
    pub(crate) fn flexed_with(&self, gone: &[Uuid]) -> Vec<AssemblyTransaction> {
        let jointed = self.jointed();
        let group = |applied: &AppliedJoint| jointed.group_of(applied.parts()[0]);
        let going = self.applied.iter().filter(|a| gone.contains(&a.id));
        let groups: BTreeSet<Uuid> = going.map(group).collect();
        if groups.is_empty() {
            return Vec::new();
        }
        let bodies = Bodies::of(jointed);
        (self.applied.iter())
            .filter(|applied| groups.contains(&group(applied)))
            .filter(|applied| !bodies.stands_as_stored(applied))
            .flat_map(|applied| self.positions(applied, bodies.value(applied)))
            .collect()
    }

    /// The changes storing that `joint`, inside a flexible instance, stands `at` its values.
    #[allow(clippy::float_cmp, reason = "a value that did not change is the same")]
    fn positions(
        &self,
        joint: &AppliedJoint,
        at: JointValue,
    ) -> impl Iterator<Item = AssemblyTransaction> + '_ {
        let (instances, id) = self.joint_path(joint.id);
        let was = joint.value();
        let bound = joint.bound;
        (instances.split_first().into_iter()).flat_map(move |(instance, path)| {
            (Number::JOINT.into_iter().zip(bound))
                .filter(move |(number, bound)| !bound && at.get(*number) != was.get(*number))
                .map(move |(number, _)| AssemblyTransaction::EditInstance {
                    id: *instance,
                    change: InstanceChange::SetPosition(Position {
                        path: path.to_vec(),
                        joint: id,
                        number,
                        value: Some(at.get(number)),
                    }),
                })
        })
    }

    /// The applied `joint` once it is changed to `to`.
    fn set_to(&self, joint: &AppliedJoint, to: &Joint) -> AppliedJoint {
        let seated = self.seated.contains(&to.id);
        AppliedJoint::of(to, joint.parts(), joint.constraint.frames, seated)
    }
}

impl AppliedJoint {
    /// Where `part` is in the frame of the other part, which holds it at the joint's values.
    fn hangs(&self, part: Uuid) -> Isometry3<f64> {
        let first = self.first();
        if part == self.parts()[0] {
            first
        } else {
            first.inverse()
        }
    }
}

/// See [`BuiltAssembly::standing`].
fn standing(bodies: &Bodies<'_>, applied: &AppliedJoint, joint: &Joint) -> Vec<JointChange> {
    if bodies.stands_as_stored(applied) {
        return Vec::new();
    }
    let mut at = bodies.value(applied);
    for number in Number::JOINT {
        if joint.expressions.get(number).is_some() {
            if let Some(stored) = joint.value(number) {
                *at.number(number) = stored;
            }
        }
    }
    joint.moved_to(&at)
}

/// Whether a part at `from` counts as lying at `to`.
pub fn near(from: &Isometry3<f64>, to: &Isometry3<f64>) -> bool {
    let off = from.inv_mul(to);
    off.translation.vector.norm() < NEAR && off.rotation.angle() < NEAR
}

/// The change storing that `instance` lies `at`, `None` when it does or an expression places it.
fn lies(instance: &Instance, at: &Isometry3<f64>) -> Option<AssemblyTransaction> {
    let bound =
        (Number::PLACEMENT.into_iter()).any(|number| instance.expressions().get(number).is_some());
    let lies = near(&isometry(&instance.placement), at);
    (!instance.grounded && !bound && !lies).then(|| AssemblyTransaction::EditInstance {
        id: instance.id,
        change: InstanceChange::SetPlacement(placement(at)),
    })
}
