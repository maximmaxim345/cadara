//! Measurements of picked faces, edges and points.

use modeling_module::operation::sketch::{Point2D, ResolvedFrame};
use modeling_module::snap::FaceNormal;
use nalgebra::{Isometry3, Point3, Vector3};
use occara::geom::{Direction, Point};
use occara::shape::{AddableToWire, Compound, Edge, Face, Shape, Stop, Vertex, Wire};
use serde::{Deserialize, Serialize};

pub mod remote;

/// One picked entity to measure, in world coordinates.
#[derive(Debug, Clone)]
pub enum Target {
    Face(Face),
    /// A whole thread, as the strips it left of its wall.
    Thread(Vec<Face>),
    Edge(Edge),
    Point([f64; 3]),
    /// A whole body or placed part.
    Part(Shape),
    /// A whole datum plane.
    Plane(ResolvedFrame),
}

/// A measured quantity, in millimetres, square or cubic millimetres or degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Quantity {
    Distance(f64),
    /// How far the minimum distance runs along X, Y and Z, each positive.
    Components([f64; 3]),
    /// Between the planes of two parallel flat picks.
    PlaneDistance(f64),
    /// Between an axis and the other pick's axis, line, point or parallel plane.
    AxisDistance(f64),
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BodyProperties {
    pub area: f64,
    /// The volume and its centroid, `None` for a body that is not a closed solid.
    pub solid: Option<(f64, [f64; 3])>,
    /// The volume and centroid of each solid of a closed body, in the order of its shape.
    pub solids: Vec<(f64, [f64; 3])>,
}

impl BodyProperties {
    /// Integrates over the faces of `shape`, which takes longer than a frame on a large body.
    /// `None` when the kernel can't.
    #[must_use]
    pub fn of(shape: &Shape) -> Option<Self> {
        let measures = shape.measures()?;
        let solid = (shape.is_closed_solid() && measures.volume > 0.0)
            .then_some((measures.volume, measures.center));
        let solids = match (solid, shape.solids()) {
            (None, _) => Vec::new(),
            (Some(whole), solids) if solids.len() == 1 => vec![whole],
            (Some(_), solids) => solids
                .iter()
                .filter_map(Shape::measures)
                .map(|of| (of.volume, of.center))
                .collect(),
        };
        Some(Self {
            area: measures.area,
            solid,
            solids,
        })
    }

    /// The properties of the body moved by `placement`.
    #[must_use]
    pub fn placed(&self, placement: &Isometry3<f64>) -> Self {
        let moved = |(volume, center)| (volume, (placement * Point3::<f64>::from(center)).into());
        Self {
            area: self.area,
            solid: self.solid.map(moved),
            solids: self.solids.iter().copied().map(moved).collect(),
        }
    }

    /// The mass in grams with one density in kg/m³ per solid, and its center. `None` for a body
    /// that is not closed or has another number of solids.
    #[must_use]
    pub fn mass(&self, densities: &[f64]) -> Option<(f64, [f64; 3])> {
        const GRAMS: f64 = 1e-6;
        if self.solids.is_empty() || self.solids.len() != densities.len() {
            return None;
        }
        let solids = || self.solids.iter().zip(densities);
        let mass: f64 = solids().map(|((volume, _), d)| volume * d * GRAMS).sum();
        let along = |axis: usize| {
            let moment =
                |((volume, center), d): (&(f64, [f64; 3]), &f64)| volume * d * GRAMS * center[axis];
            solids().map(moment).sum::<f64>() / mass
        };
        Some((mass, [along(0), along(1), along(2)]))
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
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Measurement {
    pub quantities: Vec<Quantity>,
    /// Closest points of two targets, equal when they touch.
    pub line: Option<([f64; 3], [f64; 3])>,
    /// Whether the kernel has no distance between two targets, since it failed or was stopped.
    pub failed: bool,
}

impl Target {
    /// The shape distances are taken to, a plane as a square reaching `reach` from its origin.
    fn shape(&self, reach: Option<f64>) -> Option<Shape> {
        Some(match self {
            Self::Face(face) => Shape::from_face(face),
            Self::Thread(strips) => {
                let mut all = Compound::builder();
                for strip in strips {
                    all.add(&Shape::from_face(strip));
                }
                all.build()
            }
            Self::Edge(edge) => Shape::from_edge(edge),
            Self::Point([x, y, z]) => {
                Shape::from_vertex(&Vertex::from_point(&Point::new(*x, *y, *z)))
            }
            Self::Part(shape) => shape.clone(),
            Self::Plane(frame) => plane_square(frame, reach?)?,
        })
    }

    fn quantities(&self) -> Vec<Quantity> {
        match self {
            Self::Face(face) => {
                let mut quantities: Vec<Quantity> = Shape::from_face(face)
                    .measures()
                    .map(|m| Quantity::Area(m.area))
                    .into_iter()
                    .collect();
                if let Some(radius) = face.cylinder_radius() {
                    quantities.extend([Quantity::Radius(radius), Quantity::Diameter(2.0 * radius)]);
                }
                quantities
            }
            Self::Thread(strips) => {
                let radius = strips.first().and_then(Face::cylinder_radius);
                radius.map_or_else(Vec::new, |radius| {
                    vec![Quantity::Radius(radius), Quantity::Diameter(2.0 * radius)]
                })
            }
            Self::Edge(edge) => {
                let length = edge.settled_length().map(Quantity::Length);
                let mut quantities: Vec<Quantity> = length.into_iter().collect();
                if let Some(radius) = edge.circle_radius() {
                    quantities.extend([Quantity::Radius(radius), Quantity::Diameter(2.0 * radius)]);
                }
                quantities
            }
            Self::Point(at) => vec![Quantity::Position(*at)],
            Self::Part(_) | Self::Plane(_) => Vec::new(),
        }
    }
}

/// What Measure asks the kernel, for which it takes from under a millisecond to minutes.
#[derive(Debug, Clone)]
pub enum Question {
    /// What [`measure`] takes.
    Targets(Vec<Target>),
    /// What [`BodyProperties::of`] takes.
    Body(Shape),
}

/// What the kernel answers to a [`Question`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Answer {
    Targets(Measurement),
    /// `None` when the kernel can't measure the body.
    Body(Option<BodyProperties>),
}

impl Question {
    /// Asks the kernel, whose answer lacks a distance once `stop` ended it.
    #[must_use]
    pub fn answer(&self, stop: &Stop) -> Answer {
        self.answer_reaching(self.reach(), stop)
    }

    /// How far the square of a picked plane has to reach, read from a box of the other pick. That
    /// is quick only while the pick has its triangles.
    fn reach(&self) -> Option<f64> {
        match self {
            Self::Targets(targets) => plane_reach(targets),
            Self::Body(_) => None,
        }
    }

    /// [`Self::answer`] with the [`Self::reach`] at hand, which asks no box of any shape.
    fn answer_reaching(&self, reach: Option<f64>, stop: &Stop) -> Answer {
        match self {
            Self::Targets(targets) => Answer::Targets(measure_reaching(targets, reach, stop)),
            Self::Body(shape) => Answer::Body(BodyProperties::of(shape)),
        }
    }

    /// Whether the kernel may take longer than a frame.
    #[must_use]
    pub fn large(&self) -> bool {
        /// The faces of a body measured in about 40 ms on the web.
        const FACES: usize = 100;
        /// The pairs of faces, edges and vertices compared in about as long.
        const PAIRS: usize = 700;
        let parts = |target: &Target| match target {
            Target::Point(_) => 1,
            Target::Edge(edge) => subshapes(&Shape::from_edge(edge)),
            // The square its distance is taken to.
            Target::Plane(_) => 9,
            Target::Face(face) => subshapes(&Shape::from_face(face)),
            Target::Part(shape) => subshapes(shape),
            Target::Thread(strips) => strips
                .iter()
                .map(|strip| subshapes(&Shape::from_face(strip)))
                .sum(),
        };
        match self {
            Self::Targets(targets) => match targets.as_slice() {
                [a, b] => parts(a) * parts(b) > PAIRS,
                _ => false,
            },
            Self::Body(shape) => shape.faces().count() > FACES,
        }
    }
}

/// How many faces, edges and vertices `shape` has.
fn subshapes(shape: &Shape) -> usize {
    shape.faces().count() + shape.edges().count() + shape.vertices().count()
}

/// Measures one target on its own, or the distance and angle between two.
#[must_use]
pub fn measure(targets: &[Target]) -> Measurement {
    measure_until(targets, &Stop::default())
}

/// Like [`measure`], which takes seconds to minutes between bodies or faces with hundreds of
/// edges, without a distance once `stop` ended it.
#[must_use]
pub fn measure_until(targets: &[Target], stop: &Stop) -> Measurement {
    measure_reaching(targets, plane_reach(targets), stop)
}

/// [`measure_until`] with the [`plane_reach`] of `targets` at hand.
fn measure_reaching(targets: &[Target], reach: Option<f64>, stop: &Stop) -> Measurement {
    match targets {
        [one] => Measurement {
            quantities: one.quantities(),
            ..Measurement::default()
        },
        [Target::Plane(a), Target::Plane(b)] => {
            let mut measurement = planes_distance(a, b);
            measurement
                .quantities
                .extend(angle(&targets[0], &targets[1]).map(Quantity::Angle));
            measurement
        }
        [a, b] => {
            let mut measurement = Measurement::default();
            let shapes = a.shape(reach).zip(b.shape(reach));
            let distance = shapes.and_then(|(a, b)| a.distance_until(&b, stop));
            measurement.failed = distance.is_none();
            if let Some(distance) = distance {
                measurement
                    .quantities
                    .push(Quantity::Distance(distance.value));
                measurement
                    .quantities
                    .push(Quantity::Components(std::array::from_fn(|i| {
                        (distance.on_other[i] - distance.on_self[i]).abs()
                    })));
                measurement.line = Some((distance.on_self, distance.on_other));
            }
            if let Some(distance) = plane_distance(a, b).or_else(|| plane_distance(b, a)) {
                measurement
                    .quantities
                    .push(Quantity::PlaneDistance(distance));
            }
            let axes = axis_distance(a, b).or_else(|| axis_distance(b, a));
            if let Some((Some(distance), _)) = axes {
                measurement
                    .quantities
                    .push(Quantity::AxisDistance(distance));
            }
            if let Some(angle) = angle(a, b).or_else(|| axes.and_then(|(_, angle)| angle)) {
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
        (Target::Plane(plane), other) | (other, Target::Plane(plane)) => {
            let across = match other {
                Target::Plane(frame) => degrees(plane.normal, frame.normal),
                Target::Face(face) => degrees(plane.normal, FaceNormal::Outward.of(face)?),
                // A line meets a plane at 90 degrees less its angle to the normal.
                Target::Edge(edge) => {
                    let (start, end) = line_ends(edge)?;
                    90.0 - degrees(plane.normal, end - start)
                }
                Target::Point(_) | Target::Part(_) | Target::Thread(_) => return None,
            };
            Some(across.abs().min(180.0 - across.abs()))
        }
        _ => None,
    }
}

/// The sine of 0.005°, below which directions count as parallel, as the Angle row reads them at two decimals.
const PARALLEL: f64 = 8.73e-5;

/// The centroid of a flat face and its unit normal.
fn plane(face: &Face) -> Option<(Vector3<f64>, Vector3<f64>)> {
    let plane = face.surface().as_plane()?;
    Some((vector(&face.centroid()?), direction(&plane.axis())))
}

/// A point on the axis of a cylindrical or conical face or a circle edge and its unit direction.
fn axis(target: &Target) -> Option<(Vector3<f64>, Vector3<f64>)> {
    let axis = match target {
        Target::Face(face) => face.revolution_axis()?,
        Target::Thread(strips) => strips.first()?.revolution_axis()?,
        Target::Edge(edge) => edge.circle_axis()?,
        Target::Point(_) | Target::Part(_) | Target::Plane(_) => return None,
    };
    Some((vector(&axis.location()), direction(&axis.direction())))
}

/// Halfway between nearly parallel normals, turned to the same side.
fn common_normal(a: Vector3<f64>, b: Vector3<f64>) -> Vector3<f64> {
    let aligned = if a.dot(&b) < 0.0 { -b } else { b };
    (a + aligned).normalize()
}

/// The distance between the plane of the flat face `a` and the parallel point, plane or edge `b`.
fn plane_distance(a: &Target, b: &Target) -> Option<f64> {
    let Target::Face(a) = a else {
        return None;
    };
    let (origin, normal) = plane(a)?;
    let parallel = |direction: Vector3<f64>| normal.cross(&direction).norm() < PARALLEL;
    let on_b = match b {
        Target::Point(at) => Vector3::from(*at),
        Target::Face(face) => {
            let (at, other) = plane(face)?;
            return parallel(other).then(|| (at - origin).dot(&common_normal(normal, other)).abs());
        }
        Target::Edge(edge) => {
            if let Some((start, end)) = line_ends(edge) {
                ((end - start).dot(&normal).abs() < PARALLEL * (end - start).norm())
                    .then_some((start + end) / 2.0)?
            } else {
                let (center, along) = axis(b)?;
                parallel(along).then_some(center)?
            }
        }
        // The plane is unbounded, so the Distance to it already is this.
        Target::Part(_) | Target::Plane(_) | Target::Thread(_) => return None,
    };
    Some((on_b - origin).dot(&normal).abs())
}

/// The distance from the axis of `a` to the axis, line, point or parallel flat face or plane `b`, with the
/// angle between two lines in degrees. Axes without a span have a distance only when parallel.
fn axis_distance(a: &Target, b: &Target) -> Option<(Option<f64>, Option<f64>)> {
    let (origin, along) = axis(a)?;
    let line = axis(b).or_else(|| match b {
        Target::Edge(edge) => {
            line_ends(edge).map(|(start, end)| (start, (end - start).normalize()))
        }
        _ => None,
    });
    if let Some((at, direction)) = line {
        let angle = along.angle(&direction).to_degrees();
        let distance = match span(a).zip(span(b)) {
            Some((first, second)) => Some(between_axes((first, along), (second, direction))),
            None => (along.cross(&direction).norm() < PARALLEL)
                .then(|| (at - origin).cross(&along).norm()),
        };
        return Some((distance, Some(angle.min(180.0 - angle))));
    }
    match b {
        Target::Point(at) => Some((
            Some((Vector3::from(*at) - origin).cross(&along).norm()),
            None,
        )),
        Target::Face(face) => {
            let (at, normal) = plane(face)?;
            (along.dot(&normal).abs() < PARALLEL)
                .then(|| (Some((origin - at).dot(&normal).abs()), None))
        }
        Target::Plane(frame) => (along.dot(&frame.normal).abs() < PARALLEL).then(|| {
            (
                Some((origin - frame.origin.coords).dot(&frame.normal).abs()),
                None,
            )
        }),
        Target::Edge(_) | Target::Part(_) | Target::Thread(_) => None,
    }
}

/// The part of the axis a cylindrical face covers, a circle edge's center or a straight edge.
fn span(target: &Target) -> Option<(Vector3<f64>, Vector3<f64>)> {
    match target {
        Target::Face(face) => {
            let span = face.cylinder_span()?;
            Some((Vector3::from(span.start), Vector3::from(span.end)))
        }
        Target::Thread(strips) => {
            let (origin, along) = axis(target)?;
            let spans = strips.iter().filter_map(Face::cylinder_span);
            let heights = spans
                .flat_map(|span| [span.start, span.end])
                .map(|end| (Vector3::from(end) - origin).dot(&along));
            let (low, high) = heights
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
                    (low.min(at), high.max(at))
                });
            Some((origin + along * low, origin + along * high))
        }
        Target::Edge(edge) => line_ends(edge).or_else(|| {
            let (center, _) = axis(target)?;
            Some((center, center))
        }),
        Target::Point(_) | Target::Part(_) | Target::Plane(_) => None,
    }
}

/// The distance between two axes along unit directions over their spans, measured where they come
/// closest inside both spans: the mean distance from each of those points to the other axis.
fn between_axes(
    ((first_start, first_end), first): ((Vector3<f64>, Vector3<f64>), Vector3<f64>),
    ((second_start, second_end), second): ((Vector3<f64>, Vector3<f64>), Vector3<f64>),
) -> f64 {
    // Below this every point of the spans is about as close, and the closest points are rounding.
    const ALIGNED: f64 = 1e-9;
    let first_middle = (first_start + first_end) / 2.0;
    let second_middle = (second_start + second_end) / 2.0;
    let offset = second_middle - first_middle;
    let normal = first.cross(&second);
    let (on_first, on_second) = if normal.norm() > ALIGNED {
        let both = first.dot(&second);
        let (first_along, second_along) = (first.dot(&offset), second.dot(&offset));
        let squared = normal.norm_squared();
        (
            both.mul_add(-second_along, first_along) / squared,
            both.mul_add(first_along, -second_along) / squared,
        )
    } else {
        (0.0, 0.0)
    };
    let clamp = |on: f64, start: Vector3<f64>, end: Vector3<f64>, along: Vector3<f64>| {
        let half = (end - start).dot(&along).abs() / 2.0;
        on.clamp(-half, half)
    };
    let on_first = first_middle + first * clamp(on_first, first_start, first_end, first);
    let on_second = second_middle + second * clamp(on_second, second_start, second_end, second);
    f64::midpoint(
        (on_first - second_middle).cross(&second).norm(),
        (on_second - first_middle).cross(&first).norm(),
    )
}

fn vector(point: &Point) -> Vector3<f64> {
    Vector3::new(point.x(), point.y(), point.z())
}

fn direction(direction: &Direction) -> Vector3<f64> {
    let (x, y, z) = direction.get_components();
    Vector3::new(x, y, z)
}

/// The distance between two parallel planes along the direction halfway between their normals, measured in the middle of their origins. Nothing for crossing ones.
fn planes_distance(a: &ResolvedFrame, b: &ResolvedFrame) -> Measurement {
    if a.normal.cross(&b.normal).norm() > PARALLEL {
        return Measurement::default();
    }
    // Intersect the same line with both planes, whichever was picked first.
    let normal = common_normal(a.normal, b.normal);
    let middle = Point3::from((a.origin.coords + b.origin.coords) * 0.5);
    let on = |plane: &ResolvedFrame| {
        let along = plane.normal.dot(&(middle - plane.origin)) / plane.normal.dot(&normal);
        middle - normal * along
    };
    let (on_a, on_b) = (on(a), on(b));
    let delta = on_b - on_a;
    Measurement {
        quantities: vec![
            Quantity::Distance(delta.norm()),
            Quantity::Components(delta.abs().into()),
        ],
        line: Some((on_a.into(), on_b.into())),
        failed: false,
    }
}

/// How far from its origin the one plane among two `targets` has to reach past everything of the
/// other, so the distance to a square of it is the plane's.
fn plane_reach(targets: &[Target]) -> Option<f64> {
    let ([Target::Plane(frame), other] | [other, Target::Plane(frame)]) = targets else {
        return None;
    };
    let corners: Vec<Point3<f64>> = match other {
        Target::Point(at) => vec![Point3::from(*at)],
        Target::Plane(_) => return None,
        other => {
            let (min, max) = other.shape(None)?.bounding_box()?;
            (0..8)
                .map(|i| {
                    let pick = |axis: usize| {
                        if i >> axis & 1 == 0 {
                            min[axis]
                        } else {
                            max[axis]
                        }
                    };
                    Point3::new(pick(0), pick(1), pick(2))
                })
                .collect()
        }
    };
    let farthest = corners
        .iter()
        .map(|c| (c - frame.origin).norm())
        .fold(0.0, f64::max);
    Some(farthest + 1.0)
}

/// The square on `frame` whose sides lie `half` from its origin.
fn plane_square(frame: &ResolvedFrame, half: f64) -> Option<Shape> {
    let points: Vec<Point> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .iter()
        .map(|(x, y)| frame.lift(Point2D::new(x * half, y * half)))
        .collect();
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&points[i], &points[(i + 1) % 4]).ok())
        .collect::<Option<_>>()?;
    let sides: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as &dyn AddableToWire).collect();
    let wire = Wire::new(&sides).ok()?;
    Some(Shape::from_face(&wire.face().ok()?))
}

fn line_ends(edge: &Edge) -> Option<(Vector3<f64>, Vector3<f64>)> {
    if !edge.is_line() {
        return None;
    }
    let (first, last) = edge.endpoints()?;
    Some((vector(&first.point()), vector(&last.point())))
}
