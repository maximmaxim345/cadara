use occara::geom::{Direction, Point};
use occara::shape::Edge;
use std::f64::consts::{PI, TAU};
use wasm_bindgen_test::*;

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
}

#[wasm_bindgen_test(unsupported = test)]
fn a_part_runs_between_two_lengths_of_the_edge() {
    wasm_libc::init();
    let line = Edge::line(&Point::new(1.0, 0.0, 0.0), &Point::new(1.0, 0.0, 10.0)).unwrap();
    let part = line.part(2.0, 5.0).unwrap();
    let [first, last] = part.curve_ends().unwrap();
    assert!(near(first.point, [1.0, 0.0, 2.0]), "{first:?}");
    assert!(near(last.point, [1.0, 0.0, 5.0]), "{last:?}");
    assert!(line.part(5.0, 11.0).is_none(), "a line ends at its end");
    assert!(line.part(5.0, 5.0).is_none());

    let arc = Edge::arc_of_circle(
        &Point::new(2.0, 0.0, 0.0),
        &Point::new(0.0, 2.0, 0.0),
        &Point::new(-2.0, 0.0, 0.0),
    )
    .unwrap();
    let part = arc.part(0.0, PI).unwrap();
    assert!((part.length().unwrap() - PI).abs() < 1e-9);
    assert!(near(part.curve_ends().unwrap()[1].point, [0.0, 2.0, 0.0]));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_part_of_a_circle_runs_across_its_seam() {
    wasm_libc::init();
    let up = Direction::new(0.0, 0.0, 1.0).unwrap();
    let circle = Edge::circle(&Point::new(0.0, 0.0, 0.0), &up, 1.0).unwrap();
    for (from, to) in [(0.75 * TAU, 1.25 * TAU), (-0.25 * TAU, 0.25 * TAU)] {
        let part = circle.part(from, to).unwrap();
        assert!((part.length().unwrap() - PI).abs() < 1e-9);
        let [first, last] = part.curve_ends().unwrap();
        assert!(near(first.point, [0.0, -1.0, 0.0]), "{first:?}");
        assert!(near(last.point, [0.0, 1.0, 0.0]), "{last:?}");
    }
    assert!(
        circle.part(0.0, TAU + 1.0).is_none(),
        "it never laps itself"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn an_edge_tells_where_it_crosses_a_plane() {
    wasm_libc::init();
    let up = Direction::new(0.0, 0.0, 1.0).unwrap();
    let across = Direction::new(0.0, 1.0, 0.0).unwrap();
    let origin = Point::new(0.0, 0.0, 0.0);
    let circle = Edge::circle(&Point::new(0.0, 1.0, 0.0), &up, 2.0).unwrap();
    let lengths = circle.crossings(&origin, &across);
    let expected = [7.0 / 6.0 * PI * 2.0, 11.0 / 6.0 * PI * 2.0];
    assert_eq!(lengths.len(), 2, "{lengths:?}");
    for (length, expected) in lengths.iter().zip(expected) {
        assert!((length - expected).abs() < 1e-9, "{lengths:?}");
    }
    let beside = Edge::line(&Point::new(0.0, 1.0, 0.0), &Point::new(5.0, 1.0, 0.0)).unwrap();
    assert!(beside.crossings(&origin, &across).is_empty());
}
