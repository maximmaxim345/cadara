mod common;

use common::coil_turn;
use occara::{
    geom::{Direction, Point, Transformation},
    shape::{MappedMesh, Shape},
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
fn a_turned_tube_has_smooth_outward_normals_on_both_walls_and_sharp_rims() {
    wasm_libc::init();
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let tube = Shape::cylinder(&axis, 2.0, 3.0)
        .unwrap()
        .subtract(&Shape::cylinder(&axis, 1.0, 3.0).unwrap())
        .unwrap();
    let plain = tube.mesh_mapped(0.01).unwrap();
    assert!(plain.normals().is_empty());
    let turn = Transformation::rotation(
        &Point::origin().axis_with(&Direction::y()),
        std::f64::consts::FRAC_PI_2,
    );
    let turned = tube.moved_op(&turn).shape().unwrap();
    let mesh = turned.mesh_mapped_with_normals(0.01).unwrap();
    assert_eq!(mesh.indices(), plain.indices());
    assert_eq!(mesh.vertices().len(), mesh.normals().len());
    assert_eq!(mesh.face_spans().len(), 4);
    for span in mesh.face_spans() {
        let face = &mesh.indices()[span.start..span.start + span.count];
        let start = mesh.vertices()[face[0]][0];
        let rim = face
            .iter()
            .all(|&i| (mesh.vertices()[i][0] - start).abs() < 1e-6);
        for &i in face {
            let [x, y, z] = mesh.vertices()[i];
            let radius = y.hypot(z);
            let expected = if rim {
                [(x - 1.5).signum(), 0.0, 0.0]
            } else {
                let wall = (radius - 1.5).signum();
                [0.0, wall * y / radius, wall * z / radius]
            };
            for (actual, wanted) in mesh.normals()[i].into_iter().zip(expected) {
                assert!(
                    (f64::from(actual) - wanted).abs() < 1e-6,
                    "{actual} vs {wanted}"
                );
            }
        }
    }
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
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_the_mesher_left_out_stays_empty_through_later_mesher_runs() {
    wasm_libc::init();
    let turn = coil_turn();
    turn.triangulate(0.01).unwrap();
    turn.mesh().unwrap();
    let spans = turn.mesh_mapped(0.01).unwrap().face_spans();
    assert_eq!(spans[2].count, 0, "the sliver is not meshed again");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_a_plain_mesh_left_out_is_not_meshed_again() {
    wasm_libc::init();
    let turn = coil_turn();
    turn.mesh().unwrap();
    turn.mesh().unwrap();
    let spans = turn.mesh_mapped(0.01).unwrap().face_spans();
    assert_eq!(spans[2].count, 0, "the sliver is not meshed again");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shape_never_meshed_is_not_triangulated_even_when_its_faces_are_slivers() {
    wasm_libc::init();
    let sliver = coil_turn().faces().nth(2).unwrap();
    assert!(!Shape::from_face(&sliver).triangulated(0.01));
}

/// A cylinder of `radius` with a fillet of a tenth of it around its top.
fn rounded(radius: f64) -> Shape {
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let cylinder = Shape::cylinder(&axis, radius, radius).unwrap();
    let mut fillet = cylinder.fillet().unwrap();
    let top = cylinder
        .edges()
        .find(|edge| !edge.is_line() && edge.endpoints().is_some_and(|(p, _)| p.point().z() > 0.0))
        .unwrap();
    fillet.add(radius / 10.0, &top).unwrap();
    fillet.build().unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn the_exact_box_ignores_the_triangles_a_shape_holds() {
    wasm_libc::init();
    let shape = rounded(1000.0);
    let before = shape.exact_box().unwrap();
    let measured = shape.bounding_box().unwrap();
    shape.triangulate(1.0).unwrap();
    assert_eq!(shape.exact_box().unwrap(), before);
    let corners = |(min, max): ([f64; 3], [f64; 3])| min.into_iter().chain(max);
    for (exact, whole) in corners(before).zip(corners(measured)) {
        assert!((exact - whole).abs() < 1e-6, "{exact} vs {whole}");
    }
}
#[wasm_bindgen_test(unsupported = test)]
fn points_between_those_of_an_edge_lie_on_its_curve() {
    wasm_libc::init();
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let rod = Shape::cylinder(&axis, 10.0, 5.0).unwrap();
    let rims = |rod: &Shape| -> Vec<Vec<[f64; 3]>> {
        rod.faces()
            .flat_map(|face| {
                face.edges()
                    .filter(|edge| edge.circle_radius().is_some())
                    .map(|edge| face.edge_curve_points(&edge, 4))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    assert!(rims(&rod).iter().all(Vec::is_empty), "nothing is meshed");
    rod.triangulate(0.1).unwrap();
    let rims = rims(&rod);
    assert_eq!(rims.len(), 4, "each rim bounds two faces");
    for rim in rims {
        assert!(rim.len() > 4 * 10 && rim.len() % 4 == 1);
        for [x, y, _] in rim {
            assert!((x.hypot(y) - 10.0).abs() < 1e-9);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_counts_the_triangles_of_its_kept_triangulation() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let shape = Shape::cylinder(&plane, 1.0, 1.0).unwrap();
    let triangles = || shape.faces().map(|f| f.triangle_count()).sum::<usize>();
    assert_eq!(triangles(), 0);
    shape.triangulate(0.01).unwrap();
    let mesh = shape.mesh_mapped(0.01).unwrap();
    assert_eq!(triangles(), mesh.indices().len() / 3);
}

#[wasm_bindgen_test(unsupported = test)]
fn the_triangles_of_seams_and_tips_end_at_the_edges() {
    wasm_libc::init();
    let plane = Point::origin().plane_axis_with(&Direction::z());
    let cylinder = Shape::cylinder(&plane, 5.0, 10.0).unwrap();
    let hollow = Shape::cylinder(&plane, 3.0, 10.0).unwrap();
    let solids = [
        cylinder.subtract(&hollow).unwrap(),
        cylinder,
        Shape::cone(&plane, 5.0, 0.0, 10.0).unwrap(),
        rounded(1.0),
    ];
    for solid in solids {
        for deflection in [0.5, 0.1, 0.01] {
            assert!(solid.meshes_to_edges(deflection));
        }
        assert!(!solid.triangulated(0.5));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_sliver_without_triangles_leaves_a_gap_the_kernel_does_not_see() {
    wasm_libc::init();
    let coil = coil_turn();
    assert!(coil.is_valid() && coil.is_closed_solid());
    assert!(!coil.meshes_to_edges(0.1) && !coil.meshes_to_edges(0.01));
}
