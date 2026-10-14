//! Frames of joint snaps, resolved against a part's names in the part's frame.

use crate::operation::joint::{Snap, SnapGeometry};
use crate::topo::name::TopoRef;
use crate::topo::registry::NameRegistry;
use nalgebra::{Isometry3, Point3, Rotation3, Translation3, UnitQuaternion, Vector3};
use occara::shape::{Face, Shape};

/// Why a snap has no frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SnapError {
    #[error("The face this joint used is gone.")]
    FaceGone,
    #[error("The edge this joint used is gone.")]
    EdgeGone,
    #[error("A face snap needs a planar face.")]
    NotPlanar,
    #[error("A circle snap needs a circular edge.")]
    NotCircular,
    #[error("An edge snap needs a straight edge.")]
    NotStraight,
}

/// A frame at `origin` with Z along `z` and X along the world X axis laid onto its plane.
fn frame(origin: Point3<f64>, z: Vector3<f64>) -> Isometry3<f64> {
    let z = z.normalize();
    let reference = if z.x.abs() > 0.9 {
        Vector3::y()
    } else {
        Vector3::x()
    };
    let x = (reference - z * reference.dot(&z)).normalize();
    let rotation = Rotation3::from_basis_unchecked(&[x, z.cross(&x), z]);
    Isometry3::from_parts(
        Translation3::from(origin.coords),
        UnitQuaternion::from_rotation_matrix(&rotation),
    )
}

fn point(p: &occara::geom::Point) -> Point3<f64> {
    Point3::new(p.x(), p.y(), p.z())
}

/// The normal of a planar face pointing out of the part, `None` for curved faces.
pub(crate) fn outward_normal(face: &Face) -> Option<Vector3<f64>> {
    let plane = face.surface().as_plane()?;
    let (x, y, z) = plane.normal().get_components();
    Some(Vector3::new(x, y, z) * if face.is_reversed() { -1.0 } else { 1.0 })
}

/// The straight edge `reference` names, as its two end points.
fn straight_edge(names: &NameRegistry, reference: &TopoRef) -> Result<[Point3<f64>; 2], SnapError> {
    let edge = names
        .resolve_single(reference)
        .and_then(Shape::as_edge)
        .ok_or(SnapError::EdgeGone)?;
    if !edge.is_line() {
        return Err(SnapError::NotStraight);
    }
    let (first, last) = edge.endpoints();
    Ok([point(&first.point()), point(&last.point())])
}

/// The outward normal of the planar face `reference` names on `shape`.
fn face_normal(
    names: &NameRegistry,
    shape: &Shape,
    reference: &TopoRef,
) -> Result<(Face, Vector3<f64>), SnapError> {
    let resolved = names.resolve_single(reference).ok_or(SnapError::FaceGone)?;
    // Named faces lose their orientation in the solid, the part's own faces keep it.
    let face = shape
        .faces()
        .find(|f| Shape::from_face(f).is_same(resolved))
        .ok_or(SnapError::FaceGone)?;
    let normal = outward_normal(&face).ok_or(SnapError::NotPlanar)?;
    Ok((face, normal))
}

/// The snap's frame on the part `shape`, named by `names`, in the part's frame.
///
/// # Errors
/// Returns [`SnapError`] when the snap's geometry is gone or has the wrong shape.
pub fn snap_frame(
    names: &NameRegistry,
    shape: &Shape,
    snap: &Snap,
) -> Result<Isometry3<f64>, SnapError> {
    frame_at(names, shape, &snap.at, snap.on.as_ref())
}

/// The frame at `at` on the part `shape`, named by `names`, in the part's
/// frame. An edge or circle picked `on` a planar face takes its normal as Z.
///
/// # Errors
/// Returns [`SnapError`] when the geometry is gone or has the wrong shape.
pub fn frame_at(
    names: &NameRegistry,
    shape: &Shape,
    at: &SnapGeometry,
    on: Option<&TopoRef>,
) -> Result<Isometry3<f64>, SnapError> {
    let frame = geometry_frame(names, shape, at)?;
    match (on, at) {
        (None, _) | (Some(_), SnapGeometry::FaceCenter(_) | SnapGeometry::Origin { .. }) => {
            Ok(frame)
        }
        (Some(on), _) => Ok(self::frame(
            frame.translation.vector.into(),
            face_normal(names, shape, on)?.1,
        )),
    }
}

fn geometry_frame(
    names: &NameRegistry,
    shape: &Shape,
    at: &SnapGeometry,
) -> Result<Isometry3<f64>, SnapError> {
    match at {
        SnapGeometry::FaceCenter(reference) => {
            let (face, normal) = face_normal(names, shape, reference)?;
            let center = face.centroid().ok_or(SnapError::FaceGone)?;
            Ok(frame(point(&center), normal))
        }
        SnapGeometry::CircleCenter(reference) => {
            let edge = names.resolve_single(reference).ok_or(SnapError::EdgeGone)?;
            let axis = edge
                .as_edge()
                .ok_or(SnapError::EdgeGone)?
                .circle_axis()
                .ok_or(SnapError::NotCircular)?;
            let normal = shape
                .faces()
                .filter(|f| f.edges().any(|e| Shape::from_edge(&e).is_same(edge)))
                .find_map(|f| outward_normal(&f))
                .unwrap_or_else(|| {
                    let (x, y, z) = axis.direction().get_components();
                    Vector3::new(x, y, z)
                });
            Ok(frame(point(&axis.location()), normal))
        }
        SnapGeometry::EdgeMidpoint(reference) => {
            let [a, b] = straight_edge(names, reference)?;
            Ok(frame(a + (b - a) / 2.0, b - a))
        }
        SnapGeometry::EdgeEnd { edge, end } => {
            let [a, b] = straight_edge(names, edge)?;
            Ok(frame(if *end == 0 { a } else { b }, b - a))
        }
        SnapGeometry::Origin { axis } => Ok(frame(Point3::origin(), axis.direction())),
    }
}
