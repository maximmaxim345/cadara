use occara::{
    geom::{Axis, Curve2D, Direction, Direction2D, Point, Point2D, TrimmedCurve2D},
    shape::{AddableToWire, Compound, Edge, Loft, OperationError, Shape, Wire},
    step::{Content, Product},
};
use std::f64::consts::TAU;
use wasm_bindgen_test::*;

/// The rectangle from `x0` to `x1` along X and up to 1 along Z, in the XZ plane.
fn rectangle(x0: f64, x1: f64) -> Wire {
    let corners = [
        Point::new(x0, 0.0, 0.0),
        Point::new(x1, 0.0, 0.0),
        Point::new(x1, 0.0, 1.0),
        Point::new(x0, 0.0, 1.0),
    ];
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges).unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn occt_exception_is_an_error_naming_it() {
    wasm_libc::init();
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let Err(OperationError::Kernel(error)) = Shape::cone(&axis, 1.0, 0.5, 0.0) else {
        panic!("a cone without height is a kernel error");
    };
    assert!(error.message().starts_with("Standard_"), "{error}");
}

#[wasm_bindgen_test(unsupported = test)]
fn unfinished_algorithm_is_an_error_naming_it() {
    wasm_libc::init();
    let a = Edge::line(&Point::origin(), &Point::new(1.0, 0.0, 0.0)).unwrap();
    let b = Edge::line(&Point::new(5.0, 5.0, 0.0), &Point::new(6.0, 5.0, 0.0)).unwrap();
    let error = Wire::new(&[&a, &b]).unwrap_err();
    assert!(
        error.to_string().contains("BRepBuilderAPI_MakeWire"),
        "{error}"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn curve_through_degenerate_points_is_an_error() {
    wasm_libc::init();
    let p = Point::new(1.0, 2.0, 3.0);
    assert!(Edge::line(&p, &p).is_err());
    let q = Point::new(2.0, 2.0, 3.0);
    let r = Point::new(3.0, 2.0, 3.0);
    assert!(Edge::arc_of_circle(&p, &q, &r).is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn revolve_beside_axis_at_tolerance_is_an_error() {
    wasm_libc::init();
    let z = Axis::new(&Point::origin(), &Direction::z());
    let revolve = |x0: f64| {
        rectangle(x0, 1.0)
            .face()
            .unwrap()
            .revolve_op(&z, TAU)
            .shape()
    };
    for x0 in [1e-7, -1e-7] {
        assert!(revolve(x0).is_err(), "{x0}");
    }
    for x0 in [
        0.0,
        1e-9,
        6e-8,
        1e-7 - 1e-16,
        1e-7 + 1e-16,
        1.5e-7,
        2.5e-7,
        1e-6,
    ] {
        assert!(revolve(x0).is_ok(), "{x0}");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn adding_to_a_compound_placed_in_another_keeps_the_placed_one() {
    wasm_libc::init();
    let line = |x: f64| {
        Shape::from_edge(&Edge::line(&Point::new(x, 0.0, 0.0), &Point::new(x, 1.0, 0.0)).unwrap())
    };
    let mut inner = Compound::builder();
    inner.add(&line(0.0));
    let placed = inner.build();
    let outer = Compound::builder().add(&placed).build();
    let grown = inner.add(&line(1.0)).build();
    assert_eq!(grown.edges().count(), 2);
    assert_eq!(outer.edges().count(), 1);
    assert_eq!(placed.edges().count(), 1);
}

#[wasm_bindgen_test(unsupported = test)]
fn curve_through_a_point_not_finite_is_an_error() {
    wasm_libc::init();
    assert!(Edge::line(&Point::origin(), &Point::new(f64::NAN, 0.0, 0.0)).is_err());
    let segment = TrimmedCurve2D::line(&Point2D::new(0.0, 0.0), &Point2D::new(1.0, 0.0)).unwrap();
    let curve: Curve2D = (&segment).into();
    assert!(curve.trim(f64::NAN, 1.0).is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn loft_of_one_section_is_an_error() {
    wasm_libc::init();
    let section = rectangle(0.0, 1.0);
    assert!(Loft::new_solid().add_wires(&[&section]).build().is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_zero_vector_has_no_direction() {
    wasm_libc::init();
    assert!(Direction::new(0.0, 0.0, 0.0).is_err());
    assert!(Direction2D::new(0.0, 0.0).is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_circle_of_negative_radius_is_an_error() {
    wasm_libc::init();
    assert!(Edge::circle(&Point::origin(), &Direction::z(), -1.0).is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_boolean_of_shapes_too_far_away_is_an_error() {
    wasm_libc::init();
    let axis = |x: f64, z: f64| Point::new(x, 0.0, z).plane_axis_with(&Direction::z());
    let bore = |x: f64| Shape::cylinder(&axis(x, 0.0), 1.5, 9.0).unwrap();
    let tip = |x: f64| Shape::cone(&axis(x, 9.0), 1.5, 0.0, 2.0).unwrap();
    assert!(bore(1e20).fuse(&tip(1e20)).is_ok());
    for x in [1e101, 1e200, f64::MAX] {
        let (bore, tip) = (bore(x), tip(x));
        assert!(bore.fuse(&tip).is_err(), "{x}");
        assert!(bore.subtract(&tip).is_err(), "{x}");
        assert!(bore.intersect(&tip).is_err(), "{x}");
        assert!(bore.common(&tip).is_err(), "{x}");
        assert!(bore.differences(&tip).is_none(), "{x}");
        let tips = std::slice::from_ref(&tip);
        assert!(bore.fuse_all_op(tips).shape().is_err(), "{x}");
        assert!(bore.subtract_all_op(tips).shape().is_err(), "{x}");
        assert!(bore.intersect_all_op(tips).shape().is_err(), "{x}");
        assert!(bore.split_op(tips).shape().is_err(), "{x}");
    }
}

// The offset faces meet in a line the kernel makes no edge of.
#[wasm_bindgen_test(unsupported = test)]
fn shell_whose_offset_faces_meet_without_an_edge_is_an_error() {
    wasm_libc::init();
    let circle = |z: f64, radius: f64| {
        let edge = Edge::circle(&Point::new(50.0, 30.0, z), &Direction::z(), radius).unwrap();
        Wire::new(&[&edge]).unwrap()
    };
    let (foot, waist, top) = (circle(0.0, 3.0), circle(5.0, 12.0), circle(10.0, 3.0));
    let body = Loft::new_solid()
        .add_wires(&[&foot, &waist, &top])
        .build()
        .unwrap();
    // Only the body a STEP file gives back meets like this.
    let step = occara::step::write(&Product {
        name: "Body".into(),
        content: Content::Part(body, None),
    })
    .unwrap();
    let body = &occara::step::read(&step).unwrap().solids[0].shape;
    let opening = body
        .faces()
        .find(|f| (f.centroid().unwrap().z() - 10.0).abs() < 1e-6)
        .expect("the body has a flat top");
    let mut shell = body.shell();
    shell
        .faces_to_remove(&[&opening])
        .tolerance(1e-4)
        .sharp_joins(true);
    assert!(shell.offset(3.0).build().is_err());
}

// An entry another person writes can hold any thickness, and its squares overflow.
#[wasm_bindgen_test(unsupported = test)]
fn shell_with_an_endless_wall_is_an_error() {
    wasm_libc::init();
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let rod = Shape::cylinder(&axis, 20.0, 30.0).unwrap();
    for end in rod.faces() {
        for wall in [1.1e199, f64::MAX, f64::INFINITY, f64::NAN] {
            for offset in [wall, -wall] {
                let mut shell = rod.shell();
                assert!(shell
                    .faces_to_remove(&[&end])
                    .offset(offset)
                    .build()
                    .is_err());
            }
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn shell_of_a_loft_whose_sides_meet_smooth_does_not_crash() {
    wasm_libc::init();
    let at = |x: f64, y: f64| Point::new(x, y, 0.0);
    let slot = [
        Edge::line(&at(-10.0, -8.0), &at(10.0, -8.0)).unwrap(),
        Edge::arc_of_circle(&at(10.0, -8.0), &at(18.0, 0.0), &at(10.0, 8.0)).unwrap(),
        Edge::line(&at(10.0, 8.0), &at(-10.0, 8.0)).unwrap(),
        Edge::arc_of_circle(&at(-10.0, 8.0), &at(-18.0, 0.0), &at(-10.0, -8.0)).unwrap(),
    ];
    let slot = Wire::new(&slot.iter().map(|e| e as _).collect::<Vec<_>>()).unwrap();
    let circle = Edge::circle(&Point::new(0.0, 0.0, 40.0), &Direction::z(), 8.0).unwrap();
    let body = Loft::new_solid()
        .add_wires(&[&slot, &Wire::new(&[&circle]).unwrap()])
        .build()
        .unwrap();
    let hollow = |opened: f64, wall: f64| {
        let end = body
            .faces()
            .find(|f| (f.centroid().unwrap().z() - opened).abs() < 1e-6)
            .expect("the loft has two flat ends");
        body.shell().faces_to_remove(&[&end]).offset(-wall).build()
    };
    // Between sides without an angle the kernel builds an arc of no length and wrote past its
    // tolerances. Rounding decides whether it refuses the walls or builds them.
    for opened in [0.0, 40.0] {
        for wall in [0.5, 1.5] {
            if let Ok(shell) = hollow(opened, wall) {
                assert!(shell.is_valid(), "{wall} mm from {opened}");
                assert!(
                    shell.volume() < body.volume() / 2.0,
                    "{wall} mm from {opened}"
                );
            }
        }
    }
}
