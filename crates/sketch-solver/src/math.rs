//! Floating point functions that give the same bits on every platform.
//!
//! The standard library takes `sin`, `atan2` and the like from the operating
//! system's math library, which differs between macOS, Linux, Windows and the
//! web in the last bits. Replaying a saved sketch change runs the solver and
//! the transforms placing pattern copies, so they take these from `libm`,
//! the same Rust code everywhere, pinned to one version since an update
//! changes how old changes replay. Operations IEEE 754 rounds exactly (`+`,
//! `*`, `/`, `sqrt`, `%`) need no wrapper. `f64::mul_add` stays off these
//! paths: on `x86_64` without the FMA feature it calls the platform's `fma`
//! (glibc, UCRT), so its bits rest on that being correctly rounded.

/// The four quadrant arctangent of `y / x`.
#[must_use]
#[inline]
pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}

/// The length of `(x, y)`, without overflow or underflow on the way.
#[must_use]
#[inline]
pub fn hypot(x: f64, y: f64) -> f64 {
    libm::hypot(x, y)
}

#[must_use]
#[inline]
pub fn sin(x: f64) -> f64 {
    libm::sin(x)
}

#[must_use]
#[inline]
pub fn cos(x: f64) -> f64 {
    libm::cos(x)
}

/// The sine and the cosine of `x`.
#[must_use]
#[inline]
pub fn sin_cos(x: f64) -> (f64, f64) {
    (libm::sin(x), libm::cos(x))
}

#[must_use]
#[inline]
pub fn acos(x: f64) -> f64 {
    libm::acos(x)
}

#[must_use]
#[inline]
pub fn sinh(x: f64) -> f64 {
    libm::sinh(x)
}

#[must_use]
#[inline]
pub fn asinh(x: f64) -> f64 {
    libm::asinh(x)
}

/// `a * b + c` rounded twice on every platform, since wasm has no fused instruction and its software fallback is slow.
#[must_use]
#[inline]
#[allow(clippy::suboptimal_flops)]
pub const fn mul_add(a: f64, b: f64, c: f64) -> f64 {
    a * b + c
}
