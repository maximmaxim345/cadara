//! The only test of its binary, so its read is the first STEP read of the process.

use wasm_bindgen_test::*;

#[wasm_bindgen_test(unsupported = test)]
fn assembly_solids_are_placed_and_named_by_part() {
    wasm_libc::init();
    let model = occara::step::read(include_bytes!("data/bracket.step")).unwrap();
    let names: Vec<Option<&str>> = model.solids.iter().map(|s| s.name.as_deref()).collect();
    assert_eq!(names, [Some("Plate"), Some("Pin"), Some("Pin")]);
    let pin_x: Vec<f64> = model.solids[1..]
        .iter()
        .map(|s| s.shape.bounding_box().unwrap().0[0])
        .collect();
    assert!(
        (pin_x[0] - 5.0).abs() < 1e-6 && (pin_x[1] - 29.0).abs() < 1e-6,
        "{pin_x:?}"
    );
}
