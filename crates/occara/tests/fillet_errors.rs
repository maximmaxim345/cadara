use occara::{
    geom::{Direction, PlaneAxis, Point, Vector},
    shape::{AddableToWire, Edge, Shape, Wire},
};
use wasm_bindgen_test::*;

#[wasm_bindgen_test(unsupported = test)]
fn test_huge_fillet_returns_err_not_crash() {
    wasm_libc::init();
    let p1 = Point::new(0.0, 0.0, 0.0);
    let p2 = Point::new(1.0, 0.0, 0.0);
    let p3 = Point::new(1.0, 1.0, 0.0);
    let p4 = Point::new(0.0, 1.0, 0.0);
    let wire = Wire::new(&[
        &Edge::line(&p1, &p2).unwrap(),
        &Edge::line(&p2, &p3).unwrap(),
        &Edge::line(&p3, &p4).unwrap(),
        &Edge::line(&p4, &p1).unwrap(),
    ])
    .unwrap();
    let cube = wire
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 1.0))
        .unwrap();
    let edges: Vec<_> = cube.edges().collect();
    let mut builder = cube.fillet().unwrap();
    for e in &edges {
        builder.add(100.0, e).unwrap();
    }
    assert!(builder.build().is_err(), "expected Err, not a crash");
}

fn edge_at(shape: &Shape, x: f64, y: f64, z: f64) -> Edge {
    shape
        .edges()
        .find(|e| {
            let c = e.centroid().expect("block edges have a centroid");
            (c.x() - x).abs() < 1e-6 && (c.y() - y).abs() < 1e-6 && (c.z() - z).abs() < 1e-6
        })
        .expect("the block has an edge there")
}

/// A 29 x 18 x 11 block with its top back edge rounded by 7.
fn rounded_block(chamfer_front: bool) -> Shape {
    let p1 = Point::new(0.0, 0.0, 0.0);
    let p2 = Point::new(29.0, 0.0, 0.0);
    let p3 = Point::new(29.0, 18.0, 0.0);
    let p4 = Point::new(0.0, 18.0, 0.0);
    let wire = Wire::new(&[
        &Edge::line(&p1, &p2).unwrap(),
        &Edge::line(&p2, &p3).unwrap(),
        &Edge::line(&p3, &p4).unwrap(),
        &Edge::line(&p4, &p1).unwrap(),
    ])
    .unwrap();
    let mut block = wire
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 11.0))
        .unwrap();
    if chamfer_front {
        let mut chamfer = block.chamfer().unwrap();
        chamfer.add(3.0, &edge_at(&block, 0.0, 0.0, 5.5)).unwrap();
        chamfer.add(3.0, &edge_at(&block, 29.0, 0.0, 5.5)).unwrap();
        block = chamfer.build().unwrap();
    }
    let mut fillet = block.fillet().unwrap();
    fillet.add(7.0, &edge_at(&block, 14.5, 18.0, 11.0)).unwrap();
    fillet.build().unwrap()
}

fn fillet_side_arc(block: &Shape, radius: f64) -> bool {
    let arc = block
        .edges()
        .find(|e| e.circle_radius().is_some() && (e.centroid().unwrap().x() - 29.0).abs() < 1e-6)
        .expect("the rounded block has an arc on its side");
    let mut builder = block.fillet().unwrap();
    builder.add(radius, &arc).unwrap();
    builder.build().is_err()
}

// The plain and the chamfered block fail the twist repair on opposite sides of the fillet.
#[wasm_bindgen_test(unsupported = test)]
fn test_twisted_fillet_on_side_arc_returns_err_not_crash() {
    wasm_libc::init();
    assert!(fillet_side_arc(&rounded_block(false), 12.0));
}

#[wasm_bindgen_test(unsupported = test)]
fn test_twisted_fillet_on_chamfered_side_arc_returns_err_not_crash() {
    wasm_libc::init();
    assert!(fillet_side_arc(&rounded_block(true), 12.0));
}

#[wasm_bindgen_test(unsupported = test)]
fn test_only_the_edges_along_a_fillet_are_smooth() {
    wasm_libc::init();
    let block = rounded_block(false);
    let smooth = |x: f64, y: f64, z: f64| block.is_smooth_edge(&edge_at(&block, x, y, z));
    assert!(smooth(14.5, 18.0, 4.0));
    assert!(smooth(14.5, 11.0, 11.0));
    assert!(!smooth(14.5, 0.0, 11.0));
}

/// A shaft of radius 5 along Z and a block whose side at y = 0 meets the shaft along its seam.
fn block_beside_a_seam() -> Shape {
    let up = Direction::new(0.0, 0.0, 1.0).unwrap();
    let base = PlaneAxis::new(&Point::new(0.0, 0.0, 0.0), &up);
    let shaft = Shape::cylinder(&base, 5.0, 30.0).unwrap();
    let corners =
        [(0.0, 0.0), (8.0, 0.0), (8.0, 3.0), (0.0, 3.0)].map(|(x, y)| Point::new(x, y, 10.0));
    let side = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    let block = Wire::new(&[&side(0), &side(1), &side(2), &side(3)])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 4.0))
        .unwrap();
    shaft.fuse(&block).unwrap()
}

/// The arc where the top of the block meets the shaft.
fn arc_on_the_shaft(shape: &Shape) -> Edge {
    shape
        .edges()
        .find(|e| {
            let c = e.centroid().unwrap();
            e.circle_radius().is_some() && (c.z() - 14.0).abs() < 1e-6
        })
        .expect("the block meets the shaft in an arc")
}

// The kernel reads points it never found where the fillet ends along the seam, a segfault without its own checks.
#[wasm_bindgen_test(unsupported = test)]
fn test_fillet_ending_along_a_seam_returns_err_not_crash() {
    wasm_libc::init();
    let shape = block_beside_a_seam();
    let mut fillet = shape.fillet().unwrap();
    fillet.add(1.0, &arc_on_the_shaft(&shape)).unwrap();
    assert!(fillet.build().is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn test_chamfer_ending_along_a_seam_returns_err_not_crash() {
    wasm_libc::init();
    let shape = block_beside_a_seam();
    let mut chamfer = shape.chamfer().unwrap();
    chamfer.add(1.0, &arc_on_the_shaft(&shape)).unwrap();
    assert!(chamfer.build().is_err());
}

/// The solid `height` high over the polygon through `corners` on the XY plane.
fn prism(corners: &[(f64, f64)], height: f64) -> Shape {
    let points: Vec<Point> = corners
        .iter()
        .map(|&(x, y)| Point::new(x, y, 0.0))
        .collect();
    let sides: Vec<Edge> = (0..points.len())
        .map(|i| Edge::line(&points[i], &points[(i + 1) % points.len()]).unwrap())
        .collect();
    let sides: Vec<&dyn AddableToWire> = sides.iter().map(|e| e as _).collect();
    Wire::new(&sides)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, height))
        .unwrap()
}

/// A plate of 20 x 20 x 6 with `block` standing on it.
fn on_a_plate(block: &Shape) -> Shape {
    prism(&[(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)], 6.0)
        .fuse(block)
        .unwrap()
        .unify_same_domain()
        .shape()
        .unwrap()
}

// The corner where the boss touches the side has fewer faces than the kernel asks about.
#[wasm_bindgen_test(unsupported = test)]
fn test_fillet_and_chamfer_beside_a_touching_boss_never_crash() {
    wasm_libc::init();
    let up = Direction::new(0.0, 0.0, 1.0).unwrap();
    let base = PlaneAxis::new(&Point::new(15.0, 10.0, 0.0), &up);
    let shape = on_a_plate(&Shape::cylinder(&base, 5.0, 15.0).unwrap());
    let mut refused = 0;
    for edge in shape.edges() {
        let mut fillet = shape.fillet().unwrap();
        fillet.add(1.0, &edge).unwrap();
        refused += usize::from(fillet.build().is_err());
        let mut chamfer = shape.chamfer().unwrap();
        chamfer.add(1.0, &edge).unwrap();
        refused += usize::from(chamfer.build().is_err());
    }
    assert!(refused > 0, "the edges at the touching corner are refused");
}

/// A plate and on it a block 9 high whose sharp edge stands on the plate's corner.
fn block_at_a_corner() -> Shape {
    on_a_plate(&prism(&[(20.0, 20.0), (12.0, 16.0), (12.0, 12.0)], 15.0))
}

#[wasm_bindgen_test(unsupported = test)]
fn test_fillet_ending_on_one_face_of_a_corner_of_many_builds() {
    wasm_libc::init();
    let shape = block_at_a_corner();
    let mut fillet = shape.fillet().unwrap();
    fillet.add(1.0, &edge_at(&shape, 20.0, 20.0, 10.5)).unwrap();
    let rounded = fillet.build().unwrap();
    assert!(rounded.is_valid());
    let angle = std::f64::consts::FRAC_PI_4 - 0.5_f64.atan();
    let cut = 9.0 * (1.0 / (angle / 2.0).tan() - (std::f64::consts::PI - angle) / 2.0);
    assert!((shape.volume() - rounded.volume() - cut).abs() < 1e-3);
}

// The other edges of the block keep ending at the corner the fillet would cut off.
#[wasm_bindgen_test(unsupported = test)]
fn test_fillet_that_would_break_the_solid_at_a_corner_returns_err() {
    wasm_libc::init();
    let shape = block_at_a_corner();
    let mut fillet = shape.fillet().unwrap();
    fillet.add(1.0, &edge_at(&shape, 20.0, 20.0, 3.0)).unwrap();
    assert!(fillet.build().is_err());
}

// The solid is a half disc and a rectangle joined by flat strips, with a point below.
// The kernel extends the strips while it tries the fillet, and they belong to the solid.
#[wasm_bindgen_test(unsupported = test)]
fn test_failed_fillet_on_a_pointed_loft_leaves_the_solid_as_it_was() {
    wasm_libc::init();
    let shape = Shape::read_binary(include_bytes!("data/pointed-loft.bin")).unwrap();
    let before = shape.write_binary().unwrap();
    let mut fillet = shape.fillet().unwrap();
    fillet.add(1.0, &edge_at(&shape, 0.0, -5.0, -5.0)).unwrap();
    assert!(fillet.build().is_err());
    assert!(shape.write_binary().unwrap() == before);
}
