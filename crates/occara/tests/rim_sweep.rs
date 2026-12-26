//! Sweeps along the edges of a solid.

use occara::{
    geom::{Direction, Point, Vector},
    shape::{Edge, Face, Shape, Wire},
};
use std::f64::consts::{FRAC_PI_4, PI, TAU};
use wasm_bindgen_test::*;

const SIZE: [f64; 3] = [60.0, 40.0, 20.0];
const ROUND: f64 = 5.0;

fn polygon(points: &[[f64; 3]]) -> Face {
    let point = |i: usize| {
        let [x, y, z] = points[i % points.len()];
        Point::new(x, y, z)
    };
    let edges: Vec<Edge> = (0..points.len())
        .map(|i| Edge::line(&point(i), &point(i + 1)).unwrap())
        .collect();
    Wire::new(
        &edges
            .iter()
            .map(|e| e as &dyn occara::shape::AddableToWire)
            .collect::<Vec<_>>(),
    )
    .unwrap()
    .face()
    .unwrap()
}

/// A box from the origin whose upright edges are rounded by a fillet.
fn rounded_box() -> Shape {
    let [x, y, z] = SIZE;
    let sharp = polygon(&[[0.0, 0.0, 0.0], [x, 0.0, 0.0], [x, y, 0.0], [0.0, y, 0.0]])
        .extrude(&Vector::new(0.0, 0.0, z))
        .unwrap();
    let mut fillet = sharp.fillet().unwrap();
    for edge in sharp.edges() {
        let [a, b] = edge.curve_ends().unwrap();
        if (a.point[2] - b.point[2]).abs() > 1.0 {
            fillet.add(ROUND, &edge).unwrap();
        }
    }
    fillet.build().unwrap()
}

/// Copies of the edges around the top, end to end, `first` places after some straight edge.
fn rim(body: &Shape, first: usize) -> Vec<Edge> {
    let mut left: Vec<Edge> = body
        .edges()
        .filter(|e| {
            let ends = e.curve_ends().unwrap();
            ends.iter().all(|end| (end.point[2] - SIZE[2]).abs() < 1e-3)
        })
        .collect();
    let start = left.iter().position(Edge::is_line).unwrap();
    let mut chain = vec![left.remove(start)];
    let mut at = chain[0].curve_ends().unwrap()[1].point;
    while !left.is_empty() {
        let (i, side) = left
            .iter()
            .enumerate()
            .flat_map(|(i, e)| {
                let ends = e.curve_ends().unwrap();
                [(i, 0, ends[0].point), (i, 1, ends[1].point)]
            })
            .find(|(_, _, p)| distance(*p, at) < 1e-3)
            .map(|(i, side, _)| (i, side))
            .unwrap();
        let edge = left.remove(i);
        at = edge.curve_ends().unwrap()[1 - side].point;
        chain.push(edge);
    }
    chain.rotate_left(first);
    chain
        .iter()
        .map(|e| {
            Shape::from_edge(e)
                .copy_op()
                .shape()
                .unwrap()
                .as_edge()
                .unwrap()
        })
        .collect()
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

fn sweep(profile: &Face, path: &[Edge]) -> Shape {
    let spine = Wire::new(
        &path
            .iter()
            .map(|e| e as &dyn occara::shape::AddableToWire)
            .collect::<Vec<_>>(),
    )
    .unwrap();
    assert_eq!(Shape::from_wire(&spine).edges().count(), path.len());
    profile.pipe_op(&spine).shape().unwrap()
}

#[track_caller]
fn assert_close(value: f64, expected: f64) {
    assert!(
        (value - expected).abs() < 1e-4 * expected,
        "{value} instead of {expected}"
    );
}

/// Length of the rim shifted out by `out`.
fn rim_length(out: f64) -> f64 {
    2.0 * (SIZE[0] + SIZE[1] - 4.0 * ROUND) + TAU * (ROUND + out)
}

fn box_volume() -> f64 {
    (SIZE[0] * SIZE[1] - (4.0 - PI) * ROUND * ROUND) * SIZE[2]
}

#[wasm_bindgen_test(unsupported = test)]
fn a_groove_around_a_closed_rim_starts_anywhere_on_it() {
    wasm_libc::init();
    let body = rounded_box();
    assert_close(body.volume(), box_volume());
    for first in 0..8 {
        for x in [10.0, 30.0, 47.0] {
            let circle = Edge::circle(
                &Point::new(x, 0.0, SIZE[2]),
                &Direction::new(1.0, 0.0, 0.0).unwrap(),
                1.0,
            )
            .unwrap();
            let profile = Wire::new(&[&circle]).unwrap().face().unwrap();
            let ring = sweep(&profile, &rim(&body, first));
            assert!(ring.is_valid() && ring.crosses_itself() == Some(false));
            assert_close(ring.volume(), PI * rim_length(0.0));
            let cut = body.subtract(&ring).unwrap();
            assert!(cut.is_valid());
            assert_eq!(cut.solids().len(), 1);
            // The quarter of the circle inside the box, its centroid 4r/3π inside the rim.
            let quarter = FRAC_PI_4 * rim_length(-4.0 / (3.0 * PI));
            assert_close(box_volume() - cut.volume(), quarter);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_profile_with_a_side_on_the_wall_joins_and_cuts_all_around() {
    wasm_libc::init();
    let body = rounded_box();
    let square = |y: f64, z: f64| {
        polygon(&[
            [30.0, y, z],
            [30.0, y + 2.0, z],
            [30.0, y + 2.0, z + 2.0],
            [30.0, y, z + 2.0],
        ])
    };
    for first in 0..8 {
        let path = rim(&body, first);
        for z in [9.0, SIZE[2] - 2.0, SIZE[2]] {
            let bead = sweep(&square(-2.0, z), &path);
            assert_close(bead.volume(), 4.0 * rim_length(1.0));
            if z < SIZE[2] {
                let joined = body.fuse(&bead).unwrap();
                assert!(joined.is_valid());
                assert_eq!(joined.solids().len(), 1);
                assert_close(joined.volume(), box_volume() + bead.volume());
            }
            let lip = sweep(&square(0.0, z), &path);
            assert_close(lip.volume(), 4.0 * rim_length(-1.0));
            let result = if z < SIZE[2] {
                body.subtract(&lip).unwrap()
            } else {
                body.fuse(&lip).unwrap()
            };
            assert!(result.is_valid());
            let sign = if z < SIZE[2] { -1.0 } else { 1.0 };
            assert_close(result.volume(), sign * lip.volume() + box_volume());
        }
    }
}

/// The ends of an edge of a rounded box say where it lies and which way it runs.
#[wasm_bindgen_test(unsupported = test)]
fn an_edge_tells_its_ends() {
    wasm_libc::init();
    let body = rounded_box();
    let path = rim(&body, 0);
    for (edge, next) in path.iter().zip(path.iter().cycle().skip(1)) {
        let [a, b] = edge.curve_ends().unwrap();
        let (first, last) = edge.endpoints().unwrap();
        for (end, vertex) in [(a, first), (b, last)] {
            let p = vertex.point();
            assert!(distance(end.point, [p.x(), p.y(), p.z()]) < 1e-9);
            assert!((distance(end.direction, [0.0; 3]) - 1.0).abs() < 1e-9);
            assert!(end.tolerance > 0.0 && end.tolerance < 1e-6);
        }
        // Neighbors run along one line where they meet, either way.
        let turn = next
            .curve_ends()
            .unwrap()
            .iter()
            .flat_map(|c| [a, b].map(|d| (distance(c.point, d.point), c.direction, d.direction)))
            .filter(|(gap, ..)| *gap < 1e-6)
            .map(|(_, c, d)| distance(c, d).min(distance(c, d.map(|v| -v))))
            .fold(f64::INFINITY, f64::min);
        assert!(turn < 1e-6, "{turn}");
    }
    let circle = Edge::circle(
        &Point::new(0.0, 0.0, 0.0),
        &Direction::new(0.0, 0.0, 1.0).unwrap(),
        2.0,
    )
    .unwrap();
    let [a, b] = circle.curve_ends().unwrap();
    assert_eq!(a.point, b.point);
    assert!(distance(a.direction, b.direction) < 1e-9);
}
