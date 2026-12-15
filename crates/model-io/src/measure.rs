//! Measurements of picked faces, edges and points.

use modeling_module::snap::FaceNormal;
use nalgebra::{Isometry3, Point3, Vector3};
use occara::geom::Point;
use occara::shape::{Edge, Face, Shape, Vertex};

/// One picked entity to measure, in world coordinates.
#[derive(Debug, Clone)]
pub enum Target {
    Face(Face),
    Edge(Edge),
    Point([f64; 3]),
    /// A whole body or placed part.
    Part(Shape),
}

/// A measured quantity, in millimetres, square or cubic millimetres or degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Quantity {
    Distance(f64),
    Angle(f64),
    Length(f64),
    Area(f64),
    Radius(f64),
    Diameter(f64),
    Position([f64; 3]),
    Volume(f64),
    SurfaceArea(f64),
    CenterOfMass([f64; 3]),
}

/// What a body measured alone lists, for a uniform density.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyProperties {
    pub area: f64,
    /// The volume and its centroid, `None` for a body that is not a closed solid.
    pub solid: Option<(f64, [f64; 3])>,
}

impl BodyProperties {
    /// Integrates over the faces of `shape`, which takes longer than a frame on a large body.
    /// `None` when the kernel can't.
    #[must_use]
    pub fn of(shape: &Shape) -> Option<Self> {
        let solid = shape
            .is_closed_solid()
            .then(|| shape.centroid_and_volume())
            .flatten()
            .filter(|(_, volume)| *volume > 0.0)
            .map(|(centroid, volume)| (volume, centroid));
        Some(Self {
            area: shape.area()?,
            solid,
        })
    }

    /// The properties of the body moved by `placement`.
    #[must_use]
    pub fn placed(self, placement: &Isometry3<f64>) -> Self {
        Self {
            solid: self
                .solid
                .map(|(volume, center)| (volume, (placement * Point3::from(center)).into())),
            ..self
        }
    }

    #[must_use]
    pub fn quantities(&self) -> Vec<Quantity> {
        match self.solid {
            Some((volume, center)) => vec![
                Quantity::Volume(volume),
                Quantity::SurfaceArea(self.area),
                Quantity::CenterOfMass(center),
            ],
            None => vec![Quantity::SurfaceArea(self.area)],
        }
    }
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

/// Degrees between two planar faces, at most 180 where they share an edge and 90 otherwise,
/// or between two straight edges.
fn angle(a: &Target, b: &Target) -> Option<f64> {
    let degrees = |u: Vector3<f64>, v: Vector3<f64>| u.angle(&v).to_degrees();
    match (a, b) {
        (Target::Face(a), Target::Face(b)) => {
            let normals = degrees(FaceNormal::Outward.of(a)?, FaceNormal::Outward.of(b)?);
            let b_edges: Vec<Shape> = b.edges().map(|e| Shape::from_edge(&e)).collect();
            let shared = a.edges().any(|e| {
                let edge = Shape::from_edge(&e);
                b_edges.iter().any(|other| other.is_same(&edge))
            });
            Some(if shared {
                180.0 - normals
            } else {
                normals.min(180.0 - normals)
            })
        }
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

fn line_ends(edge: &Edge) -> Option<(Vector3<f64>, Vector3<f64>)> {
    if !edge.is_line() {
        return None;
    }
    let (first, last) = edge.endpoints()?;
    let vector = |p: Point| Vector3::new(p.x(), p.y(), p.z());
    Some((vector(first.point()), vector(last.point())))
}
