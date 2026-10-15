//! How far a built instance can still move, for drags of the instance.

use crate::build::BuiltAssembly;
use nalgebra::Isometry3;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Freedom {
    /// Grounded, rigidly held, or placed by several joints: drags don't move it.
    Held,
    /// The root of a group that isn't grounded: a drag moves its placement, its group follows.
    Free,
    /// Placed by one joint on parts that stay: it moves only about or along the joint axis.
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

    #[must_use]
    pub fn freedom(&self, instance: Uuid) -> Freedom {
        let occurrences = &self.model.occurrences;
        if !occurrences
            .iter()
            .any(|o| o.step == instance && !o.grounded)
        {
            return Freedom::Held;
        }
        if !self.joined.contains_key(&instance) {
            let grounded = occurrences
                .iter()
                .any(|o| o.grounded && self.group_of(o.step) == instance);
            return if grounded {
                Freedom::Held
            } else {
                Freedom::Free
            };
        }
        let mut on = self
            .joint_moves
            .iter()
            .zip(&self.applied)
            .filter(|(_, joint)| joint.parts.contains(&instance));
        match (on.next(), on.next()) {
            (Some(((id, moved), joint)), None)
                if *moved == Some(instance) && (joint.kind.turns() || joint.kind.slides()) =>
            {
                Freedom::Joint {
                    joint: *id,
                    axis: joint.axis,
                    turns: joint.kind.turns(),
                    slides: joint.kind.slides(),
                }
            }
            _ => Freedom::Held,
        }
    }
}
