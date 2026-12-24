//! Numbers the constraint equations are evaluated in: plain ones for a solve, and ones carrying their derivative to judge what repeats.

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

    /// What `f` gives, which reads each number as a plain one through the function it is handed. For what can only be worked out in plain numbers.
    #[must_use]
    fn lifted<const N: usize>(f: impl Fn(&dyn Fn(Self) -> f64) -> [f64; N]) -> [Self; N];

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

    fn lifted<const N: usize>(f: impl Fn(&dyn Fn(Self) -> Self) -> [Self; N]) -> [Self; N] {
        f(&|number| number)
    }
}

/// A value with its derivative by one variable, as exact as the value itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Dual {
    value: f64,
    pub(crate) slope: f64,
}

impl Dual {
    /// The variable the derivatives are by, at `value`.
    pub(crate) const fn variable(value: f64) -> Self {
        Self { value, slope: 1.0 }
    }
}

impl From<f64> for Dual {
    fn from(value: f64) -> Self {
        Self { value, slope: 0.0 }
    }
}

impl Add for Dual {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            value: self.value + other.value,
            slope: self.slope + other.slope,
        }
    }
}

impl Sub for Dual {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self {
            value: self.value - other.value,
            slope: self.slope - other.slope,
        }
    }
}

impl Mul for Dual {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        Self {
            value: self.value * other.value,
            slope: math::mul_add(self.slope, other.value, self.value * other.slope),
        }
    }
}

impl Div for Dual {
    type Output = Self;

    fn div(self, other: Self) -> Self {
        let value = self.value / other.value;
        Self {
            value,
            slope: math::mul_add(-value, other.slope, self.slope) / other.value,
        }
    }
}

impl Neg for Dual {
    type Output = Self;

    fn neg(self) -> Self {
        Self {
            value: -self.value,
            slope: -self.slope,
        }
    }
}

/// `slope` over `by`, 0 where `by` is, the middle of the slopes to either side of a kink.
fn over(slope: f64, by: f64) -> f64 {
    if by == 0.0 {
        0.0
    } else {
        slope / by
    }
}

impl Real for Dual {
    fn value(self) -> f64 {
        self.value
    }

    fn sqrt(self) -> Self {
        let value = self.value.sqrt();
        Self {
            value,
            slope: over(self.slope, 2.0 * value),
        }
    }

    fn hypot(self, y: Self) -> Self {
        let value = math::hypot(self.value, y.value);
        Self {
            value,
            slope: math::mul_add(
                over(self.value, value),
                self.slope,
                over(y.value, value) * y.slope,
            ),
        }
    }

    fn atan2(self, x: Self) -> Self {
        let length = math::hypot(self.value, x.value);
        Self {
            value: math::atan2(self.value, x.value),
            slope: over(
                math::mul_add(
                    over(x.value, length),
                    self.slope,
                    -over(self.value, length) * x.slope,
                ),
                length,
            ),
        }
    }

    fn midpoint(self, other: Self) -> Self {
        Self {
            value: f64::midpoint(self.value, other.value),
            slope: f64::midpoint(self.slope, other.slope),
        }
    }

    fn wrapped(self, period: f64) -> Self {
        Self {
            value: self.value.rem_euclid(period),
            slope: self.slope,
        }
    }

    /// The slopes are difference quotients, over a step that keeps their rounding below what a rank is judged by.
    fn lifted<const N: usize>(f: impl Fn(&dyn Fn(Self) -> f64) -> [f64; N]) -> [Self; N] {
        const STEP: f64 = 1e-6;
        let at = |step: f64| f(&|number| math::mul_add(number.slope, step, number.value));
        let (values, plus, minus) = (at(0.0), at(STEP), at(-STEP));
        std::array::from_fn(|i| Self {
            value: values[i],
            slope: (plus[i] - minus[i]) / (2.0 * STEP),
        })
    }
}
