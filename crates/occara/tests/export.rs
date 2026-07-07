#![cfg(not(target_arch = "wasm32"))]

use occara::geom::{Point, Vector};
use occara::shape::{Edge, Wire};

#[test]
fn unit_box_exports_as_step() {
    let p1 = Point::new(0.0, 0.0, 0.0);
    let p2 = Point::new(1.0, 0.0, 0.0);
    let p3 = Point::new(1.0, 1.0, 0.0);
    let p4 = Point::new(0.0, 1.0, 0.0);
    let solid = Wire::new(&[
        &Edge::line(&p1, &p2),
        &Edge::line(&p2, &p3),
        &Edge::line(&p3, &p4),
        &Edge::line(&p4, &p1),
    ])
    .unwrap()
    .face()
    .unwrap()
    .extrude(&Vector::new(0.0, 0.0, 1.0));

    let dir = std::env::temp_dir().join("occara_step_export_test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("box.step");
    solid.write_step(path.to_str().unwrap()).unwrap();

    let contents = std::fs::read(&path).unwrap();
    assert!(contents.len() > 1024, "file size: {}", contents.len());
    assert!(contents.starts_with(b"ISO-10303-21"));
    std::fs::remove_dir_all(&dir).ok();
}
