use super::{body_is_empty, WalkState};
use crate::built_model::{JointGrounding, RepairTransactionHint};
use crate::joint_solver::{self, JointConstraint};
use crate::occurrence::Occurrence;
use crate::operation::insert::{Insert, InsertError};
use crate::operation::joint::{Joint, PartRef, Snap};
use crate::persistent_data::Step;
use crate::snap::{snap_frame, SnapError};
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Why a joint's snap has no frame in the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum JointSnapError {
    #[error("The part this joint uses is not inserted before it.")]
    NotInserted,
    #[error(transparent)]
    Snap(#[from] SnapError),
}

impl WalkState<'_> {
    /// Places the source document's model and names its faces and edges
    /// after the source's names.
    pub(super) fn apply_insert(&mut self, step: Uuid, insert: &Insert) {
        let source = match self
            .sources
            .built(insert.source)
            .and_then(|built| insert.target.select(built))
        {
            Ok(built) => built,
            Err(e) => {
                self.fail(step, &e.to_string());
                return;
            }
        };
        if body_is_empty(&source.shape) {
            self.fail(step, &InsertError::Empty.to_string());
            return;
        }
        self.occurrences.push(Occurrence {
            step,
            source,
            placement: crate::occurrence::isometry(&insert.placement),
            grounded: insert.grounded,
        });
    }

    fn group_of(&self, mut part: PartRef) -> PartRef {
        while let Some(parent) = self.joined.get(&part) {
            part = *parent;
        }
        part
    }

    fn group_grounded(&self, group: PartRef) -> bool {
        group == PartRef::Own
            || self
                .occurrences
                .iter()
                .any(|o| o.grounded && self.group_of(PartRef::Insert(o.step)) == group)
    }

    fn snap_world_frame(&self, snap: &Snap) -> Result<Isometry3<f64>, JointSnapError> {
        match snap.part {
            PartRef::Own => Ok(snap_frame(&self.names, &self.body, snap)?),
            PartRef::Insert(step) => {
                let occurrence = self
                    .occurrences
                    .iter()
                    .find(|o| o.step == step)
                    .ok_or(JointSnapError::NotInserted)?;
                let local = snap_frame(&occurrence.source.names, &occurrence.source.shape, snap)?;
                Ok(occurrence.placement * local)
            }
        }
    }

    pub(super) fn apply_joint(&mut self, joint_step: &Step, joint: &Joint) {
        let step = joint_step.id;
        let (Some(moving), Some(fixed)) = (&joint.moving, &joint.fixed) else {
            return;
        };
        if moving.part == fixed.part {
            self.fail(step, "Both snaps of this joint are on the same part.");
            return;
        }
        let frames = self
            .snap_world_frame(moving)
            .and_then(|m| Ok((m, self.snap_world_frame(fixed)?)));
        let (moving_frame, fixed_frame) = match frames {
            Ok(frames) => frames,
            Err(JointSnapError::NotInserted) => {
                self.fail(step, &JointSnapError::NotInserted.to_string());
                return;
            }
            Err(JointSnapError::Snap(e)) => {
                self.fail_repairable(step, &e.to_string(), RepairTransactionHint::JointSnap);
                return;
            }
        };
        let facing = if joint.flip {
            UnitQuaternion::identity()
        } else {
            UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI)
        };
        let rest = Isometry3::from_parts(
            Translation3::from(Vector3::from(joint.offset)),
            UnitQuaternion::from_axis_angle(&Vector3::z_axis(), joint.angle_deg.to_radians()),
        );
        let parts = [moving.part, fixed.part];
        let constraint = JointConstraint {
            kind: joint.kind,
            parts,
            frames: [
                self.pose(moving.part).inverse() * moving_frame,
                self.pose(fixed.part).inverse() * fixed_frame,
            ],
            rest,
            facing,
        };
        let (mut moving_group, mut fixed_group) =
            (self.group_of(moving.part), self.group_of(fixed.part));
        let grounded = [
            self.group_grounded(moving_group),
            self.group_grounded(fixed_group),
        ];
        self.joint_grounding.push(JointGrounding {
            step,
            moving: grounded[0],
            fixed: grounded[1],
        });
        if moving_group != fixed_group && !(grounded[0] && grounded[1]) {
            let mut delta = fixed_frame * rest * facing * moving_frame.inverse();
            if grounded[0] {
                std::mem::swap(&mut moving_group, &mut fixed_group);
                delta = delta.inverse();
            }
            for index in 0..self.occurrences.len() {
                if self.group_of(PartRef::Insert(self.occurrences[index].step)) == moving_group {
                    let occurrence = &mut self.occurrences[index];
                    occurrence.placement = delta * occurrence.placement;
                }
            }
        } else if !constraint.holds(&self.poses()) {
            if parts.iter().all(|p| self.part_grounded(*p)) {
                self.fail(
                    step,
                    "Both parts are grounded, so the joint can't move either.",
                );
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
                self.fail(step, &format!("This joint conflicts with {holding}."));
                return;
            }
        }
        if moving_group != fixed_group {
            self.joined.insert(moving_group, fixed_group);
        }
        self.joints.push((joint_step.name.clone(), constraint));
    }

    fn part_grounded(&self, part: PartRef) -> bool {
        match part {
            PartRef::Own => true,
            PartRef::Insert(step) => self
                .occurrences
                .iter()
                .any(|o| o.step == step && o.grounded),
        }
    }

    fn pose(&self, part: PartRef) -> Isometry3<f64> {
        match part {
            PartRef::Own => Isometry3::identity(),
            PartRef::Insert(step) => self
                .occurrences
                .iter()
                .find(|o| o.step == step)
                .map_or_else(Isometry3::identity, |o| o.placement),
        }
    }

    fn poses(&self) -> BTreeMap<PartRef, Isometry3<f64>> {
        std::iter::once(PartRef::Own)
            .chain(self.occurrences.iter().map(|o| PartRef::Insert(o.step)))
            .map(|p| (p, self.pose(p)))
            .collect()
    }

    /// Solves `added` with every joint already holding the parts of `groups`,
    /// moving their parts that are not grounded. Leaves the placements as
    /// they were when the joints can't all hold.
    fn solve_joints(&mut self, added: &JointConstraint, groups: [PartRef; 2]) -> bool {
        let joints: Vec<&JointConstraint> = self
            .joints
            .iter()
            .map(|(_, j)| j)
            .filter(|j| groups.contains(&self.group_of(j.parts[0])))
            .chain([added])
            .collect();
        let free: Vec<PartRef> = self
            .occurrences
            .iter()
            .map(|o| PartRef::Insert(o.step))
            .filter(|p| groups.contains(&self.group_of(*p)) && !self.part_grounded(*p))
            .collect();
        let mut poses = self.poses();
        if !joint_solver::solve(&joints, &mut poses, &free) {
            return false;
        }
        for occurrence in &mut self.occurrences {
            occurrence.placement = poses[&PartRef::Insert(occurrence.step)];
        }
        true
    }
}
