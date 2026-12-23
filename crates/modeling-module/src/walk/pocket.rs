//! The solid of a hole that is not round: a hexagon for a nut or a round with one flat for a shaft.

use super::{point3, WalkState};
use crate::built_model::HandleAnchor;
use crate::number::Number;
use crate::operation::hole::{Hole, HoleKind};
use crate::operation::sketch::{Point2D, ResolvedFrame, SketchPlane};
use crate::operation::ModelingOperation;
use crate::persistent_data::Step;
use crate::topo::name::{hole_section, NameTag, SubshapeKind, TopoName, TopoRef};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector2, Vector3};
use occara::geom;
use occara::shape::{AddableToWire, Edge, Face, OperationError, Shape, Wire};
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
    let along = hole
        .along
        .as_deref()
        .and_then(|p| Vector2::new(p.x, p.y).try_normalize(1e-9))
        .unwrap_or_else(Vector2::x);
    let (sin, cos) = turn.sin_cos();
    beside(along) * cos - along * sin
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
fn outline(hole: &Hole, frame: &ResolvedFrame, center: Point2D) -> Option<Face> {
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

/// The direction of the longest straight edge of the flat `face` in the plane of `frame`, of
/// equally long ones the one nearest the x axis. `None` for a face without a straight edge.
pub fn longest_edge(
    names: &NameRegistry,
    face: &TopoRef,
    frame: &ResolvedFrame,
) -> Option<Point2D> {
    let flat = |p: &Point3<f64>| {
        let p = frame.project(*p);
        Vector2::new(p.x, p.y)
    };
    let edges: Vec<(f64, Vector2<f64>)> = names
        .resolve_single(face)?
        .as_face()?
        .edges()
        .filter(Edge::is_line)
        .filter_map(|edge| {
            let (start, end) = edge.endpoints()?;
            let run = flat(&point3(&end.point())) - flat(&point3(&start.point()));
            let along = run.try_normalize(1e-9)?;
            // Both ways along an edge are the same edge.
            let forward = along.x > AS_LONG || (along.x > -AS_LONG && along.y > 0.0);
            Some((run.norm(), if forward { along } else { -along }))
        })
        .collect();
    let longest = edges.iter().map(|(length, _)| *length).reduce(f64::max)?;
    edges
        .iter()
        .filter(|(length, _)| *length >= longest * (1.0 - AS_LONG))
        .map(|(_, along)| *along)
        .reduce(|a, b| if b.x > a.x + AS_LONG { b } else { a })
        // Adding 0 leaves no -0 to save.
        .map(|along| Point2D::new(along.x + 0.0, along.y + 0.0))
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
