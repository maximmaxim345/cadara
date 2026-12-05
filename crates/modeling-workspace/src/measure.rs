//! Measurements of picked faces, edges and points.

use nalgebra::Vector3;
use occara::geom::Point;
use occara::shape::{Edge, Face, Shape, Vertex};

/// One picked entity to measure, in world coordinates.
#[derive(Debug, Clone)]
pub enum Target {
    Face(Face),
    Edge(Edge),
    Point([f64; 3]),
    /// A whole placed part.
    Part(Shape),
}

/// A measured quantity, in millimetres, square millimetres or degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Quantity {
    Distance(f64),
    Angle(f64),
    Length(f64),
    Area(f64),
    Radius(f64),
    Diameter(f64),
    Position([f64; 3]),
}

/// The quantities of one or two targets and the line of their minimum distance.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Measurement {
    pub quantities: Vec<Quantity>,
    /// Closest points of two targets, equal when they touch.
    pub line: Option<([f64; 3], [f64; 3])>,
}

impl Target {
    fn shape(&self) -> Shape {
        match self {
            Self::Face(face) => Shape::from_face(face),
            Self::Edge(edge) => Shape::from_edge(edge),
            Self::Point([x, y, z]) => {
                Shape::from_vertex(&Vertex::from_point(&Point::new(*x, *y, *z)))
            }
            Self::Part(shape) => shape.clone(),
        }
    }

    fn quantities(&self) -> Vec<Quantity> {
        match self {
            Self::Face(face) => {
                let mut quantities: Vec<Quantity> =
                    face.area().map(Quantity::Area).into_iter().collect();
                if let Some(radius) = face.cylinder_radius() {
                    quantities.extend([Quantity::Radius(radius), Quantity::Diameter(2.0 * radius)]);
                }
                quantities
            }
            Self::Edge(edge) => {
                let mut quantities: Vec<Quantity> =
                    edge.length().map(Quantity::Length).into_iter().collect();
                if let Some(radius) = edge.circle_radius() {
                    quantities.extend([Quantity::Radius(radius), Quantity::Diameter(2.0 * radius)]);
                }
                quantities
            }
            Self::Point(at) => vec![Quantity::Position(*at)],
            Self::Part(_) => Vec::new(),
        }
    }
}

/// Measures one target on its own, or the distance and angle between two.
#[must_use]
pub fn measure(targets: &[Target]) -> Measurement {
    match targets {
        [one] => Measurement {
            quantities: one.quantities(),
            line: None,
        },
        [a, b] => {
            let mut measurement = Measurement::default();
            if let Some(distance) = a.shape().distance(&b.shape()) {
                measurement
                    .quantities
                    .push(Quantity::Distance(distance.value));
                measurement.line = Some((distance.on_self, distance.on_other));
            }
            if let Some(angle) = angle(a, b) {
                measurement.quantities.push(Quantity::Angle(angle));
            }
            measurement
        }
        _ => Measurement::default(),
    }
}

/// Degrees between the outward normals of two planar faces or between two straight edges.
fn angle(a: &Target, b: &Target) -> Option<f64> {
    let degrees = |u: Vector3<f64>, v: Vector3<f64>| u.angle(&v).to_degrees();
    match (a, b) {
        (Target::Face(a), Target::Face(b)) => Some(degrees(face_normal(a)?, face_normal(b)?)),
        (Target::Edge(a), Target::Edge(b)) => {
            let (a_start, a_end) = line_ends(a)?;
            let (b_start, b_end) = line_ends(b)?;
            // Edges meeting at a corner open away from it, others take the acute angle.
            let shared = [
                (a_start, b_start),
                (a_start, b_end),
                (a_end, b_start),
                (a_end, b_end),
            ]
            .into_iter()
            .find(|(p, q)| (p - q).norm() < 1e-6);
            if let Some((corner, _)) = shared {
                let away = |start: Vector3<f64>, end: Vector3<f64>| {
                    if (start - corner).norm() < 1e-6 {
                        end - start
                    } else {
                        start - end
                    }
                };
                return Some(degrees(away(a_start, a_end), away(b_start, b_end)));
            }
            let angle = degrees(a_end - a_start, b_end - b_start);
            Some(angle.min(180.0 - angle))
        }
        _ => None,
    }
}

fn face_normal(face: &Face) -> Option<Vector3<f64>> {
    let (x, y, z) = face.surface().as_plane()?.normal().get_components();
    let normal = Vector3::new(x, y, z);
    Some(if face.is_reversed() { -normal } else { normal })
}

fn line_ends(edge: &Edge) -> Option<(Vector3<f64>, Vector3<f64>)> {
    if !edge.is_line() {
        return None;
    }
    let (first, last) = edge.endpoints()?;
    let vector = |p: Point| Vector3::new(p.x(), p.y(), p.z());
    Some((vector(first.point()), vector(last.point())))
}
