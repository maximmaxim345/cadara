//! The solid of a hole that is not round: a hexagon for a nut or a round with one flat for a shaft.

use super::{point3, WalkState};
use crate::built_model::HandleAnchor;
use crate::number::Number;
use crate::operation::hole::{Along, Hole, HoleKind};
use crate::operation::sketch::{Point2D, ResolvedFrame, SketchPlane};
use crate::operation::ModelingOperation;
use crate::persistent_data::Step;
use crate::snap::FaceNormal;
use crate::topo::name::{hole_section, NameTag, SubshapeKind, TopoName, TopoRef};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Unit, Vector2, Vector3};
use occara::geom;
use occara::shape::{AddableToWire, Edge, Face, OperationError, Shape, Wire};
use std::borrow::Cow;
use std::f64::consts::FRAC_PI_3;
use uuid::Uuid;

/// How much shorter than the longest edge of a face counts as equally long.
const AS_LONG: f64 = 1e-6;

/// The outward normals of the flats of `hole`, in the plane of its frame, the first one turned
/// by its angle from the direction it is lined up with. None for a round hole.
pub(super) fn flat_normals(hole: &Hole) -> Vec<Vector2<f64>> {
    match hole.kind {
        HoleKind::Hexagon { turn, .. } => (0..6)
            .map(|side| normal_at(hole, f64::from(side).mul_add(FRAC_PI_3, turn)))
            .collect(),
        HoleKind::DShaft { turn, .. } => vec![normal_at(hole, turn)],
        _ => Vec::new(),
    }
}

/// The outward normal of the first flat of `hole` turned by `turn` from the direction it is
/// lined up with.
fn normal_at(hole: &Hole, turn: f64) -> Vector2<f64> {
    let along = placed_along(hole);
    let (sin, cos) = turn.sin_cos();
    beside(along) * cos - along * sin
}

/// The unit direction stored with `hole`, the x axis without one.
fn placed_along(hole: &Hole) -> Vector2<f64> {
    hole.along
        .as_deref()
        .map(|along| along.direction)
        .and_then(|p| Vector2::new(p.x, p.y).try_normalize(1e-9))
        .unwrap_or_else(Vector2::x)
}

/// The unit direction in the plane of `frame` the straight `edge` of `face` runs in, with the face
/// on the left seen from outside, and its length there. `None` when it is no edge of `face`.
fn run_on(face: &Face, edge: &Edge, frame: &ResolvedFrame) -> Option<(Vector2<f64>, f64)> {
    let (start, end) = face.edge_ends(edge)?;
    Unit::try_new_and_get(flat(frame, &end.into()) - flat(frame, &start.into()), 1e-9)
        .map(|(along, length)| (along.into_inner(), length))
}

/// `p` in the plane of `frame`.
fn flat(frame: &ResolvedFrame, p: &Point3<f64>) -> Vector2<f64> {
    let p = frame.project(*p);
    Vector2::new(p.x, p.y)
}

/// `v` turned a quarter counterclockwise.
fn beside(v: Vector2<f64>) -> Vector2<f64> {
    Vector2::new(-v.y, v.x)
}

/// The solid of the pocket `hole` cuts at `center`, `length` deep along `direction`.
pub(super) fn solid(
    hole: &Hole,
    frame: &ResolvedFrame,
    center: Point2D,
    direction: Vector3<f64>,
    length: f64,
) -> Result<Shape, OperationError> {
    outline(hole, frame, center)
        .ok_or(OperationError::Invalid)?
        .extrude(&kernel_vector(direction * length))
}

/// The face the pocket `hole` leaves in the plane of `frame` at `center`. `None` for a round
/// hole and where the kernel fails.
pub(super) fn outline(hole: &Hole, frame: &ResolvedFrame, center: Point2D) -> Option<Face> {
    let normals = flat_normals(hole);
    let at =
        |offset: Vector2<f64>| frame.lift(Point2D::new(center.x + offset.x, center.y + offset.y));
    let wire = match hole.kind {
        HoleKind::Hexagon { width, .. } => {
            let half_side = width / 2.0 / 3.0_f64.sqrt();
            let corners: Vec<geom::Point> = normals
                .iter()
                .map(|normal| at(normal * (width / 2.0) + beside(*normal) * half_side))
                .collect();
            let sides: Vec<Edge> = corners
                .iter()
                .zip(corners.iter().cycle().skip(1))
                .map(|(from, to)| Edge::line(from, to).ok())
                .collect::<Option<_>>()?;
            let sides: Vec<&dyn AddableToWire> = sides
                .iter()
                .map(|side| side as &dyn AddableToWire)
                .collect();
            Wire::new(&sides).ok()?
        }
        HoleKind::DShaft { diameter, flat, .. } => {
            let (radius, normal) = (diameter / 2.0, *normals.first()?);
            let reach = flat - radius;
            let half_chord = ((radius - reach) * (radius + reach)).sqrt();
            let end = |side: f64| at(normal * reach + beside(normal) * (half_chord * side));
            let round = Edge::arc_of_circle(&end(1.0), &at(normal * -radius), &end(-1.0)).ok()?;
            let chord = Edge::line(&end(-1.0), &end(1.0)).ok()?;
            Wire::new(&[&round, &chord]).ok()?
        }
        _ => return None,
    };
    wire.face().ok()
}

fn kernel_vector(v: Vector3<f64>) -> geom::Vector {
    geom::Vector::new(v.x, v.y, v.z)
}

impl WalkState<'_> {
    /// `hole` with the direction the edge it lines up with has now in the plane of `frame`, the
    /// one it was placed in when that is gone, and whether it is.
    pub(super) fn lined_up<'h>(
        &self,
        hole: &'h Hole,
        frame: &ResolvedFrame,
    ) -> (Cow<'h, Hole>, bool) {
        let Some(edge) = hole.lined_up() else {
            return (Cow::Borrowed(hole), false);
        };
        let Some(along) = self.direction_of(edge, hole, frame) else {
            return (Cow::Borrowed(hole), true);
        };
        let mut hole = hole.clone();
        hole.along = Some(Box::new(Along {
            direction: Point2D::new(along.x, along.y),
            edge: None,
        }));
        (Cow::Owned(hole), false)
    }

    /// The unit direction of the straight `edge` in the plane of `frame`, with the face `hole` sits
    /// on or one level with it on the left.
    fn direction_of(
        &self,
        edge: &TopoRef,
        hole: &Hole,
        frame: &ResolvedFrame,
    ) -> Option<Vector2<f64>> {
        let mut pieces = self.names.resolve_all(edge);
        if pieces.is_empty() {
            // The pieces of an edge cut in two run the same way.
            let live = self.names.resolve_or_twins(&edge.name);
            pieces.extend(live.iter().map(|live| &live.shape));
        }
        let pieces: Vec<Edge> = pieces
            .iter()
            .filter_map(|piece| piece.as_edge())
            .filter(Edge::is_line)
            .collect();
        let under = self
            .plane_under(hole)
            .and_then(|plane| match plane.base() {
                SketchPlane::Face { reference, .. } => self.names.resolve_single(reference),
                _ => None,
            })
            .and_then(Shape::as_face);
        let left_of = |face: &Face| {
            let runs = pieces.iter().filter_map(|piece| run_on(face, piece, frame));
            runs.map(|(along, _)| along).next()
        };
        if let Some(along) = under.as_ref().and_then(left_of) {
            return Some(along);
        }
        let normal = under.as_ref().and_then(|face| FaceNormal::Outward.of(face));
        let level = |face: &Face| {
            let other = FaceNormal::Outward.of(face);
            normal
                .zip(other)
                .is_some_and(|(a, b)| a.dot(&b) > 1.0 - 1e-9)
        };
        self.body
            .faces()
            .filter(level)
            .find_map(|face| left_of(&face))
            .or_else(|| {
                let (start, end) = pieces.first()?.endpoints()?;
                let run = flat(frame, &point3(&end.point())) - flat(frame, &point3(&start.point()));
                let along = run.try_normalize(1e-9)?;
                let nearer = along.dot(&placed_along(hole)) >= 0.0;
                Some(if nearer { along } else { -along })
            })
    }

    /// The handles of the pocket `hole` at `center`: how far a D reaches to its flat and the turn.
    pub(super) fn pocket_handles(
        hole: &Hole,
        frame: &ResolvedFrame,
        center: Point2D,
    ) -> Vec<(Number, HandleAnchor)> {
        let top = point3(&frame.lift(center));
        let along = |v: Vector2<f64>| frame.x_axis * v.x + frame.y_axis * v.y;
        let coordinates = |p: Point3<f64>| [p.x, p.y, p.z];
        let mut handles = Vec::new();
        if let (HoleKind::DShaft { diameter, .. }, Some(normal)) =
            (hole.kind, flat_normals(hole).first())
        {
            let toward = along(*normal);
            handles.push((
                Number::AcrossFlat,
                HandleAnchor::Arrow {
                    origin: coordinates(top - toward * (diameter / 2.0)),
                    direction: toward.into(),
                },
            ));
        }
        handles.push((
            Number::Turn,
            HandleAnchor::Arc {
                origin: coordinates(top),
                axis: frame.normal.into(),
                from: coordinates(top + along(normal_at(hole, 0.0)) * hole.diameter()),
                both_ways: false,
                range: [-360.0, 360.0],
            },
        ));
        handles
    }

    /// The way the arrow of the width or diameter of `hole` points, half as long as it grows.
    pub(super) fn width_direction(hole: &Hole, frame: &ResolvedFrame) -> Vector3<f64> {
        let v = match (hole.kind, flat_normals(hole).first()) {
            (HoleKind::Hexagon { .. }, Some(normal)) => *normal,
            (_, Some(normal)) => beside(-normal),
            (_, None) => Vector2::x(),
        };
        (frame.x_axis * v.x + frame.y_axis * v.y) * 0.5
    }
}

/// Names the walls of the pocket `solid` cut at `center` by the flat they lie on, and its floor.
pub(super) fn names(
    step: Uuid,
    index: u32,
    hole: &Hole,
    solid: &Shape,
    frame: &ResolvedFrame,
    center: Point2D,
    direction: Vector3<f64>,
) -> NameRegistry {
    let top = point3(&frame.lift(center));
    let mut names = NameRegistry::default();
    let normals = flat_normals(hole);
    for face in solid.faces() {
        let Some(middle) = face.centroid().map(|c| point3(&c)) else {
            continue;
        };
        let level = face.surface().as_plane().map(|plane| {
            let (x, y, z) = plane.axis().get_components();
            Vector3::new(x, y, z).dot(&direction).abs() > 0.5
        });
        let tag = match level {
            None => NameTag::HoleWall {
                center: index,
                section: hole_section::BORE,
            },
            Some(true) if (middle - top).dot(&direction) > 1e-9 => NameTag::HoleFloor {
                center: index,
                section: hole_section::BORE,
            },
            Some(true) => continue,
            Some(false) => {
                let off = middle - top;
                let off = Vector2::new(off.dot(&frame.x_axis), off.dot(&frame.y_axis));
                let side = (0..)
                    .zip(&normals)
                    .max_by(|(_, a), (_, b)| a.dot(&off).total_cmp(&b.dot(&off)))
                    .map_or(0, |(side, _)| side);
                NameTag::HoleWall {
                    center: index,
                    section: hole_section::FLAT + side,
                }
            }
        };
        names.insert(
            TopoName {
                step,
                kind: SubshapeKind::Face,
                tag,
                parents: vec![],
            },
            Shape::from_face(&face),
        );
    }
    names
}

/// Names the walls of the `prism` the pocket `hole` cuts, like [`names`] without a floor.
pub(super) fn wall_names(
    (step, index, hole, prism): (Uuid, u32, &Hole, &Shape),
    frame: &ResolvedFrame,
    center: Point2D,
    direction: Vector3<f64>,
) -> NameRegistry {
    let mut walls = NameRegistry::default();
    let names = names(step, index, hole, prism, frame, center, direction);
    for (name, live) in names.entries() {
        if matches!(name.tag, NameTag::HoleWall { .. }) {
            for live in live.iter() {
                walls.insert(TopoName::clone(name), live.shape.clone());
            }
        }
    }
    walls
}

/// The longest straight edge of the flat `face` and its direction in the plane of `frame`, with the
/// face on the left seen from outside, of equally long ones the one nearest the x axis. `None` for
/// a face without a straight edge.
pub fn longest_edge(
    names: &NameRegistry,
    face: &TopoRef,
    frame: &ResolvedFrame,
) -> Option<(Edge, Point2D)> {
    let face = names.resolve_single(face)?.as_face()?;
    let edges: Vec<(f64, Vector2<f64>, Edge)> = face
        .edges()
        .filter(Edge::is_line)
        .filter_map(|edge| {
            let (along, length) = run_on(&face, &edge, frame)?;
            Some((length, along, edge))
        })
        .collect();
    let longest = edges.iter().map(|(length, ..)| *length).reduce(f64::max)?;
    edges
        .into_iter()
        .filter(|(length, ..)| *length >= longest * (1.0 - AS_LONG))
        .map(|(_, along, edge)| (edge, along))
        .reduce(|a, b| {
            let nearer = b.1.x > a.1.x + AS_LONG;
            let as_near = b.1.x > a.1.x - AS_LONG;
            if nearer || (as_near && b.1.y > a.1.y + AS_LONG) {
                b
            } else {
                a
            }
        })
        // Adding 0 leaves no -0 to save.
        .map(|(edge, along)| (edge, Point2D::new(along.x + 0.0, along.y + 0.0)))
}

/// The face `hole` sits on, directly or through its sketch among `steps`.
pub fn face_under<'a>(hole: &'a Hole, steps: &'a [Step]) -> Option<&'a TopoRef> {
    let plane = match &hole.points {
        None => &hole.plane,
        Some(points) => steps
            .iter()
            .find(|step| step.id == points.sketch)
            .and_then(|step| match &step.operation {
                ModelingOperation::Sketch(sketch) => Some(&sketch.plane),
                _ => None,
            })?,
    };
    match plane.base() {
        SketchPlane::Face { reference, .. } => Some(reference),
        _ => None,
    }
}
