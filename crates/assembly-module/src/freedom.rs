//! How far a built instance can still move, for drags of the instance.

use crate::build::{AppliedJoint, BuiltAssembly};
use crate::joint::JointKind;
use nalgebra::Isometry3;
use std::collections::HashSet;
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
    /// A copy is fixed to the part its pattern follows when the part it copies is too.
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
        let copy = self.copies.iter().find(|c| c.id == instance)?;
        let body = self.body(copy.on?)?;
        (self.body(copy.from) == Some(body)).then_some(body)
    }

    /// The roots of the groups that move with that of `instance`, also through copies fixed to it.
    fn roots(&self, instance: Uuid) -> Vec<Uuid> {
        let mut roots = vec![self.group_of(instance)];
        let parents: HashSet<&Uuid> = self.joined.values().collect();
        let jointed = self.copies.iter();
        let jointed =
            jointed.filter(|c| parents.contains(&c.id) || self.joined.contains_key(&c.id));
        let links = jointed.filter_map(|copy| {
            let body = self.body(copy.id)?;
            Some([self.group_of(copy.id), self.group_of(body)])
        });
        let links: Vec<[Uuid; 2]> = links.collect();
        while let Some(more) = links.iter().find_map(|[a, b]| {
            let more = if roots.contains(a) { b } else { a };
            (roots.contains(a) != roots.contains(b)).then_some(*more)
        }) {
            roots.push(more);
        }
        roots
    }

    #[must_use]
    pub fn freedom(&self, instance: Uuid) -> Freedom {
        if !self.model.occurrences.iter().any(|o| o.id == instance) {
            return Freedom::Held;
        }
        if self.copies.iter().any(|c| c.id == instance) {
            return Freedom::Held;
        }
        let Some(body) = self.body(instance) else {
            return Freedom::Held;
        };
        let roots = self.roots(body);
        let root = roots[0];
        let closing = self.joint_moves.iter().zip(&self.applied);
        let closing = closing
            .filter(|((_, moved), joint)| {
                moved.is_none() && roots.contains(&self.group_of(joint.parts[0]))
            })
            .map(|(_, joint)| joint.parts.map(|part| self.body(part)));
        let loops: Vec<_> = closing.filter(|[a, b]| a != b).collect();
        let fixed = self.grounded(root) || loops.iter().flatten().any(Option::is_none);
        match self.placed_by(body) {
            Some((joint, applied)) if loops.is_empty() => Freedom::Joint {
                joint,
                axis: applied.axis,
                turns: applied.kind.turns(),
                slides: applied.kind.slides(),
            },
            _ if fixed => Freedom::Held,
            _ => Freedom::Free { root },
        }
    }
}
