//! How far a built instance can still move, for drags of the instance.

use crate::build::BuiltAssembly;
use nalgebra::Isometry3;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Freedom {
    /// Grounded, held on a grounded group, placed by several joints or in a group with a loop: drags don't move it.
    Held,
    /// In a group without a grounded part: a drag moves `root`'s placement, its group follows.
    Free { root: Uuid },
    /// Placed by one joint that leaves motion: it moves only about or along the joint axis,
    /// carrying the parts jointed onto it.
    Joint {
        joint: Uuid,
        /// The joint axis through the second snap shifted by the offset. Z points the way a
        /// growing angle turns and a growing offset slides this instance, against the
        /// joint axis when the second snap is on this instance.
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

    #[must_use]
    pub fn freedom(&self, instance: Uuid) -> Freedom {
        let occurrences = &self.model.occurrences;
        if !occurrences.iter().any(|o| o.id == instance && !o.grounded) {
            return Freedom::Held;
        }
        let root = self.group_of(instance);
        let in_loop = self
            .joint_moves
            .iter()
            .zip(&self.applied)
            .any(|((_, moved), joint)| {
                moved.is_none() && joint.parts.iter().any(|p| self.group_of(*p) == root)
            });
        let mut placing = self
            .joint_moves
            .iter()
            .zip(&self.applied)
            .filter(|((_, moved), _)| *moved == Some(instance));
        if let (false, Some(((id, _), joint)), None) = (in_loop, placing.next(), placing.next()) {
            if joint.kind.turns() || joint.kind.slides() {
                return Freedom::Joint {
                    joint: *id,
                    axis: joint.axis,
                    turns: joint.kind.turns(),
                    slides: joint.kind.slides(),
                };
            }
        }
        let grounded = occurrences
            .iter()
            .any(|o| o.grounded && self.group_of(o.id) == root);
        if grounded {
            Freedom::Held
        } else {
            Freedom::Free { root }
        }
    }
}
