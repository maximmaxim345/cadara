//! Numbers the constraint equations are evaluated in.

use crate::math;
use std::ops::{Add, Div, Mul, Neg, Sub};

/// A number the equations of a sketch can be evaluated in.
pub trait Real:
    Copy
    + From<f64>
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + Neg<Output = Self>
{
    fn value(self) -> f64;
    #[must_use]
    fn sqrt(self) -> Self;
    #[must_use]
    fn hypot(self, y: Self) -> Self;
    /// The four quadrant arctangent of `self / x`.
    #[must_use]
    fn atan2(self, x: Self) -> Self;
    #[must_use]
    fn midpoint(self, other: Self) -> Self;
    /// `self` moved into `0..period` by whole periods.
    #[must_use]
    fn wrapped(self, period: f64) -> Self;

    #[must_use]
    fn abs(self) -> Self {
        if self.value().is_sign_negative() {
            -self
        } else {
            self
        }
    }

    /// The larger of `self` and `least`.
    #[must_use]
    fn at_least(self, least: f64) -> Self {
        if self.value() > least {
            self
        } else {
            least.into()
        }
    }
}

/// `a * b + c`, rounded like [`math::mul_add`].
#[inline]
pub fn mul_add<T: Real>(a: T, b: T, c: T) -> T {
    a * b + c
}

impl Real for f64 {
    fn value(self) -> f64 {
        self
    }

    fn sqrt(self) -> Self {
        self.sqrt()
    }

    fn hypot(self, y: Self) -> Self {
        math::hypot(self, y)
    }

    fn atan2(self, x: Self) -> Self {
        math::atan2(self, x)
    }

    fn midpoint(self, other: Self) -> Self {
        Self::midpoint(self, other)
    }

    fn wrapped(self, period: f64) -> Self {
        self.rem_euclid(period)
    }
}
