//! What Accept and a drag store of the build, so that later builds start from what the user saw.

use crate::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use crate::build::{AppliedJoint, BuiltAssembly};
use crate::joint::{Joint, JointChange};
use crate::linkage::{Bodies, JointValue, Jointed};
use crate::number::{Number, Numbered};
use modeling_module::expression::Values;
use modeling_module::occurrence::{isometry, placement, Occurrence};
use module::DataSection;
use nalgebra::Isometry3;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// The shift in millimeters and the turn in radians up to which a part lies where it is stored.
const NEAR: f64 = 1e-9;

impl BuiltAssembly {
    /// The parts where the joints hold them, also in an exploded view.
    pub(crate) fn held_parts(&self) -> Cow<'_, [Occurrence]> {
        let parts = &self.model.occurrences;
        if self.together.is_empty() {
            return Cow::Borrowed(parts);
        }
        let held = parts.iter().map(|part| Occurrence {
            placement: self.placement(part.id).unwrap_or(part.placement),
            ..part.clone()
        });
        Cow::Owned(held.collect())
    }

    /// The angle and offset at which `joint` stands, `None` for a joint that failed.
    #[must_use]
    pub fn stands(&self, joint: Uuid) -> Option<JointValue> {
        let applied = self.applied.iter().find(|applied| applied.id == joint)?;
        let occurrences = &self.held_parts();
        let parts = Jointed {
            occurrences,
            ..self.jointed()
        };
        Some(Bodies::of(parts).value(applied))
    }

    /// The changes giving `joint` the angle and offset at which it stands, none where it stands as
    /// stored and for a number with an expression.
    pub(crate) fn standing(&self, joint: &Joint) -> Vec<JointChange> {
        let bodies = Bodies::of(self.jointed());
        let applied = self.applied.iter().find(|applied| applied.id == joint.id);
        applied.map_or_else(Vec::new, |applied| standing(&bodies, applied, joint))
    }

    /// The changes to `assembly`, built with the accepted `joint`, that store where the build put
    /// the parts of its group, for when a joint fails later, and the angles and offsets a loop
    /// gave its joints, so it closes the same way again. A number with an expression keeps it.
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
        let jointed = self.jointed();
        let group = jointed.group_of(accepted.parts()[0]);
        self.stored(assembly, |part| jointed.group_of(part) == group)
    }

    /// The changes to `assembly` that store where the parts go that `edits`, which move a part or
    /// set a joint, take along, for when a joint fails later. This is a build with these edits or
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
        let mut moved = HashSet::new();
        for edit in edits {
            match edit {
                AssemblyTransaction::EditJoint { id, .. } => turned.insert(*id),
                AssemblyTransaction::EditInstance {
                    id,
                    change: InstanceChange::SetPlacement(_) | InstanceChange::MoveNumbers(_),
                } => moved.insert(*id),
                _ => continue,
            };
            dropped.apply(edit.clone());
        }
        let occurrences = &self.held_parts();
        let jointed = Jointed {
            occurrences,
            ..self.jointed()
        };
        let groups: HashSet<Uuid> = (self.applied.iter())
            .filter(|joint| turned.contains(&joint.id))
            .map(|joint| joint.parts()[0])
            .chain(moved.iter().copied())
            .map(|part| jointed.group_of(part))
            .collect();
        let values = Values::new(dropped.parameters());
        let resolved = |id: Uuid| Some(dropped.joint(id)?.resolved(&values).0);
        // Each part on the one its joint hangs it on, that one first.
        let mut stand: HashMap<Uuid, Isometry3<f64>> = HashMap::new();
        let mut left: Vec<&Occurrence> = (occurrences.iter())
            .filter(|part| groups.contains(&jointed.group_of(part.id)))
            .collect();
        let mut before = usize::MAX;
        while left.len() < before {
            before = left.len();
            left.retain(|part| {
                let hung = (self.joint_moves.iter()).position(|(_, moved)| *moved == Some(part.id));
                let at = match hung.map(|index| &self.applied[index]) {
                    // Not from this build, which may be older than the last move of the part.
                    None => (dropped.instance(part.id)).map_or(part.placement, |instance| {
                        isometry(&instance.resolved(&values).0.placement)
                    }),
                    Some(joint) => {
                        let on = joint.other(part.id);
                        let (Some(at), Some(was)) = (stand.get(&on), jointed.occurrence(on)) else {
                            return true;
                        };
                        let joint = turned.contains(&joint.id).then(|| resolved(joint.id));
                        let hung = joint.flatten().and_then(|j| self.hung_by(&j, part.id));
                        at * hung.unwrap_or_else(|| was.placement.inv_mul(&part.placement))
                    }
                };
                stand.insert(part.id, at);
                false
            });
        }
        (occurrences.iter())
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
        let occurrences = &self.held_parts();
        if assembly.solves_together() {
            let bodies = Bodies::of(Jointed {
                occurrences,
                ..self.jointed()
            });
            for applied in &self.applied {
                if !of(applied.parts()[0]) {
                    continue;
                }
                let Some(joint) = assembly.joint(applied.id) else {
                    continue;
                };
                let changes = standing(&bodies, applied, joint).into_iter();
                kept.extend(changes.map(|change| AssemblyTransaction::EditJoint {
                    id: joint.id,
                    change,
                }));
            }
        }
        let parts = occurrences.iter().filter(|o| of(o.id));
        kept.extend(parts.filter_map(|part| lies(assembly.instance(part.id)?, &part.placement)));
        kept
    }

    /// Where `part` is in the frame of the other part of `joint`, which holds it at its stored values.
    fn hung_by(&self, joint: &Joint, part: Uuid) -> Option<Isometry3<f64>> {
        let applied = self.applied.iter().find(|applied| applied.id == joint.id)?;
        let parts = applied.parts();
        let seated = self.seated.contains(&joint.id);
        let first = AppliedJoint::of(joint, parts, applied.constraint.frames, seated).first();
        Some(if part == parts[0] {
            first
        } else {
            first.inverse()
        })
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

/// The change storing that `instance` lies `at`, `None` when it does or an expression places it.
fn lies(instance: &Instance, at: &Isometry3<f64>) -> Option<AssemblyTransaction> {
    let bound =
        (Number::PLACEMENT.into_iter()).any(|number| instance.expressions().get(number).is_some());
    let off = isometry(&instance.placement).inv_mul(at);
    let near = off.translation.vector.norm() < NEAR && off.rotation.angle() < NEAR;
    (!instance.grounded && !bound && !near).then(|| AssemblyTransaction::EditInstance {
        id: instance.id,
        change: InstanceChange::SetPlacement(placement(at)),
    })
}
