#![allow(dead_code)]

use occara::geom::{Axis, Direction, Point, Transformation, Vector};
use occara::shape::{AddableToWire, Edge, Shape, Wire};

/// A `size` mm cube with its corner at the origin.
pub fn cube(size: f64) -> Shape {
    let corners =
        [(0.0, 0.0), (size, 0.0), (size, size), (0.0, size)].map(|(x, y)| Point::new(x, y, 0.0));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, size))
        .unwrap()
}

pub fn init() {
    #[cfg(target_arch = "wasm32")]
    wasm_libc::init();
}

/// The outline through `corners` in the plane `y = 0`, `depth` deep along Y.
pub fn prism(corners: &[(f64, f64)], depth: f64) -> Shape {
    let points: Vec<Point> = corners
        .iter()
        .map(|&(x, z)| Point::new(x, 0.0, z))
        .collect();
    let edges: Vec<Edge> = (0..points.len())
        .map(|i| Edge::line(&points[i], &points[(i + 1) % points.len()]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, depth, 0.0))
        .unwrap()
}

pub fn block(min: [f64; 3], size: [f64; 3]) -> Shape {
    let [x, y, z] = min;
    let shape = prism(
        &[
            (x, z),
            (x + size[0], z),
            (x + size[0], z + size[2]),
            (x, z + size[2]),
        ],
        size[1],
    );
    let along = Transformation::translation(&Vector::new(0.0, y, 0.0));
    shape.transform_op(&along).shape().unwrap()
}

pub fn cylinder(at: [f64; 3], radius: f64, height: f64) -> Shape {
    let base = Point::new(at[0], at[1], at[2]).plane_axis_with(&Direction::z());
    Shape::cylinder(&base, radius, height).unwrap()
}

/// A half disc turned all the way round, which has only a round face.
pub fn ball(radius: f64) -> Shape {
    let [bottom, side, top] =
        [(0.0, -radius), (radius, 0.0), (0.0, radius)].map(|(x, z)| Point::new(x, 0.0, z));
    let arc = Edge::arc_of_circle(&bottom, &side, &top).unwrap();
    let close = Edge::line(&top, &bottom).unwrap();
    let axis = Axis::new(&Point::new(0.0, 0.0, 0.0), &Direction::z());
    Wire::new(&[&arc, &close])
        .unwrap()
        .face()
        .unwrap()
        .revolve_op(&axis, std::f64::consts::TAU)
        .shape()
        .unwrap()
}
