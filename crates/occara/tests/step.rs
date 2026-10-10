use wasm_bindgen_test::*;

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn written_solids_read_back_in_place() {
    use occara::geom::{Direction, Point};
    use occara::shape::{Compound, Shape};

    let near = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let far = Point::new(10.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let compound = Compound::builder()
        .add(&Shape::cylinder(&near, 1.0, 2.0))
        .add(&Shape::cylinder(&far, 2.0, 1.0))
        .build();
    let dir = std::env::temp_dir().join(format!("occara_step_read_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("two.step");
    compound.write_step(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_dir_all(&dir).ok();

    let model = occara::step::read(&bytes).unwrap();
    assert_eq!(model.solids.len(), 2);
    assert_eq!(model.skipped, 0);
    assert!(model.solids.iter().all(|s| s.name.is_none()));
    let mut solids: Vec<(f64, f64)> = model
        .solids
        .iter()
        .map(|s| (s.shape.bounding_box().unwrap().0[0], s.shape.mass()))
        .collect();
    solids.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!((solids[0].0 + 1.0).abs() < 1e-6, "{solids:?}");
    assert!((solids[0].1 - 2.0 * std::f64::consts::PI).abs() < 1e-6);
    assert!((solids[1].0 - 8.0).abs() < 1e-6, "{solids:?}");
}

#[wasm_bindgen_test(unsupported = test)]
fn garbage_is_not_read() {
    wasm_libc::init();
    assert!(occara::step::read(b"not a step file").is_err());
    assert!(occara::step::read(b"").is_err());
}
