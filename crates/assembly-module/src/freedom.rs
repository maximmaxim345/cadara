//! How far a built instance can still move, for drags of the instance.

use crate::build::{AppliedJoint, BuiltAssembly};
use crate::joint::JointKind;
use nalgebra::Isometry3;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Freedom {
    /// Grounded, rigidly fixed to a grounded part or in a grounded group with a loop: drags don't move it.
    Held,
    /// In a group without a grounded part: a drag moves `root`'s placement, its group follows.
    Free { root: Uuid },
    /// It and the parts rigidly fixed to it are placed by a joint that leaves motion: they move
    /// only about or along the joint axis, carrying the parts jointed onto them.
    Joint {
        joint: Uuid,
        /// The joint axis through the second snap shifted by the offset. Z points the way a
        /// growing angle turns and a growing offset slides this instance, against the
        /// joint axis when the second snap is on its side.
        axis: Isometry3<f64>,
        turns: bool,
        slides: bool,
    },
}

impl BuiltAssembly {
    fn group_of(&self, mut instance: Uuid) -> Uuid {
        while let Some(parent) = self.joined.get(&instance) {
            instance = *parent;
        }
        instance
    }

    /// The axis of the applied `joint` through its offset second snap, Z pointing the way a
    /// growing angle turns and a growing offset slides the part it moved, `None` for a joint that failed.
    #[must_use]
    pub fn joint_axis(&self, joint: Uuid) -> Option<Isometry3<f64>> {
        self.joint_moves
            .iter()
            .zip(&self.applied)
            .find(|((id, _), _)| *id == joint)
            .map(|(_, applied)| applied.axis)
    }

    /// The joint that places `instance` on the part nearer to its group's grounded part or root.
    fn placed_by(&self, instance: Uuid) -> Option<(Uuid, &AppliedJoint)> {
        self.joint_moves
            .iter()
            .zip(&self.applied)
            .find(|((_, moved), _)| *moved == Some(instance))
            .map(|((id, _), joint)| (*id, joint))
    }

    fn grounded(&self, instance: Uuid) -> bool {
        self.model
            .occurrences
            .iter()
            .any(|o| o.id == instance && o.grounded)
    }

    /// The part that places all parts Rigid joints fix to `instance`, `None` when one is grounded.
    fn body(&self, mut instance: Uuid) -> Option<Uuid> {
        while !self.grounded(instance) {
            match self.placed_by(instance) {
                Some((_, joint)) if joint.kind == JointKind::Rigid => {
                    let [first, second] = joint.parts;
                    instance = if instance == first { second } else { first };
                }
                _ => return Some(instance),
            }
        }
        None
    }

    #[must_use]
    pub fn freedom(&self, instance: Uuid) -> Freedom {
        if !self.model.occurrences.iter().any(|o| o.id == instance) {
            return Freedom::Held;
        }
        let Some(body) = self.body(instance) else {
            return Freedom::Held;
        };
        let root = self.group_of(instance);
        let in_loop = self
            .joint_moves
            .iter()
            .zip(&self.applied)
            .filter(|((_, moved), _)| moved.is_none())
            .map(|(_, joint)| joint.parts)
            .any(|[first, second]| {
                self.group_of(first) == root && self.body(first) != self.body(second)
            });
        match self.placed_by(body) {
            Some((joint, applied)) if !in_loop => Freedom::Joint {
                joint,
                axis: applied.axis,
                turns: applied.kind.turns(),
                slides: applied.kind.slides(),
            },
            _ if self.grounded(root) => Freedom::Held,
            _ => Freedom::Free { root },
        }
    }
}
