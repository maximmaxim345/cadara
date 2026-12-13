use occara::{
    geom::{Direction, Point},
    shape::{Edge, MappedMesh, Shape, Wire},
};
use wasm_bindgen_test::*;

#[wasm_bindgen_test(unsupported = test)]
fn test_mesh_cylinder() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let mesh = Shape::cylinder(&plane, 1.0, 1.0).unwrap().mesh().unwrap();
    let vertices = mesh.vertices();
    let indices = mesh.indices();

    // Check mesh is not empty
    assert!(vertices.len() > 50, "Too few vertices");
    assert!(indices.len() > 50, "Too few indices");

    // Check indices are valid
    assert!(indices.iter().all(|&i| i < vertices.len()), "Invalid index");

    // Check vertices form a cylinder
    let (min_z, max_z) = vertices
        .iter()
        .map(|v| v.z())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), z| {
            (min.min(z), max.max(z))
        });

    assert!((max_z - min_z - 1.0).abs() < 1e-6, "Incorrect height");

    let max_radius = vertices
        .iter()
        .map(|v| (v.x().powi(2) + v.y().powi(2)).sqrt())
        .fold(0.0, f64::max);

    assert!((max_radius - 1.0).abs() < 1e-6, "Incorrect radius");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_triangulated_shape_counts_as_meshed_at_its_deflection_and_coarser() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let shape = Shape::cylinder(&plane, 1.0, 1.0).unwrap();
    assert!(!shape.triangulated(0.01));
    shape.triangulate(0.01).unwrap();
    assert!(shape.triangulated(0.01));
    assert!(shape.triangulated(0.1));
    assert!(!shape.triangulated(0.002));
}

#[wasm_bindgen_test(unsupported = test)]
fn another_mesher_pass_keeps_the_triangulation_of_a_cone() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let shape = Shape::cone(&plane, 2.0, 1.0, 1.0).unwrap();
    shape.triangulate(0.01).unwrap();
    let before = shape.mesh_mapped(0.01).unwrap();
    shape.mesh().unwrap();
    let after = shape.mesh_mapped(0.01).unwrap();
    assert_eq!(before.vertices(), after.vertices());
    assert_eq!(before.indices(), after.indices());
}

/// Half a turn of a circle of `radius` around an axis in its plane, both in the XZ plane.
fn half_turn(center: [f64; 2], radius: f64, axis: [[f64; 2]; 2]) -> Shape {
    let y = Direction::new(0.0, 1.0, 0.0).unwrap();
    let circle = Edge::circle(&Point::new(center[0], 0.0, center[1]), &y, radius).unwrap();
    let [[x0, z0], [x1, z1]] = axis;
    let axis = Point::new(x0, 0.0, z0).axis_with(&Direction::new(x1 - x0, 0.0, z1 - z0).unwrap());
    Wire::new(&[&circle])
        .unwrap()
        .face()
        .unwrap()
        .revolve_op(&axis, std::f64::consts::PI)
        .shape()
        .unwrap()
}

/// Two half turns of a coil spring whose fused ends leave face 2, a planar sliver of 1e-5 mm².
fn coil_turn() -> Shape {
    half_turn(
        [-1.766_379_682_521_801_4e-7, 4.799_999_713_897_705],
        1.050_001_201_837_858_4,
        [
            [-7.000_000_953_674_316, -1.087_999_820_709_228_5],
            [7.000_000_476_837_158, 0.895_333_528_518_676_8],
        ],
    )
    .fuse(&half_turn(
        [1.360_000_133_514_404_3, -4.800_000_190_734_863],
        1.049_999_713_897_705,
        [
            [-7.0, 1.280_666_828_155_517_6],
            [6.999_998_092_651_367, -0.702_666_521_072_387_7],
        ],
    ))
    .unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_sliver_one_mesher_pass_leaves_empty_stays_empty_and_is_not_meshed_again() {
    wasm_libc::init();
    let turn = coil_turn();
    turn.triangulate(0.01).unwrap();
    assert!(turn.triangulated(0.01));
    let counts = |mesh: &MappedMesh| -> Vec<usize> {
        mesh.face_spans().iter().map(|span| span.count).collect()
    };
    let first = counts(&turn.mesh_mapped(0.01).unwrap());
    assert_eq!(first.len(), 5);
    assert_eq!(first[2], 0, "the sliver gets no triangles");
    assert!(
        first.iter().enumerate().all(|(i, &n)| i == 2 || n > 0),
        "every other face is meshed: {first:?}"
    );
    assert_eq!(counts(&turn.mesh_mapped(0.01).unwrap()), first);
    assert!(
        !turn.triangulated(0.002),
        "the sliver is larger than 0.002 squared"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shape_never_meshed_is_not_triangulated_even_when_its_faces_are_slivers() {
    wasm_libc::init();
    let sliver = coil_turn().faces().nth(2).unwrap();
    assert!(!Shape::from_face(&sliver).triangulated(0.01));
}
