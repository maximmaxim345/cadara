use occara::shape::{OperationError, PlanarFace, Shape};
use wasm_bindgen_test::wasm_bindgen_test;

/// The faces of a tetrahedron around the corners of [`CORNERS`].
fn faces() -> Vec<PlanarFace> {
    let face = |around: [u32; 3], normal| PlanarFace {
        point: CORNERS[around[0] as usize].0,
        normal,
        loops: vec![around.to_vec()],
    };
    vec![
        face([0, 2, 1], [0.0, 0.0, -1.0]),
        face([0, 1, 3], [0.0, -1.0, 0.0]),
        face([0, 3, 2], [-1.0, 0.0, 0.0]),
        face([1, 2, 3], [1.0, 1.0, 1.0]),
    ]
}

const CORNERS: [([f64; 3], f64); 4] = [
    ([0.0, 0.0, 0.0], 1e-7),
    ([6.0, 0.0, 0.0], 1e-7),
    ([0.0, 6.0, 0.0], 1e-7),
    ([0.0, 0.0, 6.0], 1e-7),
];

#[wasm_bindgen_test(unsupported = test)]
fn flat_faces_around_shared_corners_make_a_solid() {
    wasm_libc::init();
    let solid = Shape::planar_solid(&CORNERS, &[faces()]).unwrap();
    assert!(solid.is_valid());
    assert!((solid.volume() - 36.0).abs() < 1e-9);
    assert_eq!(solid.edges().count(), 6);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_without_a_border_is_refused() {
    wasm_libc::init();
    for loops in [vec![], vec![vec![1, 2]]] {
        let mut faces = faces();
        faces[3].loops = loops;
        let solid = Shape::planar_solid(&CORNERS, &[faces]);
        assert!(matches!(solid, Err(OperationError::Invalid)));
    }
}
