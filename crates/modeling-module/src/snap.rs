//! Frames of joint snaps, resolved against a part's names in the part's frame.

use crate::operation::pattern::WorldAxis;
use crate::topo::name::{RefSelector, SubshapeKind, TopoRef};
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

    /// The snap with each subshape it names replaced by `f` of it.
    #[must_use]
    fn map(&self, f: impl Fn(&TopoRef) -> TopoRef) -> Self {
        match self {
            Self::FaceCenter(r) => Self::FaceCenter(f(r)),
            Self::CircleCenter(r) => Self::CircleCenter(f(r)),
            Self::CylinderAxis(r) => Self::CylinderAxis(f(r)),
            Self::EdgeMidpoint(r) => Self::EdgeMidpoint(f(r)),
            Self::CylinderEnd { face, rim } => Self::CylinderEnd {
                face: Box::new(f(face)),
                rim: f(rim),
            },
            Self::Vertex { vertex, edge } => Self::Vertex {
                vertex: Box::new(f(vertex)),
                edge: f(edge),
            },
            Self::Origin { axis } => Self::Origin { axis: *axis },
        }
    }
}

/// The subshapes a snap uses. Two it names that were found in several pieces are the first ones
/// that touch, each in the order of [`NameRegistry::resolve_pieces`], the nearest one first.
#[derive(Clone, Copy, Default)]
struct Used<'a> {
    face: Option<&'a Shape>,
    edge: Option<&'a Shape>,
    vertex: Option<&'a Shape>,
}

impl<'a> Used<'a> {
    /// What the snap `at`, picked from the face `on`, uses of the part `names` names.
    fn of(names: &'a NameRegistry, at: &SnapGeometry, on: Option<&TopoRef>) -> Self {
        let pieces = |r: &TopoRef| names.resolve_pieces(r);
        let meeting = |part: &TopoRef, whole: Option<&TopoRef>| {
            let placed = |r: &TopoRef| matches!(r.selector, RefSelector::Near(_));
            // One saved without its place keeps what it was repaired to, also when that is apart.
            let apart = !placed(part) && !whole.is_some_and(placed);
            meeting(&pieces(part), &whole.map_or_default(pieces), apart)
        };
        match at {
            SnapGeometry::FaceCenter(r) | SnapGeometry::CylinderAxis(r) => Self {
                face: pieces(r).first().copied(),
                ..Self::default()
            },
            SnapGeometry::CircleCenter(r) | SnapGeometry::EdgeMidpoint(r) => {
                let (edge, face) = meeting(r, on);
                Self {
                    face,
                    edge,
                    vertex: None,
                }
            }
            SnapGeometry::CylinderEnd { face, rim } => {
                let (edge, face) = meeting(rim, Some(face));
                Self {
                    face,
                    edge,
                    vertex: None,
                }
            }
            SnapGeometry::Vertex { vertex, edge } => {
                let (vertex, edge) = meeting(vertex, Some(edge));
                let on = on.map_or_default(pieces);
                let (_, face) = self::meeting(edge.as_slice(), &on, true);
                Self { face, edge, vertex }
            }
            SnapGeometry::Origin { .. } => Self::default(),
        }
    }

    const fn of_kind(&self, kind: SubshapeKind) -> Option<&'a Shape> {
        match kind {
            SubshapeKind::Face => self.face,
            SubshapeKind::Edge => self.edge,
            SubshapeKind::Vertex => self.vertex,
        }
    }
}

/// The first of `parts` that bounds one of `wholes` and that one. When none does, only the first
/// whole, and the first part too when they may lie `apart` or one of the two is gone.
fn meeting<'a>(
    parts: &[&'a Shape],
    wholes: &[&'a Shape],
    apart: bool,
) -> (Option<&'a Shape>, Option<&'a Shape>) {
    let bounds = |part: &Shape, whole: &Shape| {
        if part.as_vertex().is_some() {
            whole
                .vertices()
                .any(|v| Shape::from_vertex(&v).is_same(part))
        } else {
            whole.edges().any(|e| Shape::from_edge(&e).is_same(part))
        }
    };
    let pairs = parts
        .iter()
        .flat_map(|p| wholes.iter().map(move |w| (*p, *w)));
    let mut touching = pairs.filter(|(part, whole)| bounds(part, whole));
    touching.next().map_or_else(
        || {
            let part = parts.first().filter(|_| apart || wholes.is_empty());
            (part.copied(), wholes.first().copied())
        },
        |(part, whole)| (Some(part), Some(whole)),
    )
}

/// The snap `at`, picked from the face `on`, with a new name for each subshape the part `shape`
/// repaired, so it names what it uses.
#[must_use]
pub fn settled(
    names: &NameRegistry,
    shape: &Shape,
    at: &SnapGeometry,
    on: Option<&TopoRef>,
) -> (SnapGeometry, Option<TopoRef>) {
    let used = Used::of(names, at, on);
    let settle = |r: &TopoRef| {
        let found = used.of_kind(r.name.kind).filter(|_| names.is_gone(r));
        let renamed = found.and_then(|sub| names.reference(sub, shape));
        renamed.unwrap_or_else(|| r.clone())
    };
    (at.map(settle), on.map(settle))
}

/// The snap `at`, picked from the face `on`, with what it uses named and placed as the part
/// `shape` has it now, so a later repair holds to where it lies.
#[must_use]
pub fn picked_in(
    names: &NameRegistry,
    shape: &Shape,
    at: &SnapGeometry,
    on: Option<&TopoRef>,
) -> (SnapGeometry, Option<TopoRef>) {
    let used = Used::of(names, at, on);
    let around = names.neighbors(shape);
    let pick = |r: &TopoRef| {
        used.of_kind(r.name.kind)
            .and_then(|sub| Some(around.placed(around.reference(sub)?, sub)))
            .unwrap_or_else(|| r.clone())
    };
    (at.map(pick), on.map(pick))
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
    let reference = if z.x.abs() > 0.9 {
        Vector3::y()
    } else {
        Vector3::x()
    };
    frame_from(origin, z, reference - z * reference.dot(&z))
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

/// An open end of a cylinder a cylinder end snap sits on, see [`open_cylinder_end`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpenEnd {
    /// The material lies inside the cylinder, a pin rather than a hole.
    pub boss: bool,
    pub radius: f64,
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
    if !matches!(at, SnapGeometry::CylinderEnd { .. }) {
        return None;
    }
    let used = Used::of(names, at, None);
    let face = face_in(shape, used.face).ok()?;
    let rim = used.edge.and_then(Shape::as_edge)?;
    let end = rim_end(shape, &face, &rim, normal).ok()?;
    end.open.then_some(OpenEnd {
        boss: end.boss,
        radius: face.cylinder_radius()?,
    })
}

/// The face `found` of `shape`, oriented as the part uses it.
fn face_in(shape: &Shape, found: Option<&Shape>) -> Result<Face, SnapError> {
    let found = found.ok_or(SnapError::FaceGone)?;
    shape
        .faces()
        .find(|f| Shape::from_face(f).is_same(found))
        .ok_or(SnapError::FaceGone)
}

/// The frame of a snap on the straight edge `edge` at `origin`, Z out of
/// `face` there and X across the edge into `face`.
fn across_edge(
    edge: &Edge,
    face: impl FnOnce() -> Result<Face, SnapError>,
    origin: impl FnOnce([Point3<f64>; 2]) -> Result<Point3<f64>, SnapError>,
) -> Result<Isometry3<f64>, SnapError> {
    if !edge.is_line() {
        return Err(SnapError::NotStraight);
    }
    let face = face()?;
    let (start, end) = face.edge_ends(edge).ok_or(SnapError::NotTouching)?;
    let ends = [Point3::from(start), Point3::from(end)];
    let origin = origin(ends)?;
    let at = occara::geom::Point::new(origin.x, origin.y, origin.z);
    let z = vector(&face.normal_at(&at).ok_or(SnapError::NoNormal)?);
    let into = z.cross(&(ends[1] - ends[0]));
    Ok(frame_from(origin, z, into))
}

/// The flat face normal at the circle `edge`: of the face it was `picked` from when it is flat,
/// else of the first flat face the edge bounds.
fn circle_normal(
    shape: &Shape,
    edge: &Edge,
    picked: Option<&Face>,
    normal: FaceNormal,
) -> Option<Vector3<f64>> {
    let own = Shape::from_edge(edge);
    picked.and_then(|face| normal.of(face)).or_else(|| {
        shape
            .faces()
            .filter(|f| f.edges().any(|e| Shape::from_edge(&e).is_same(&own)))
            .find_map(|f| normal.of(&f))
    })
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
    let used = Used::of(names, at, on);
    let face = || face_in(shape, used.face).ok();
    let edge = || used.edge.and_then(Shape::as_edge);
    match at {
        SnapGeometry::FaceCenter(_) => normal.of(&face()?),
        SnapGeometry::CircleCenter(_) => {
            let picked = match on {
                Some(_) => Some(face()?),
                None => None,
            };
            circle_normal(shape, &edge()?, picked.as_ref(), normal)
        }
        SnapGeometry::CylinderEnd { .. } => {
            let end = rim_end(shape, &face()?, &edge()?, normal).ok()?;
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
    let used = Used::of(names, at, on);
    let face = || face_in(shape, used.face);
    let edge = || {
        used.edge
            .and_then(Shape::as_edge)
            .ok_or(SnapError::EdgeGone)
    };
    let picked_from = || on.ok_or(SnapError::NoFace).and_then(|_| face());
    match at {
        SnapGeometry::FaceCenter(_) => {
            let face = face()?;
            let normal = face_normal.of(&face).ok_or(SnapError::NotPlanar)?;
            Ok(frame(
                face_center(&face).ok_or(SnapError::FaceGone)?,
                normal,
            ))
        }
        SnapGeometry::CircleCenter(_) => {
            let edge = edge()?;
            let axis = edge.circle_axis().ok_or(SnapError::NotCircular)?;
            let picked = on.map(|_| face()).transpose()?;
            let normal = circle_normal(shape, &edge, picked.as_ref(), face_normal)
                .unwrap_or_else(|| vector(&axis.direction()));
            Ok(frame(point(&axis.location()), normal))
        }
        SnapGeometry::CylinderAxis(_) => {
            let axis = face()?.revolution_axis().ok_or(SnapError::NotCylindrical)?;
            Ok(frame(
                point(&axis.location()),
                upward(vector(&axis.direction())),
            ))
        }
        SnapGeometry::CylinderEnd { .. } => {
            let end = rim_end(shape, &face()?, &edge()?, face_normal)?;
            Ok(frame(end.at, end.out))
        }
        SnapGeometry::EdgeMidpoint(_) => {
            across_edge(&edge()?, picked_from, |[a, b]| Ok(a + (b - a) / 2.0))
        }
        SnapGeometry::Vertex { .. } => {
            let vertex = || {
                used.vertex
                    .and_then(Shape::as_vertex)
                    .ok_or(SnapError::VertexGone)
            };
            let curve = edge()?;
            if curve.is_line() {
                return across_edge(&curve, picked_from, |_| Ok(point(&vertex()?.point())));
            }
            let vertex = vertex()?;
            let face = picked_from()?;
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
