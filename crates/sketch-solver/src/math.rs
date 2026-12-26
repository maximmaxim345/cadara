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
///
/// The steps of `libm::hypot` (MIT, from musl) and its bits, with the standard library's square root.
/// On wasm, `libm` computes the root in software, which makes it 15 times as slow.
#[must_use]
#[inline]
pub fn hypot(x: f64, y: f64) -> f64 {
    const HUGE: f64 = f64::from_bits(0x6bb0_0000_0000_0000); // 2^700
    const TINY: f64 = f64::from_bits(0x1430_0000_0000_0000); // 2^-700

    let (x, y) = (x.abs().to_bits(), y.abs().to_bits());
    let (long, short) = (x.max(y), x.min(y));
    let (long_exponent, short_exponent) = (long >> 52, short >> 52);
    let (x, y) = (f64::from_bits(long), f64::from_bits(short));
    if short_exponent == 0x7ff {
        return y;
    }
    if long_exponent == 0x7ff || short == 0 {
        return x;
    }
    if long_exponent - short_exponent > 64 {
        return x + y;
    }
    let (x, y, scale) = if long_exponent > 0x3ff + 510 {
        (x * TINY, y * TINY, HUGE)
    } else if short_exponent < 0x3ff - 450 {
        (x * HUGE, y * HUGE, TINY)
    } else {
        (x, y, 1.0)
    };
    let ((x, x_rest), (y, y_rest)) = (square(x), square(y));
    scale * (y_rest + x_rest + y + x).sqrt()
}

/// `x * x` as its rounded value and what the rounding left out.
#[inline]
#[allow(clippy::suboptimal_flops)]
fn square(x: f64) -> (f64, f64) {
    let split = x * 134_217_729.0; // 2^27 + 1
    let high = x - split + split;
    let low = x - high;
    let rounded = x * x;
    (
        rounded,
        high * high - rounded + 2.0 * high * low + low * low,
    )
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
