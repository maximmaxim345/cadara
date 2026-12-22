use occara::{
    geom::Point,
    pipe_shell::PipeShell,
    shape::{Edge, Loft, LoftSection, Shape, ShapeHistory, Vertex, Wire},
};
use std::f64::consts::PI;
use wasm_bindgen_test::*;

fn square(half: f64, z: f64) -> Wire {
    polygon(
        [(-half, -half), (half, -half), (half, half), (-half, half)],
        z,
    )
}

fn polygon(corners: [(f64, f64); 4], z: f64) -> Wire {
    let corners = corners.map(|(x, y)| Point::new(x, y, z));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    Wire::new(&edges.iter().map(|e| e as _).collect::<Vec<_>>()).unwrap()
}

fn tip(z: f64) -> Vertex {
    Vertex::from_point(&Point::new(0.0, 0.0, z))
}

/// The faces grown from each edge of `outline`, each once.
fn assert_one_face_per_edge(solid: &Shape, outline: &Wire, history: &dyn Fn(&Shape) -> Vec<Shape>) {
    let grown: Vec<Shape> = Shape::from_wire(outline)
        .edges()
        .flat_map(|edge| history(&Shape::from_edge(&edge)))
        .collect();
    assert_eq!(grown.len(), 4);
    for (i, face) in grown.iter().enumerate() {
        assert!(solid.faces().any(|f| Shape::from_face(&f).is_same(face)));
        assert!(grown[..i].iter().all(|other| !other.is_same(face)));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_through_points_at_its_ends_is_a_solid_with_one_face_per_edge() {
    wasm_libc::init();
    let (base, middle) = (square(10.0, 0.0), square(6.0, 12.0));
    let (top, foot) = (tip(30.0), tip(-10.0));
    let (outline, above) = (LoftSection::Wire(&base), LoftSection::Wire(&middle));
    let (up, down) = (LoftSection::Point(&top), LoftSection::Point(&foot));
    for (sections, caps) in [
        (vec![outline, up], [true, false]),
        (vec![up, outline], [false, true]),
        (vec![outline, above, up], [true, false]),
        (vec![down, outline, up], [false, false]),
        (vec![down, outline, above, up], [false, false]),
    ] {
        let mut loft = Loft::new_solid();
        loft.add_sections(&sections).ensure_wire_compatibility(true);
        let solid = loft.build().unwrap();
        assert!(solid.is_valid());
        assert_one_face_per_edge(&solid, &base, &|edge| loft.generated(edge));
        let ends = [loft.first_shape(), loft.last_shape()];
        assert_eq!(ends.map(|end| end.is_some()), caps);
        if sections.len() == 2 {
            assert!((solid.volume() - 4000.0).abs() < 1e-6, "{}", solid.volume());
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_point_leaves_the_edges_of_the_wires_whole() {
    wasm_libc::init();
    let base = polygon(
        [(-20.0, -12.5), (20.0, -12.5), (20.0, 12.5), (-20.0, 12.5)],
        0.0,
    );
    // The same corners from another start, so the matching has to turn the wire.
    let middle = polygon([(5.0, 5.0), (-5.0, 5.0), (-5.0, -5.0), (5.0, -5.0)], 12.0);
    let (top, foot) = (tip(30.0), tip(-10.0));
    let (outline, above) = (LoftSection::Wire(&base), LoftSection::Wire(&middle));
    let (up, down) = (LoftSection::Point(&top), LoftSection::Point(&foot));
    for sections in [
        vec![outline, above, up],
        vec![down, outline, above],
        vec![down, outline, above, up],
    ] {
        let mut loft = Loft::new_solid();
        loft.add_sections(&sections).ensure_wire_compatibility(true);
        let solid = loft.build().unwrap();
        assert!(solid.is_valid());
        for wire in [&base, &middle] {
            assert_one_face_per_edge(&solid, wire, &|edge| loft.generated(edge));
        }
        // Every side lies on the side of the edges it grew from.
        for edge in [&base, &middle]
            .iter()
            .flat_map(|w| Shape::from_wire(w).edges())
        {
            let (at, _) = edge.centroid_and_length().unwrap();
            let face = loft.generated(&Shape::from_edge(&edge))[0]
                .as_face()
                .unwrap();
            let (center, _) = face.centroid_and_area().unwrap();
            assert!(at[0] * center[0] + at[1] * center[1] > 1.0);
            assert!((at[0] * center[1] - at[1] * center[0]).abs() < 1e-3);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_to_a_point_follows_a_spine() {
    wasm_libc::init();
    let (base, top) = (square(10.0, 0.0), tip(30.0));
    let spine = Edge::arc_of_circle(
        &Point::new(0.0, 0.0, 0.0),
        &Point::new(4.0, 0.0, 15.0),
        &Point::new(0.0, 0.0, 30.0),
    )
    .unwrap();
    let spine = Wire::new(&[&spine]).unwrap();
    for sections in [
        [LoftSection::Wire(&base), LoftSection::Point(&top)],
        [LoftSection::Point(&top), LoftSection::Wire(&base)],
    ] {
        let pipe = PipeShell::loft(&sections, &spine);
        let solid = pipe.shape().unwrap();
        assert!(solid.is_valid());
        assert_one_face_per_edge(&solid, &base, &|edge| pipe.generated(edge));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_point_between_two_sections_is_an_error() {
    wasm_libc::init();
    let (base, between, top) = (square(10.0, 0.0), tip(10.0), square(6.0, 20.0));
    let mut loft = Loft::new_solid();
    loft.add_sections(&[
        LoftSection::Wire(&base),
        LoftSection::Point(&between),
        LoftSection::Wire(&top),
    ])
    .ensure_wire_compatibility(true);
    assert!(loft.build().is_err());
}

#[test]
fn a_wire_ends_at_a_point_or_runs_on_past_it() {
    let up = |z| Point::new(0.0, 0.0, z);
    let beside = |z| Point::new(300.0, 0.0, z);
    let line = Edge::line(&up(0.0), &up(20.0)).unwrap();
    let on = Edge::line(&up(20.0), &up(30.0)).unwrap();
    // A quarter circle on from the lines, around (10, 0, 30).
    let bend = |a: f64| Point::new(10.0 - 10.0 * a.cos(), 0.0, 30.0 + 10.0 * a.sin());
    let arc = Edge::arc_of_circle(&bend(0.0), &bend(PI / 4.0), &bend(PI / 2.0)).unwrap();
    let lines = Wire::new(&[&line, &on]).unwrap();
    let bent = Wire::new(&[&line, &on, &arc]).unwrap();
    let quarter = 5.0 * PI;
    // The points far from an end say nothing of where level with it is.
    for (wire, point, past, level) in [
        (&lines, up(30.0), 0.0, Some(up(30.0))),
        (&lines, up(31.0), 0.0, Some(up(30.0))),
        (&lines, up(-1.0), 0.0, Some(up(0.0))),
        (&lines, up(29.0), 1.0, Some(up(30.0))),
        (&lines, up(1.0), 1.0, Some(up(0.0))),
        (&lines, up(20.0), 10.0, None),
        (&lines, up(30.0 - 2e-6), 2e-6, Some(up(30.0))),
        (&lines, beside(30.0 - 2e-6), 2e-6, Some(beside(30.0))),
        (&bent, up(30.0), quarter, None),
        (&bent, bend(PI / 2.0), 0.0, Some(bend(PI / 2.0))),
        (&bent, bend(PI / 4.0), quarter / 2.0, None),
    ] {
        let at = point.get_coordinates();
        let end = wire.end_by(&point).unwrap();
        assert!((end.past - past).abs() < 1e-9, "{at:?}: {}", end.past);
        if let Some(level) = level {
            let (is, was) = (end.level.get_coordinates(), level.get_coordinates());
            let off = (is.0 - was.0).hypot(is.1 - was.1).hypot(is.2 - was.2);
            assert!(off < 1e-9, "{at:?}: {is:?}");
        }
    }
}
