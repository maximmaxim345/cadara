//! The kernel takes the walls of a shell in the same order wherever the solid lies in memory.

use occara::geom::{Point, Transformation, Vector};
use occara::shape::{AddableToWire, Compound, Edge, Face, Shape, ShapeHistory, ShellBuilder, Wire};
use wasm_bindgen_test::*;

/// The prism of `height` over `corners` at `z`. Its two ends are one shape at two places.
fn prism(corners: &[(f64, f64)], z: f64, height: f64) -> Shape {
    let points: Vec<Point> = corners.iter().map(|(x, y)| Point::new(*x, *y, z)).collect();
    let edges: Vec<Edge> = (0..points.len())
        .map(|i| Edge::line(&points[i], &points[(i + 1) % points.len()]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    let outline = Wire::new(&edges).unwrap().face().unwrap();
    outline.extrude(&Vector::new(0.0, 0.0, height)).unwrap()
}

fn square(size: f64, z: f64, height: f64) -> Shape {
    let corners = [(0.0, 0.0), (size, 0.0), (size, size), (0.0, size)];
    prism(&corners, z, height)
}

/// A plate with nine pegs, which are one shape at nine places.
fn pegs() -> Shape {
    let peg = square(1.5, 5.0, 2.0);
    let mut pegs = Compound::builder();
    for i in 0..9 {
        let by = Vector::new(
            3.0f64.mul_add(f64::from(i % 3), 2.0),
            3.0f64.mul_add(f64::from(i / 3), 2.0),
            0.0,
        );
        let moved = peg.moved_op(&Transformation::translation(&by));
        pegs.add(&moved.shape().unwrap());
    }
    square(11.0, 0.0, 5.0).fuse(&pegs.build()).unwrap()
}

/// A shell around `solid`, open at the side at y = 0.
fn shell(solid: &Shape, offset: f64) -> ShellBuilder {
    let side = |face: &Face| face.centroid().is_some_and(|c| c.y().abs() < 1e-9);
    let open = solid.faces().find(side).expect("a side at y = 0");
    let mut shell = solid.shell();
    shell.faces_to_remove(&[&open]).offset(offset);
    shell
}

/// The middle of every face of `shape` in its order.
fn middles(shape: &Shape) -> Vec<String> {
    let told = |face: Face| {
        let middle = face.centroid().unwrap();
        // Rounding may put a middle on either side of 0.
        let [x, y, z] = [middle.x(), middle.y(), middle.z()].map(|v| (v * 1e6).round() + 0.0);
        format!("{x} {y} {z}")
    };
    shape.faces().map(told).collect()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_solid_that_holds_one_shape_at_several_places_hollows_the_same_way_every_time() {
    wasm_libc::init();
    let block = || square(20.0, 0.0, 12.0);
    for (make, offset) in [(&block as &dyn Fn() -> Shape, 0.3), (&pegs, -0.3)] {
        // All are kept, so that each lies elsewhere in memory.
        let solids: Vec<Shape> = (0..8).map(|_| make()).collect();
        let hollows = solids.iter().map(|solid| shell(solid, offset).build());
        let hollows: Vec<Shape> = hollows.map(Result::unwrap).collect();
        let first = middles(&hollows[0]);
        assert!(hollows.iter().all(|hollow| middles(hollow) == first));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shell_builds_without_addresses_for_its_order() {
    wasm_libc::init();
    let solid = pegs();
    let built = |most_probes: Option<usize>| {
        let mut shell = shell(&solid, -0.3);
        if let Some(most_probes) = most_probes {
            shell.most_probes(most_probes);
        }
        let hollow = shell.build().unwrap();
        assert!(hollow.is_valid());
        let mut faces = middles(&hollow);
        faces.sort();
        let of_faces = solid.faces().map(|face| {
            let face = Shape::from_face(&face);
            (shell.modified(&face).len(), shell.generated(&face).len())
        });
        (faces, of_faces.collect::<Vec<_>>())
    };
    let usual = built(None);
    for most_probes in [0, 50] {
        assert_eq!(built(Some(most_probes)), usual);
    }
}
