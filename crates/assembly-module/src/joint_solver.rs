//! Levenberg-Marquardt placement of jointed instances, for joints that close a loop.

use crate::joint::JointKind;
use nalgebra::{DMatrix, DVector, Isometry3, Point3, Translation3, UnitQuaternion, Vector3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Largest mismatch, in mm and radians, a joint between settled parts accepts.
pub const JOINT_TOLERANCE: f64 = 1e-6;

const TARGET: f64 = 1e-10;
const MAX_ITERATIONS: usize = 100;
const STEP: f64 = 1e-7;
/// A window of iterations that rejected a step must shrink the residual by
/// `STALL_REDUCTION` to go on. Only accepted steps may be leaving a saddle slowly.
const STALL_WINDOW: usize = 10;
const STALL_REDUCTION: f64 = 1e-3;
/// A loop whose size leaves fewer iterations than this is not started.
const FEWEST_ITERATIONS: u64 = 10;
/// How many multiplications one residual of a joint counts as.
const RESIDUAL_WORK: u64 = 100;

/// The most multiplications one loop takes, counted from its size, about a minute on a laptop.
pub const MAX_WORK: u64 = 200_000_000_000;

/// How a loop of joints ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Solved {
    Holds,
    /// The joints can't all hold.
    Apart,
    /// Solving takes more than [`MAX_WORK`].
    TooLarge,
}

impl Solved {
    fn at(residuals: &DVector<f64>) -> Self {
        if residuals.amax() < JOINT_TOLERANCE {
            Self::Holds
        } else {
            Self::Apart
        }
    }
}

/// One joint as the solver sees it: two snap frames that must meet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JointConstraint {
    pub kind: JointKind,
    /// The first snap's instance, then the second's.
    pub parts: [Uuid; 2],
    /// Each snap's frame in its instance's frame.
    pub frames: [Isometry3<f64>; 2],
    /// Offset and angle in the second snap's frame, the rest position of the free motion.
    pub rest: Isometry3<f64>,
    /// Turn from the rest frame onto the first snap's frame.
    pub facing: UnitQuaternion<f64>,
    /// Turn taking Z onto the joint axis in the second snap's frame.
    pub axis: UnitQuaternion<f64>,
}

impl JointConstraint {
    /// How far the first snap sits from where the second snap wants it, in
    /// the rest frame turned so its Z is the joint axis, when the parts are at `poses`.
    pub fn error(&self, poses: &BTreeMap<Uuid, Isometry3<f64>>) -> Isometry3<f64> {
        let [first, second] = self.parts.map(|p| poses[&p]);
        let first = first * self.frames[0];
        let second = second * self.frames[1];
        let error = self.rest.inverse() * second.inverse() * first * self.facing.inverse();
        self.axis.inverse() * error * self.axis
    }

    /// Six residuals that vanish when the joint holds. Revolute joints leave
    /// the turn about the axis free, Slider joints the shift along it,
    /// Cylindrical joints both, Planar joints the turn about it and the shifts across it, Ball
    /// joints every turn.
    fn residuals(&self, poses: &BTreeMap<Uuid, Isometry3<f64>>, out: &mut Vec<f64>) {
        let error = self.error(poses);
        let t = error.translation.vector;
        let turn = error.rotation.scaled_axis();
        let tilt = error.rotation * Vector3::z() - Vector3::z();
        match self.kind {
            JointKind::Rigid => out.extend([t.x, t.y, t.z, turn.x, turn.y, turn.z]),
            JointKind::Revolute => out.extend([t.x, t.y, t.z, tilt.x, tilt.y, tilt.z]),
            JointKind::Slider => out.extend([t.x, t.y, 0.0, turn.x, turn.y, turn.z]),
            JointKind::Cylindrical => out.extend([t.x, t.y, 0.0, tilt.x, tilt.y, tilt.z]),
            JointKind::Planar => out.extend([0.0, 0.0, t.z, tilt.x, tilt.y, tilt.z]),
            JointKind::Ball => out.extend([t.x, t.y, t.z, 0.0, 0.0, 0.0]),
        }
    }

    /// Whether the joint holds at `poses`.
    #[must_use]
    pub fn holds(&self, poses: &BTreeMap<Uuid, Isometry3<f64>>) -> bool {
        let mut residuals = Vec::with_capacity(6);
        self.residuals(poses, &mut residuals);
        residuals.iter().all(|r| r.abs() < JOINT_TOLERANCE)
    }
}

fn residual_vector(
    joints: &[&JointConstraint],
    poses: &BTreeMap<Uuid, Isometry3<f64>>,
) -> DVector<f64> {
    let mut out = Vec::with_capacity(joints.len() * 6);
    for joint in joints {
        joint.residuals(poses, &mut out);
    }
    DVector::from_vec(out)
}

/// `pose` shifted by `delta[..3]` and turned by `delta[3..]` about `pivot`, a point in its frame.
fn nudged(pose: &Isometry3<f64>, pivot: &Point3<f64>, delta: &[f64]) -> Isometry3<f64> {
    let turn = UnitQuaternion::from_scaled_axis(Vector3::new(delta[3], delta[4], delta[5]));
    let pivot = pose * pivot;
    let shift = pivot.coords + Vector3::new(delta[0], delta[1], delta[2]) - turn * pivot.coords;
    Isometry3::from_parts(Translation3::from(shift), turn) * pose
}

fn jacobian(
    joints: &[&JointConstraint],
    poses: &mut BTreeMap<Uuid, Isometry3<f64>>,
    free: &[Uuid],
    pivots: &[Point3<f64>],
    base: &DVector<f64>,
) -> DMatrix<f64> {
    let mut jacobian = DMatrix::zeros(base.len(), free.len() * 6);
    for (index, part) in free.iter().enumerate() {
        let pose = poses[part];
        for axis in 0..6 {
            let mut delta = [0.0; 6];
            delta[axis] = STEP;
            poses.insert(*part, nudged(&pose, &pivots[index], &delta));
            let column = (residual_vector(joints, poses) - base) / STEP;
            jacobian.set_column(index * 6 + axis, &column);
        }
        poses.insert(*part, pose);
    }
    jacobian
}

/// The multiplications of one iteration: the Jacobian by differences, its product and the
/// factorization. At least 1.
const fn iteration_work(rows: u64, size: u64) -> u64 {
    let entries = rows.saturating_mul(size);
    let factor = size.saturating_mul(size).saturating_mul(size) / 3;
    entries
        .saturating_mul(RESIDUAL_WORK.saturating_add(size))
        .saturating_add(factor)
        .saturating_add(1)
}

/// Moves the `free` parts in `poses` until every joint holds, leaving the
/// closest placement found in `poses` when they can't.
pub fn solve(
    joints: &[&JointConstraint],
    poses: &mut BTreeMap<Uuid, Isometry3<f64>>,
    free: &[Uuid],
) -> Solved {
    let mut residuals = residual_vector(joints, poses);
    if free.is_empty() {
        return Solved::at(&residuals);
    }
    let pivots: Vec<Point3<f64>> = free
        .iter()
        .map(|part| {
            let (sum, count) = joints
                .iter()
                .flat_map(|j| j.parts.iter().zip(&j.frames))
                .filter(|(p, _)| *p == part)
                .fold((Vector3::zeros(), 0.0), |(sum, count), (_, frame)| {
                    (sum + frame.translation.vector, count + 1.0)
                });
            Point3::from(sum / count)
        })
        .collect();
    let size = free.len() * 6;
    let affordable = MAX_WORK / iteration_work(residuals.len() as u64, size as u64);
    if affordable < FEWEST_ITERATIONS && residuals.amax() >= TARGET {
        return Solved::TooLarge;
    }
    let mut jacobian = jacobian(joints, poses, free, &pivots, &residuals);
    let mut lambda = 1e-3;
    let mut checkpoint = f64::INFINITY;
    let mut rejected = false;
    for iteration in 0..MAX_ITERATIONS {
        if residuals.amax() < TARGET {
            break;
        }
        if iteration % STALL_WINDOW == 0 {
            if rejected && residuals.norm() > checkpoint * (1.0 - STALL_REDUCTION) {
                break;
            }
            checkpoint = residuals.norm();
            rejected = false;
        }
        if iteration as u64 == affordable {
            return Solved::TooLarge;
        }
        let gradient = jacobian.transpose() * &residuals;
        if gradient.amax() < TARGET * TARGET {
            break;
        }
        let damped = jacobian.transpose() * &jacobian + DMatrix::identity(size, size) * lambda;
        let Some(cholesky) = damped.cholesky() else {
            lambda *= 10.0;
            continue;
        };
        let step = cholesky.solve(&(-gradient));
        let saved: Vec<Isometry3<f64>> = free.iter().map(|p| poses[p]).collect();
        for (index, part) in free.iter().enumerate() {
            poses.insert(
                *part,
                nudged(
                    &saved[index],
                    &pivots[index],
                    &step.as_slice()[index * 6..][..6],
                ),
            );
        }
        let trial = residual_vector(joints, poses);
        if trial.norm() < residuals.norm() {
            residuals = trial;
            lambda = (lambda / 10.0).max(1e-12);
            jacobian = self::jacobian(joints, poses, free, &pivots, &residuals);
        } else {
            for (part, pose) in free.iter().zip(saved) {
                poses.insert(*part, pose);
            }
            rejected = true;
            lambda *= 10.0;
            if lambda > 1e10 {
                break;
            }
        }
    }
    Solved::at(&residuals)
}
