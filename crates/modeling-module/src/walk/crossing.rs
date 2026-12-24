use super::edge_feature::{boxes_touch, BoundingBox};
use nalgebra::Vector3;
use occara::shape::{Shape, SurfaceType};
use std::collections::HashSet;

/// A face as the cheap test sees it.
struct Extent {
    edges: HashSet<u64>,
    around: BoundingBox,
    /// The normal of a flat face and its distance from the origin along it.
    plane: Option<(Vector3<f64>, f64)>,
    moved: bool,
}

/// Whether the solid `made` of `solid` crosses itself where `solid` does not.
pub(super) fn crosses_itself(solid: &Shape, made: &Shape) -> bool {
    // The kernel's check takes longer than the build on a body of many faces.
    may_cross(solid, made)
        && made.self_intersects() == Some(true)
        && solid.self_intersects() != Some(true)
}

/// Whether a face of `made` that is none of `solid` comes near one it shares no edge with.
fn may_cross(solid: &Shape, made: &Shape) -> bool {
    let kept: HashSet<u64> = solid
        .faces()
        .map(|face| Shape::from_face(&face).identity_hash())
        .collect();
    let faces: Vec<Extent> = made
        .faces()
        .filter_map(|face| {
            let normal = match face.surface_type() {
                Some(SurfaceType::Plane { normal }) => Some(Vector3::from(normal)),
                _ => None,
            };
            let face = Shape::from_face(&face);
            let on = face.vertices().next();
            Some(Extent {
                edges: face
                    .edges()
                    .map(|edge| Shape::from_edge(&edge).identity_hash())
                    .collect(),
                around: face.enclosing_box()?,
                plane: normal
                    .zip(on)
                    .map(|(n, at)| (n, n.dot(&Vector3::new(at.x(), at.y(), at.z())))),
                moved: !kept.contains(&face.identity_hash()),
            })
        })
        .collect();
    faces.iter().enumerate().any(|(i, a)| {
        faces[i + 1..].iter().any(|b| {
            (a.moved || b.moved)
                && boxes_touch(&a.around, &b.around)
                && !a.lies_beside(b)
                && !b.lies_beside(a)
                && a.edges.is_disjoint(&b.edges)
        })
    })
}

impl Extent {
    /// Whether the face lies on one side of the plane of `flat`.
    fn lies_beside(&self, flat: &Self) -> bool {
        const ROOM: f64 = 1e-6;
        flat.plane.is_some_and(|(normal, at)| {
            let (min, max) = (Vector3::from(self.around.0), Vector3::from(self.around.1));
            let reach = normal.abs().dot(&(max - min)) / 2.0;
            (normal.dot(&(min + max)) / 2.0 - at).abs() + ROOM >= reach
        })
    }
}
