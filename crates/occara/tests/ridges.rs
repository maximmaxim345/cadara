//! Ridges and grooves on straight walls, made without a boolean.

use occara::geom::{Direction, Point, Vector};
use occara::shape::{AddableToWire, Edge, Ridge, Shape, ShapeHistory, Wire};
use wasm_bindgen_test::*;

/// A block of 40 by 20 by 10.
fn block() -> Shape {
    let p = [[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]];
    let p = p.map(|[x, y]| Point::new(x, y, 0.0));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&p[i], &p[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    let face = Wire::new(&edges).unwrap().face().unwrap();
    face.extrude(&Vector::new(0.0, 0.0, 10.0)).unwrap()
}

fn down() -> Vector {
    Vector::new(0.0, 0.0, -1.0)
}

/// A ridge of 0.5 mm from x = `start` to `end` on the front of the block, 2 mm below its top.
fn on_front(solid: &Shape, start: f64, end: f64, height: f64) -> Ridge {
    let edge = solid.edges().find(|edge| {
        let c = edge.centroid().unwrap();
        c.y().abs() < 1e-9 && (c.z() - 10.0).abs() < 1e-9
    });
    let middle = start.midpoint(end);
    Ridge {
        edge: edge.unwrap(),
        along: [start, middle, end].map(|x| Point::new(x, -0.3, 10.0)),
        margin: 0.0,
        from: 2.0,
        to: 3.4,
        height,
    }
}

/// The volume of 10 mm of a ridge of 0.5 mm with a crest of 0.4 mm.
const TEN: f64 = (0.4 + 1.4) / 2.0 * 0.5 * 10.0;

fn assert_near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} vs {b}");
}

#[wasm_bindgen_test(unsupported = test)]
fn ridges_add_to_a_wall_and_grooves_take_from_it() {
    wasm_libc::init();
    let block = block();
    for (height, sign) in [(0.5, 1.0), (-0.5, -1.0)] {
        let ridges = [
            on_front(&block, 5.0, 15.0, height),
            on_front(&block, 20.0, 30.0, height),
        ];
        let op = block.ridges_op(&down(), &ridges);
        let made = op.shape().unwrap();
        assert!(made.is_valid() && made.is_closed_solid());
        assert_near(made.volume(), 2.0f64.mul_add(sign * TEN, 8000.0));
        assert_eq!(made.faces().count(), 6 + 10);
        // The wall stays one face with two holes, and each ridge closes to a solid of its own.
        let generated = op.generated(&Shape::from_edge(&ridges[0].edge));
        assert_eq!(generated.len(), 12);
        for faces in generated.chunks(6) {
            assert_near(Shape::solid_of_faces(faces).unwrap().volume(), TEN);
            let in_result = |face: &Shape| made.faces().any(|f| Shape::from_face(&f).is_same(face));
            assert!(faces[..5].iter().all(in_result) && !in_result(&faces[5]));
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_round_wall_takes_ridges_on_both_sides() {
    wasm_libc::init();
    let center = Point::origin().plane_axis_with(&Direction::z());
    let rod = |radius| Shape::cylinder(&center, radius, 10.0).unwrap();
    let ring = rod(20.0).subtract(&rod(15.0)).unwrap().solids().remove(0);
    for radius in [15.0f64, 20.0] {
        let edge = ring.edges().find(|edge| {
            let [p, _] = [0, 1].map(|i| edge.sample(2).unwrap()[i].clone());
            (p.x().hypot(p.y()) - radius).abs() < 1e-6 && (p.z() - 10.0).abs() < 1e-6
        });
        let at = |angle: f64| Point::new(radius * angle.cos(), radius * angle.sin(), 10.0);
        let ridge = |height| Ridge {
            edge: edge.clone().unwrap(),
            along: [1.0, 1.5, 2.0].map(at),
            margin: 0.2,
            from: 2.0,
            to: 3.4,
            height,
        };
        for height in [0.5, -0.5] {
            let made = ring.ridges_op(&down(), &[ridge(height)]).shape().unwrap();
            assert!(made.is_valid() && made.is_closed_solid());
            let change = (made.volume() - ring.volume()) / height.signum();
            let straight = TEN / 10.0 * (radius + 0.4);
            assert!((change - straight).abs() < straight * 0.03, "{change}");
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_ridge_that_leaves_its_wall_or_has_no_crest_fails() {
    wasm_libc::init();
    let block = block();
    let good = || on_front(&block, 5.0, 15.0, 0.5);
    let fails = |ridge: Ridge| block.ridges_op(&down(), &[ridge]).shape().is_err();
    assert!(!fails(good()));
    assert!(fails(Ridge {
        margin: 6.0,
        ..good()
    }));
    assert!(fails(Ridge { to: 11.0, ..good() }));
    assert!(fails(Ridge {
        height: 0.8,
        ..good()
    }));
    let sideways = Vector::new(0.0, -0.1, -1.0);
    assert!(block.ridges_op(&sideways, &[good()]).shape().is_err());
}
