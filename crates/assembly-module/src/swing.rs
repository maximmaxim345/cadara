//! How a Ball joint turns its part: how far the part's axis tilts off the joint axis, which way
//! it tilts, and the part's turn about its own axis.
//!
//! The same input bits give the same output bits on every platform: it uses only operations
//! IEEE 754 rounds exactly and the functions of [`sketch_solver::math`].

#![allow(
    clippy::suboptimal_flops,
    reason = "`mul_add` rounds once or twice depending on the platform"
)]

use nalgebra::{Quaternion, UnitQuaternion, Vector3};
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::f64::consts::PI;

/// The most degrees a part tilts, which points its axis against the joint axis.
pub const MOST_TILT: f64 = 180.0;
/// The part of a quaternion below which its direction is only rounding.
const POLE: f64 = 1e-9;
/// How many steps half a turn, the longest roll, takes with a most tilt. They don't grow with the
/// roll, so a longer one starts out like a shorter one.
const ROLL_STEPS: u8 = 180;
/// How many degrees beyond the most tilt a roll no longer turns the part about its own axis. Up to
/// there it does so less and less, since at once a drag along the most tilt would jump.
const HOLDS_ANGLE: f64 = 5.0;

/// The tilt of a Ball joint, in degrees.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Swing {
    /// How far the part's axis leaves the joint axis, from 0 to [`MOST_TILT`].
    pub tilt_deg: f64,
    /// Where it leans to, about the joint axis.
    pub direction_deg: f64,
}

impl Swing {
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde passes a reference"
    )]
    pub(crate) fn is_upright(&self) -> bool {
        *self == Self::default()
    }

    /// The tilt in the frame whose Z is the joint axis.
    #[must_use]
    pub fn rotation(self) -> UnitQuaternion<f64> {
        BallTurn {
            swing: self,
            angle_deg: 0.0,
        }
        .rotation()
    }
}

/// The three numbers of a Ball joint.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BallTurn {
    pub swing: Swing,
    /// The turn about the part's own axis, which comes before the tilt.
    pub angle_deg: f64,
}

/// `value` moved by whole `period`s next to `last`.
pub(crate) fn nearest(value: f64, last: f64, period: f64) -> f64 {
    value + ((last - value) / period).round() * period
}

/// How far `rotation` tilts Z.
fn tilt_deg(rotation: &UnitQuaternion<f64>) -> f64 {
    let q = rotation.quaternion();
    2.0 * math::atan2(math::hypot(q.i, q.j), math::hypot(q.w, q.k)).to_degrees()
}

impl BallTurn {
    /// The turn in the frame whose Z is the joint axis: about it by the angle, then about the
    /// line across it that leans it in the direction.
    #[must_use]
    pub fn rotation(&self) -> UnitQuaternion<f64> {
        let (tilt, upright) = math::sin_cos(self.swing.tilt_deg.to_radians() / 2.0);
        let (aside, ahead) = math::sin_cos(self.swing.direction_deg.to_radians());
        let (sin, cos) = math::sin_cos(self.angle_deg.to_radians() / 2.0);
        let (x, y) = (-aside * tilt, ahead * tilt);
        UnitQuaternion::new_unchecked(Quaternion::new(
            upright * cos,
            x * cos + y * sin,
            y * cos - x * sin,
            upright * sin,
        ))
    }

    /// The numbers of `rotation` nearest to `last`, whose direction stays where there is no tilt
    /// and whose angle stays where the part is upside down.
    #[must_use]
    pub fn near(rotation: &UnitQuaternion<f64>, last: &Self) -> Self {
        let q = rotation.quaternion();
        let (tilt, upright) = (math::hypot(q.i, q.j), math::hypot(q.w, q.k));
        let last_direction = last.swing.direction_deg;
        let half = if upright > POLE {
            math::atan2(q.k, q.w)
        } else {
            last.angle_deg.to_radians() / 2.0
        };
        let (sin, cos) = math::sin_cos(half);
        let (x, y) = (q.i * cos - q.j * sin, q.j * cos + q.i * sin);
        let direction = math::atan2(-x, y).to_degrees();
        let (angle_deg, direction_deg) = if upright <= POLE {
            // Upside down, leaning the one way and the other is the same.
            (last.angle_deg, nearest(direction, last_direction, 180.0))
        } else if tilt <= POLE {
            (
                nearest((2.0 * half).to_degrees(), last.angle_deg, 360.0),
                last_direction,
            )
        } else {
            (
                nearest((2.0 * half).to_degrees(), last.angle_deg, 360.0),
                nearest(direction, last_direction, 360.0),
            )
        };
        Self {
            swing: Swing {
                tilt_deg: 2.0 * math::atan2(tilt, upright).to_degrees(),
                direction_deg,
            },
            angle_deg,
        }
    }

    /// The numbers after the turn `by` in the frame whose Z is the joint axis, the nearest to these.
    ///
    /// Where the roll would tilt the part beyond `most_tilt_deg` the part stays at that tilt and
    /// keeps its angle, while it leans on toward where the roll goes.
    #[must_use]
    pub fn rolled(&self, by: &UnitQuaternion<f64>, most_tilt_deg: f64) -> Self {
        let q = by.quaternion();
        let q = if q.w < 0.0 { -*q } else { *q };
        let length = math::hypot(math::hypot(q.i, q.j), q.k);
        if length <= f64::EPSILON {
            return *self;
        }
        let start = self.rotation();
        if most_tilt_deg >= MOST_TILT {
            return Self::near(&(by * start), self);
        }
        let axis = Vector3::new(q.i, q.j, q.k) / length;
        let turn = |angle: f64| {
            let (sin, cos) = math::sin_cos(angle / 2.0);
            let part = Quaternion::new(cos, axis.x * sin, axis.y * sin, axis.z * sin);
            UnitQuaternion::new_unchecked(part)
        };
        let whole = 2.0 * math::atan2(length, q.w);
        let mut last = *self;
        let at = |step: u8| (PI * f64::from(step) / f64::from(ROLL_STEPS)).min(whole);
        for step in 1..=ROLL_STEPS {
            let (from, to) = (at(step - 1), at(step));
            if from >= whole {
                break;
            }
            let mut next = Self::near(&(turn(to - from) * last.rotation()), &last);
            if next.swing.tilt_deg > most_tilt_deg {
                next.swing.tilt_deg = most_tilt_deg;
                let beyond = tilt_deg(&(turn(to) * start)) - most_tilt_deg;
                let turns = (1.0 - beyond / HOLDS_ANGLE).clamp(0.0, 1.0);
                next.angle_deg = last.angle_deg + (next.angle_deg - last.angle_deg) * turns;
            }
            last = next;
        }
        last.angle_deg = nearest(last.angle_deg, self.angle_deg, 360.0);
        last.swing.direction_deg =
            nearest(last.swing.direction_deg, self.swing.direction_deg, 360.0);
        last
    }
}
