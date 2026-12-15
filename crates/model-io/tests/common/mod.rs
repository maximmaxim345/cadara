use occara::geom::{Point, Vector};
use occara::shape::{Edge, Shape, Wire};

/// A `size` mm cube with its corner at the origin.
pub fn cube(size: f64) -> Shape {
    let corners =
        [(0.0, 0.0), (size, 0.0), (size, size), (0.0, size)].map(|(x, y)| Point::new(x, y, 0.0));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn occara::shape::AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, size))
        .unwrap()
}
