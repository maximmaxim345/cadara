//! `math::hypot` gives the bits of `libm::hypot`, the same natively and on the web.

use sketch_solver::math::hypot;
use wasm_bindgen_test::wasm_bindgen_test;

const fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

/// The bits of a result, one value for every NaN.
const fn bits(value: f64) -> u64 {
    if value.is_nan() {
        u64::MAX
    } else {
        value.to_bits()
    }
}

/// Checks a pair and mixes its result into `hash`.
fn check(hash: &mut u64, x: f64, y: f64) {
    let found = bits(hypot(x, y));
    assert_eq!(found, bits(libm::hypot(x, y)), "hypot({x:e}, {y:e})");
    *hash = (hash.rotate_left(5) ^ found).wrapping_mul(0x517c_c1b7_2722_0a95);
}

#[wasm_bindgen_test(unsupported = test)]
fn the_length_of_any_two_numbers_has_the_same_bits_everywhere() {
    let (mut hash, mut state) = (0, 0x9E37_79B9_7F4A_7C15);

    let special = [
        0.0,
        f64::from_bits(1),
        f64::MIN_POSITIVE.next_down(),
        f64::MIN_POSITIVE,
        1.0_f64.next_down(),
        1.0,
        3.0,
        4.0,
        f64::MAX.sqrt(),
        f64::MAX,
        f64::INFINITY,
        f64::NAN,
    ];
    for x in special {
        for y in special {
            for (x, y) in [(x, y), (-x, y), (x, -y), (-x, -y)] {
                check(&mut hash, x, y);
            }
        }
    }

    // Every exponent, subnormal and huge ones too, with one up to 70 below or above it.
    for exponent in 0..0x7ff_u64 {
        for apart in 0..=70 {
            let mut number =
                |exponent: u64| f64::from_bits((exponent << 52) | (next(&mut state) >> 12));
            let (x, y) = (number(exponent), number((exponent + apart).min(0x7fe)));
            check(&mut hash, x, y);
            check(&mut hash, y, x);
        }
    }

    // Any bit patterns, and lengths of a sketch in millimeters.
    #[allow(clippy::cast_precision_loss)]
    for _ in 0..200_000 {
        let (x, y) = (next(&mut state), next(&mut state));
        check(&mut hash, f64::from_bits(x), f64::from_bits(y));
        let length = |bits: u64| (bits >> 11) as f64 / (1_u64 << 53) as f64 * 400.0 - 200.0;
        check(&mut hash, length(x), length(y));
    }

    assert_eq!(
        hash, 0x7806_1e4d_7401_cc1b,
        "other bits than those recorded natively"
    );
}
