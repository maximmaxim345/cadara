//! Frames of joint snaps, resolved against a part's names in the part's frame.

use crate::operation::pattern::WorldAxis;
use crate::topo::name::TopoRef;
use crate::topo::registry::NameRegistry;
use nalgebra::{Isometry3, Point3, Rotation3, Translation3, UnitQuaternion, Vector3};
use occara::shape::{Edge, Face, Shape};
use serde::{Deserialize, Serialize};

/// A point with a full frame on a part. References on an instance use its
/// source's names and frame.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SnapGeometry {
    /// Centroid of a planar face's outer loop, holes ignored, Z along its outward normal.
    FaceCenter(TopoRef),
    /// Center of a circular edge.
    CircleCenter(TopoRef),
    /// Middle of a cylindrical or conical face's axis, Z along the axis.
    CylinderAxis(TopoRef),
    /// The end of a cylindrical face at its closed circular edge `rim`, Z along the normal of
    /// the flat face across the rim, else along the axis away from the face.
    CylinderEnd { face: Box<TopoRef>, rim: TopoRef },
    /// Middle of a straight edge, X into `on` across the edge.
    EdgeMidpoint(TopoRef),
    /// A vertex of `edge`, straight or curved, X into `on` across the edge.
    Vertex { vertex: Box<TopoRef>, edge: TopoRef },
    /// The part's origin, Z along one of its axes.
    Origin { axis: WorldAxis },
}

impl SnapGeometry {
    /// Where on its part the snap sits, as pick fields name it.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::FaceCenter(_) => "face center",
            Self::CircleCenter(_) => "circle center",
            Self::EdgeMidpoint(_) => "edge midpoint",
            Self::CylinderAxis(_) => "cylinder axis",
            Self::CylinderEnd { .. } => "cylinder end",
            Self::Vertex { .. } => "corner",
            Self::Origin { .. } => "origin",
        }
    }

    /// The subshapes the snap names on its part.
    #[must_use]
    pub fn references(&self) -> Vec<&TopoRef> {
        match self {
            Self::FaceCenter(r)
            | Self::CircleCenter(r)
            | Self::CylinderAxis(r)
            | Self::EdgeMidpoint(r) => {
                vec![r]
            }
            Self::CylinderEnd { face, rim } => vec![&**face, rim],
            Self::Vertex { vertex, edge } => vec![&**vertex, edge],
            Self::Origin { .. } => vec![],
        }
    }

    /// The same references as [`SnapGeometry::references`], mutable.
    pub(crate) fn references_mut(&mut self) -> Vec<&mut TopoRef> {
        match self {
            Self::FaceCenter(r)
            | Self::CircleCenter(r)
            | Self::CylinderAxis(r)
            | Self::EdgeMidpoint(r) => vec![r],
            Self::CylinderEnd { face, rim } => vec![&mut **face, rim],
            Self::Vertex { vertex, edge } => vec![&mut **vertex, edge],
            Self::Origin { .. } => vec![],
        }
    }
}

/// Why a snap has no frame.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, thiserror::Error,
)]
pub enum SnapError {
    #[error("The face this joint used is no longer in the part. Pick the snap again.")]
    FaceGone,
    #[error("The edge this joint used is no longer in the part. Pick the snap again.")]
    EdgeGone,
    #[error("The vertex this joint used is no longer in the part. Pick the snap again.")]
    VertexGone,
    #[error("A face snap needs a flat face. Pick another snap.")]
    NotPlanar,
    #[error("A circle snap needs a circular edge. Pick another snap.")]
    NotCircular,
    #[error("An axis snap needs a cylindrical or conical face. Pick another snap.")]
    NotCylindrical,
    #[error("A cylinder end needs a cylindrical face. Pick another snap.")]
    NotCylinder,
    #[error("An edge snap needs a straight edge. Pick another snap.")]
    NotStraight,
    #[error("An edge snap needs the face it was picked on. Pick the snap again.")]
    NoFace,
    #[error("The edge this joint used no longer touches its face. Pick the snap again.")]
    NotTouching,
    #[error("The face this joint used has no direction at the snap. Pick another snap.")]
    NoNormal,
}

/// A frame at `origin` with Z along `z` and X along `x`, which must be across `z`.
fn frame_from(origin: Point3<f64>, z: Vector3<f64>, x: Vector3<f64>) -> Isometry3<f64> {
    let (z, x) = (z.normalize(), x.normalize());
    let rotation = Rotation3::from_basis_unchecked(&[x, z.cross(&x), z]);
    Isometry3::from_parts(
        Translation3::from(origin.coords),
        UnitQuaternion::from_rotation_matrix(&rotation),
    )
}

/// A frame at `origin` with Z along `z` and X along the part's X axis laid across it.
fn frame(origin: Point3<f64>, z: Vector3<f64>) -> Isometry3<f64> {
    let z = z.normalize();
    frame_from(origin, z, across(z))
}

/// The part's X axis laid across the unit vector `z`, its Y axis where `z` runs close to X.
pub(crate) fn across(z: Vector3<f64>) -> Vector3<f64> {
    let reference = if z.x.abs() > 0.9 {
        Vector3::y()
    } else {
        Vector3::x()
    };
    reference - z * reference.dot(&z)
}

fn point(p: &occara::geom::Point) -> Point3<f64> {
    Point3::new(p.x(), p.y(), p.z())
}

fn vector(d: &occara::geom::Direction) -> Vector3<f64> {
    let (x, y, z) = d.get_components();
    Vector3::new(x, y, z)
}

/// `direction` turned to the part's +Z side, else +Y, else +X, so how the kernel built a curve or surface never flips it.
pub(crate) fn upward(direction: Vector3<f64>) -> Vector3<f64> {
    let leading = [direction.z, direction.y, direction.x]
        .into_iter()
        .find(|c| c.abs() > 1e-9)
        .unwrap_or(1.0);
    direction * leading.signum()
}

/// Which normal of a planar face a reference to it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceNormal {
    /// The plane's axis turned by the face's orientation, into the material on a left-handed
    /// plane, which references saved before [`FaceNormal::Outward`] read.
    Axis,
    /// Out of the material.
    Outward,
}

impl FaceNormal {
    /// [`FaceNormal::Outward`] for a reference marked `oriented`, else [`FaceNormal::Axis`].
    #[must_use]
    pub const fn new(oriented: bool) -> Self {
        if oriented {
            Self::Outward
        } else {
            Self::Axis
        }
    }

    /// The normal of the planar `face`, `None` for curved faces.
    #[must_use]
    pub fn of(self, face: &Face) -> Option<Vector3<f64>> {
        let plane = face.surface().as_plane()?;
        let normal = match self {
            Self::Axis => plane.axis(),
            Self::Outward => plane.surface_normal(),
        };
        Some(vector(&normal) * if face.is_reversed() { -1.0 } else { 1.0 })
    }
}

/// The centroid of the area inside a planar face's outer loop, so holes never move it.
#[must_use]
pub fn face_center(face: &Face) -> Option<Point3<f64>> {
    Some(point(&face.outer_centroid()?))
}

/// Where a cylinder ends at one of its rims.
struct RimEnd {
    at: Point3<f64>,
    /// Out of the material.
    out: Vector3<f64>,
    /// `out` is the normal of a flat face across the rim.
    flat: bool,
    /// `out` points away from the cylinder, so no face closes it there.
    open: bool,
    boss: bool,
}

/// The end of the cylindrical `face` at its circular edge `rim`.
fn rim_end(
    shape: &Shape,
    face: &Face,
    rim: &Edge,
    normal: FaceNormal,
) -> Result<RimEnd, SnapError> {
    let span = face.cylinder_span().ok_or(SnapError::NotCylinder)?;
    let at = point(&rim.circle_axis().ok_or(SnapError::NotCircular)?.location());
    let own = Shape::from_edge(rim);
    let bounds = |f: &Face| f.edges().any(|e| Shape::from_edge(&e).is_same(&own));
    if !bounds(face) {
        return Err(SnapError::NotTouching);
    }
    let (start, end) = (Point3::from(span.start), Point3::from(span.end));
    let away = at - (start + (end - start) / 2.0);
    let itself = Shape::from_face(face);
    let flat = shape
        .faces()
        .filter(|f| !Shape::from_face(f).is_same(&itself) && bounds(f))
        .find_map(|f| normal.of(&f))
        .filter(|normal| normal.dot(&away.normalize()).abs() > 1.0 - 1e-9);
    let out = flat.unwrap_or(away);
    Ok(RimEnd {
        at,
        out,
        flat: flat.is_some(),
        open: out.dot(&away) > 0.0,
        boss: span.boss,
    })
}

/// How much wider than its hole, relative to the hole's radius, a boss may be and still seat.
pub const FIT_TOLERANCE: f64 = 1e-6;

/// An open end of a cylinder a cylinder end snap sits on, see [`open_cylinder_end`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpenEnd {
    /// The material lies inside the cylinder, a pin rather than a hole.
    pub boss: bool,
    pub radius: f64,
}

impl OpenEnd {
    /// Whether one of the two ends is a boss and the other a hole at least as wide, so the boss
    /// seats in the hole. Saved joints and saved Aligns both land by this rule.
    #[must_use]
    pub fn seats(self, other: Self) -> bool {
        let (boss, hole) = match (self.boss, other.boss) {
            (true, false) => (self, other),
            (false, true) => (other, self),
            _ => return false,
        };
        boss.radius <= hole.radius * (1.0 + FIT_TOLERANCE)
    }
}

/// What a dialog says beside Flip about two picks with a cylinder end among them.
#[must_use]
pub const fn seat_note(seated: bool) -> &'static str {
    if seated {
        "Seated in the hole"
    } else {
        "Not seated in a hole"
    }
}

/// The open end a cylinder end snap `at` sits on, `None` for other snaps, a closed end or one
/// that doesn't resolve.
#[must_use]
pub fn open_cylinder_end(
    names: &NameRegistry,
    shape: &Shape,
    at: &SnapGeometry,
    normal: FaceNormal,
) -> Option<OpenEnd> {
    let SnapGeometry::CylinderEnd { face, rim } = at else {
        return None;
    };
    let face = face_of(names, shape, face).ok()?;
    let rim = names.resolve_single(rim).and_then(Shape::as_edge)?;
    let end = rim_end(shape, &face, &rim, normal).ok()?;
    end.open.then_some(OpenEnd {
        boss: end.boss,
        radius: face.cylinder_radius()?,
    })
}

/// The middle of the axis `faces` share, and its direction, `None` without faces or for ones that have no axis.
#[must_use]
pub fn axis_around(faces: &[Face]) -> Option<(Point3<f64>, Vector3<f64>)> {
    let first = faces.first()?;
    let axis = first.revolution_axis()?;
    let (at, along) = (point(&axis.location()), vector(&axis.direction()));
    if faces.len() == 1 {
        return Some((at, along));
    }
    let spans = faces.iter().filter_map(Face::cylinder_span);
    let ends = spans.flat_map(|span| [span.start, span.end].map(Point3::from));
    let (low, high) = ends
        .map(|end| (end - at).dot(&along))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), end| {
            (low.min(end), high.max(end))
        });
    Some((at + along * f64::midpoint(low, high), along))
}

/// The face `reference` names on `shape`, oriented as the part uses it.
fn face_of(names: &NameRegistry, shape: &Shape, reference: &TopoRef) -> Result<Face, SnapError> {
    let resolved = names.resolve_single(reference).ok_or(SnapError::FaceGone)?;
    shape
        .faces()
        .find(|f| Shape::from_face(f).is_same(resolved))
        .ok_or(SnapError::FaceGone)
}

/// A cylindrical or conical face with the line through its middle.
struct RoundWall {
    face: Face,
    middle: Point3<f64>,
    along: Vector3<f64>,
}

impl RoundWall {
    fn of(names: &NameRegistry, shape: &Shape, reference: &TopoRef) -> Result<Self, SnapError> {
        let face = face_of(names, shape, reference)?;
        let axis = face.revolution_axis().ok_or(SnapError::NotCylindrical)?;
        Ok(Self {
            middle: point(&axis.location()),
            along: vector(&axis.direction()),
            face,
        })
    }

    /// The edges running around the wall, without its seam and other lines along it.
    fn rims(&self) -> impl Iterator<Item = Shape> + '_ {
        self.face
            .edges()
            .filter(|edge| !edge.is_line() && !self.face.is_seam(edge))
            .map(|edge| Shape::from_edge(&edge))
    }

    /// The side of the middle `other` lies on, 1.0 along the kernel's axis and -1.0 against it: a
    /// rim, or a face by the rims it shares with the wall, else by where its plane meets the axis.
    /// `None` when that is no single side.
    fn side_of(&self, other: &Shape) -> Option<f64> {
        let side = |t: f64| (t.abs() > 1e-6).then(|| t.signum());
        let rim_side = |rim: &Shape| {
            let center = point(&rim.as_edge()?.centroid()?);
            side((center - self.middle).dot(&self.along))
        };
        let Some(face) = other.as_face() else {
            return rim_side(other);
        };
        let shared = |rim: &Shape| face.edges().any(|e| Shape::from_edge(&e).is_same(rim));
        let mut sides = self.rims().filter(shared).filter_map(|rim| rim_side(&rim));
        if let Some(first) = sides.next() {
            return sides.all(|s| s * first > 0.0).then_some(first);
        }
        let normal = FaceNormal::Outward.of(&face)?;
        let slope = normal.dot(&self.along);
        let ahead = (face_center(&face)? - self.middle).dot(&normal);
        (slope.abs() > 0.1).then(|| side(ahead / slope)).flatten()
    }
}

/// What the axis of the round face `reference` points to in an Align: the face across one of its
/// rims, or the rim where one face lies across both. An older face goes first, since how a wall is
/// made changes the faces and edges of its own step, then an open end, then the kernel's direction.
pub(crate) fn axis_end(
    names: &NameRegistry,
    shape: &Shape,
    reference: &TopoRef,
) -> Option<TopoRef> {
    let wall = RoundWall::of(names, shape, reference).ok()?;
    let itself = Shape::from_face(&wall.face);
    let age = |r: &TopoRef| {
        names
            .entries()
            .iter()
            .position(|(name, _)| **name == r.name)
    };
    let own_age = age(reference);
    wall.rims()
        .filter_map(|rim| {
            let across = shape.faces().find(|f| {
                !Shape::from_face(f).is_same(&itself)
                    && f.edges().any(|e| Shape::from_edge(&e).is_same(&rim))
            })?;
            let face = Shape::from_face(&across);
            let (end, side) = match wall.side_of(&face) {
                Some(side) => (face, side),
                None => (rim.clone(), wall.side_of(&rim)?),
            };
            let end = names.reference(&end, shape)?;
            let older = end.name.step != reference.name.step && age(&end) < own_age;
            let closed = FaceNormal::Outward
                .of(&across)
                .is_some_and(|out| out.dot(&wall.along) * side < 0.0);
            Some(((!older, closed, side < 0.0), end))
        })
        .min_by(|(a, x), (b, y)| a.cmp(b).then_with(|| x.name.cmp(&y.name)))
        .map(|(_, end)| end)
}

/// The frame of a [`SnapGeometry::CylinderAxis`] in an Align, Z toward `end` from [`axis_end`],
/// and whether `end` is gone. Without it Z runs as the kernel's axis, which turns with the body
/// but also when its wall is made another way.
///
/// # Errors
/// Returns [`SnapError`] when the face is gone or not round.
pub(crate) fn body_axis_frame(
    names: &NameRegistry,
    shape: &Shape,
    reference: &TopoRef,
    end: Option<&TopoRef>,
) -> Result<(Isometry3<f64>, bool), SnapError> {
    let wall = RoundWall::of(names, shape, reference)?;
    let side = end.map(|end| wall.side_of(names.resolve_single(end)?));
    let z = wall.along * side.flatten().unwrap_or(1.0);
    Ok((frame(wall.middle, z), side == Some(None)))
}

/// The frame of a snap on the straight edge `edge` at `origin`, Z out of
/// `on` there and X across the edge into `on`.
fn across_edge(
    names: &NameRegistry,
    shape: &Shape,
    edge: &TopoRef,
    on: Option<&TopoRef>,
    origin: impl FnOnce([Point3<f64>; 2]) -> Result<Point3<f64>, SnapError>,
) -> Result<Isometry3<f64>, SnapError> {
    let resolved = names.resolve_single(edge).ok_or(SnapError::EdgeGone)?;
    let edge = resolved.as_edge().ok_or(SnapError::EdgeGone)?;
    if !edge.is_line() {
        return Err(SnapError::NotStraight);
    }
    let face = face_of(names, shape, on.ok_or(SnapError::NoFace)?)?;
    let (start, end) = face.edge_ends(&edge).ok_or(SnapError::NotTouching)?;
    let ends = [Point3::from(start), Point3::from(end)];
    let origin = origin(ends)?;
    let at = occara::geom::Point::new(origin.x, origin.y, origin.z);
    let z = vector(&face.normal_at(&at).ok_or(SnapError::NoNormal)?);
    let into = z.cross(&(ends[1] - ends[0]));
    Ok(frame_from(origin, z, into))
}

/// The flat face normal at the circle `edge`: of `on` when it is flat, else of the first flat
/// face the edge bounds.
fn circle_normal(
    names: &NameRegistry,
    shape: &Shape,
    edge: &Shape,
    on: Option<&TopoRef>,
    normal: FaceNormal,
) -> Result<Option<Vector3<f64>>, SnapError> {
    let picked = match on {
        Some(on) => normal.of(&face_of(names, shape, on)?),
        None => None,
    };
    Ok(picked.or_else(|| {
        shape
            .faces()
            .filter(|f| f.edges().any(|e| Shape::from_edge(&e).is_same(edge)))
            .find_map(|f| normal.of(&f))
    }))
}

/// The way out of the material at the flat face a face, circle or cylinder end snap sits on.
///
/// It is in the part's frame, whatever normal the [`frame_at`] of the snap reads. `None` for
/// other snaps, and where no flat face is or `at` doesn't resolve.
#[must_use]
pub fn way_out(
    names: &NameRegistry,
    shape: &Shape,
    at: &SnapGeometry,
    on: Option<&TopoRef>,
) -> Option<Vector3<f64>> {
    let normal = FaceNormal::Outward;
    match at {
        SnapGeometry::FaceCenter(face) => normal.of(&face_of(names, shape, face).ok()?),
        SnapGeometry::CircleCenter(edge) => {
            let edge = names.resolve_single(edge)?;
            circle_normal(names, shape, edge, on, normal).ok()?
        }
        SnapGeometry::CylinderEnd { face, rim } => {
            let face = face_of(names, shape, face).ok()?;
            let rim = names.resolve_single(rim).and_then(Shape::as_edge)?;
            let end = rim_end(shape, &face, &rim, normal).ok()?;
            end.flat.then_some(end.out)
        }
        SnapGeometry::CylinderAxis(_)
        | SnapGeometry::EdgeMidpoint(_)
        | SnapGeometry::Vertex { .. }
        | SnapGeometry::Origin { .. } => None,
    }
}

/// The frame at `at` on the part `shape`, named by `names`, in the part's
/// frame. `on` is the face an edge, vertex or circle snap was picked from, and `face_normal`
/// the normal its planar faces read.
///
/// # Errors
/// Returns [`SnapError`] when the geometry is gone or has the wrong shape.
pub fn frame_at(
    names: &NameRegistry,
    shape: &Shape,
    at: &SnapGeometry,
    on: Option<&TopoRef>,
    face_normal: FaceNormal,
) -> Result<Isometry3<f64>, SnapError> {
    match at {
        SnapGeometry::FaceCenter(reference) => {
            let face = face_of(names, shape, reference)?;
            let normal = face_normal.of(&face).ok_or(SnapError::NotPlanar)?;
            Ok(frame(
                face_center(&face).ok_or(SnapError::FaceGone)?,
                normal,
            ))
        }
        SnapGeometry::CircleCenter(reference) => {
            let edge = names.resolve_single(reference).ok_or(SnapError::EdgeGone)?;
            let axis = edge
                .as_edge()
                .ok_or(SnapError::EdgeGone)?
                .circle_axis()
                .ok_or(SnapError::NotCircular)?;
            let normal = circle_normal(names, shape, edge, on, face_normal)?
                .unwrap_or_else(|| vector(&axis.direction()));
            Ok(frame(point(&axis.location()), normal))
        }
        SnapGeometry::CylinderAxis(reference) => {
            let faces = names.faces_around_axis(reference);
            let gone = |face: &Face| {
                let face = Shape::from_face(face);
                shape.faces().all(|f| !Shape::from_face(&f).is_same(&face))
            };
            if faces.first().is_none_or(gone) {
                return Err(SnapError::FaceGone);
            }
            let (at, along) = axis_around(&faces).ok_or(SnapError::NotCylindrical)?;
            Ok(frame(at, upward(along)))
        }
        SnapGeometry::CylinderEnd { face, rim } => {
            let face = face_of(names, shape, face)?;
            let rim = names
                .resolve_single(rim)
                .and_then(Shape::as_edge)
                .ok_or(SnapError::EdgeGone)?;
            let end = rim_end(shape, &face, &rim, face_normal)?;
            Ok(frame(end.at, end.out))
        }
        SnapGeometry::EdgeMidpoint(edge) => {
            across_edge(names, shape, edge, on, |[a, b]| Ok(a + (b - a) / 2.0))
        }
        SnapGeometry::Vertex { vertex, edge } => {
            let resolve = || {
                names
                    .resolve_single(vertex)
                    .and_then(Shape::as_vertex)
                    .ok_or(SnapError::VertexGone)
            };
            let curve = names
                .resolve_single(edge)
                .and_then(Shape::as_edge)
                .ok_or(SnapError::EdgeGone)?;
            if curve.is_line() {
                return across_edge(names, shape, edge, on, |_| Ok(point(&resolve()?.point())));
            }
            let vertex = resolve()?;
            let face = face_of(names, shape, on.ok_or(SnapError::NoFace)?)?;
            let along = face
                .edge_tangent(&curve, &vertex)
                .ok_or(SnapError::NotTouching)?;
            let z = vector(&face.normal_at(&vertex.point()).ok_or(SnapError::NoNormal)?);
            Ok(frame_from(
                point(&vertex.point()),
                z,
                z.cross(&Vector3::from(along)),
            ))
        }
        SnapGeometry::Origin { axis } => Ok(frame(Point3::origin(), axis.direction())),
    }
}
