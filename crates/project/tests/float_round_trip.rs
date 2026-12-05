//! Numbers written in the saved format read back bit for bit.

use project::format::{decode, encode};

fn hard_f64() -> Vec<f64> {
    let mut values = vec![
        0.0,
        -0.0,
        0.1 + 0.2,
        1.0 / 3.0,
        std::f64::consts::PI,
        f64::EPSILON,
        f64::MIN_POSITIVE,
        f64::from_bits(1),
        -f64::from_bits(0x000f_ffff_ffff_ffff),
        f64::MAX,
        f64::MIN,
        2.0_f64.powi(53) + 2.0,
        26.3,
        9_007_199_254_740_993.0,
    ];
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    values.extend((0..20_000).map(|_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let value = f64::from_bits(state);
        if value.is_finite() {
            value
        } else {
            f64::from_bits(state >> 2)
        }
    }));
    values.extend((1..2_000).map(|i| f64::from(i) * 0.1));
    values
}

fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned>(values: &T) -> T {
    let json = serde_json::to_vec(values).expect("finite numbers serialize");
    serde_json::from_slice(&decode(&encode(&json)).expect("the body decodes"))
        .expect("the numbers read back")
}

#[test]
fn f64_values_read_back_bit_for_bit() {
    let values = hard_f64();
    let read = round_trip(&values);
    let off: Vec<String> = values
        .iter()
        .zip(&read)
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .map(|(a, b)| format!("{a:e} read as {b:e}"))
        .collect();
    assert!(
        off.is_empty(),
        "{} changed: {:?}",
        off.len(),
        &off[..off.len().min(10)]
    );
}

#[test]
fn f32_values_read_back_bit_for_bit() {
    #[expect(clippy::cast_possible_truncation)]
    let values: Vec<f32> = hard_f64()
        .iter()
        .map(|v| *v as f32)
        .filter(|v| v.is_finite())
        .chain([-0.0, f32::from_bits(1), f32::MIN_POSITIVE, 0.1 + 0.2])
        .collect();
    let read = round_trip(&values);
    let off: Vec<String> = values
        .iter()
        .zip(&read)
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .map(|(a, b)| format!("{a:e} read as {b:e}"))
        .collect();
    assert!(
        off.is_empty(),
        "{} changed: {:?}",
        off.len(),
        &off[..off.len().min(10)]
    );
}
