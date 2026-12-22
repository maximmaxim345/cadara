use modeling_module::flat_pattern::{BendAllowance, KFactor};
use serde_json::json;

/// A saved project holds no other numbers, so one of them would keep it from opening again.
#[test]
fn a_k_factor_is_a_share_of_the_thickness() {
    for share in [0.0, 0.33, 1.0] {
        let bend = BendAllowance::KFactor(KFactor::new(share).expect("it is a share"));
        let saved = serde_json::to_value(bend).expect("it serializes");
        assert_eq!(saved, json!({ "KFactor": share }));
        let read: BendAllowance = serde_json::from_value(saved).expect("it reads");
        assert_eq!(read, bend);
    }
    for share in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.01, 1.01] {
        assert_eq!(KFactor::new(share), None, "{share}");
    }
}
