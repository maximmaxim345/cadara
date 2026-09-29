//! CPU ray picking over a [`RichMesh`]: pure math, no GPU readback, so it
//! behaves identically on native and WASM.

use super::camera::Camera;
use super::scene_nodes::RichMesh;
use super::state::SnapPoint;
use glam::Vec3;
use modeling_module::topo::name::{Fingerprint, SubshapeKind, TopoName};

/// Cursor-to-edge pick radius in logical pixels.
const EDGE_PICK_RADIUS: f32 = 12.0;

/// A world-space ray from the camera through a screen point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    /// Normalized.
    pub dir: Vec3,
}

/// Ray through a cursor position inside the viewport bounds.
#[must_use]
pub fn screen_ray(camera: &Camera, cursor: iced::Point, bounds: iced::Rectangle) -> Ray {
    let ndc_x = 2.0 * (cursor.x - bounds.x) / bounds.width - 1.0;
    let ndc_y = 2.0f32.mul_add(-((cursor.y - bounds.y) / bounds.height), 1.0);
    let inv = camera.view_projection_matrix().inverse();
    let near = inv.project_point3(Vec3::new(ndc_x, ndc_y, 0.0));
    let far = inv.project_point3(Vec3::new(ndc_x, ndc_y, 1.0));
    Ray {
        origin: near,
        dir: (far - near).normalize(),
    }
}

/// Möller-Trumbore. Distance `t` along the ray to the triangle, `None` when
/// missed. Backface culling is off.
#[must_use]
pub fn ray_triangle(ray: &Ray, v0: Vec3, v1: Vec3, v2: Vec3) -> Option<f32> {
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let pvec = ray.dir.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv_det = 1.0 / det;
    let svec = ray.origin - v0;
    let u = svec.dot(pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = svec.cross(e1);
    let v = ray.dir.dot(qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(qvec) * inv_det;
    (t > 1e-6).then_some(t)
}

/// One picked subshape.
#[derive(Debug, Clone, PartialEq)]
pub struct PickHit {
    pub name: TopoName,
    pub kind: SubshapeKind,
    /// Fingerprint of the specific pickable (fragment) that was hit.
    pub fingerprint: Fingerprint,
    /// For faces: whether the surface is planar. Edges are always true.
    pub planar: bool,
    /// Ray parameter of the hit (world distance).
    pub t: f32,
    pub snap: Option<SnapPoint>,
}

/// Nearest face hit, then edge override.
///
/// An edge wins when its screen-space distance to the cursor is within the
/// pick radius and no face occludes its own hit point, so every visible
/// edge is pickable along its whole length.
#[must_use]
pub fn pick(
    mesh: &RichMesh,
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
) -> Option<PickHit> {
    let ray = screen_ray(camera, cursor, bounds);

    let face_hit = face_hit(mesh, &ray);

    // Edge pass: best screen-space distance to any polyline segment.
    let view_proj = camera.view_projection_matrix();
    let to_pixels = |p: Vec3| -> Option<(glam::Vec2, f32)> {
        let ndc = view_proj.project_point3(p);
        // Points behind the camera or outside the depth range are unusable.
        if !(0.0..=1.0).contains(&ndc.z) {
            return None;
        }
        let x = f32::midpoint(ndc.x, 1.0).mul_add(bounds.width, bounds.x);
        let y = ((1.0 - ndc.y) / 2.0).mul_add(bounds.height, bounds.y);
        Some((glam::Vec2::new(x, y), (p - ray.origin).length()))
    };
    let cursor_px = glam::Vec2::new(cursor.x, cursor.y);
    let mut edge_hit: Option<(PickHit, f32, Vec3)> = None; // (hit, screen distance, world point)
    for edge in &mesh.edges {
        for pair in edge.polyline.windows(2) {
            let (Some((a_px, a_t)), Some((b_px, b_t))) = (to_pixels(pair[0]), to_pixels(pair[1]))
            else {
                continue;
            };
            let (distance, along) = point_segment_distance(cursor_px, a_px, b_px);
            if distance > EDGE_PICK_RADIUS {
                continue;
            }
            let t = (b_t - a_t).mul_add(along, a_t);
            if edge_hit
                .as_ref()
                .is_none_or(|(_, best, _)| distance < *best)
            {
                edge_hit = Some((
                    PickHit {
                        name: edge.name.clone(),
                        kind: SubshapeKind::Edge,
                        fingerprint: edge.fingerprint,
                        planar: true,
                        t,
                        snap: edge.snap,
                    },
                    distance,
                    pair[0] + (pair[1] - pair[0]) * along,
                ));
            }
        }
    }

    match (face_hit, edge_hit) {
        (Some(face), Some((edge, _, point))) => {
            // The edge wins whenever it is itself visible: no face may lie
            // strictly in front of the edge's own hit point. Comparing
            // against the face hit under the cursor instead would let an
            // adjacent face steal the pick along most of the edge.
            if edge_point_occluded(mesh, ray.origin, point) {
                Some(face)
            } else {
                Some(edge)
            }
        }
        (Some(face), None) => Some(face),
        (None, Some((edge, _, _))) => Some(edge),
        (None, None) => None,
    }
}

/// Nearest face along the ray, ignoring edges.
#[must_use]
pub fn face_hit(mesh: &RichMesh, ray: &Ray) -> Option<PickHit> {
    let mut face_hit: Option<PickHit> = None;
    for face in &mesh.faces {
        for triangle in mesh.mesh.indices[face.start..face.start + face.count]
            .as_chunks::<3>()
            .0
        {
            let a = mesh.mesh.vertices[triangle[0] as usize].pos;
            let b = mesh.mesh.vertices[triangle[1] as usize].pos;
            let c = mesh.mesh.vertices[triangle[2] as usize].pos;
            if let Some(t) = ray_triangle(ray, a, b, c) {
                if face_hit.as_ref().is_none_or(|hit| t < hit.t) {
                    face_hit = Some(PickHit {
                        name: face.name.clone(),
                        kind: SubshapeKind::Face,
                        fingerprint: face.fingerprint,
                        planar: face.planar,
                        t,
                        snap: face.snap,
                    });
                }
            }
        }
    }
    face_hit
}

/// Whether any face lies strictly between the camera and an edge point.
/// Faces adjacent to the edge meet the ray at the point itself and do not
/// count as blockers.
fn edge_point_occluded(mesh: &RichMesh, origin: Vec3, point: Vec3) -> bool {
    let distance = (point - origin).length();
    if distance < 1e-6 {
        return false;
    }
    let ray = Ray {
        origin,
        dir: (point - origin) / distance,
    };
    // Slack covers mesh deflection: triangles and polylines approximate
    // curved geometry to ~0.01 world units.
    let limit = distance - (distance * 1e-3).max(0.02);
    for face in &mesh.faces {
        for triangle in mesh.mesh.indices[face.start..face.start + face.count]
            .as_chunks::<3>()
            .0
        {
            let a = mesh.mesh.vertices[triangle[0] as usize].pos;
            let b = mesh.mesh.vertices[triangle[1] as usize].pos;
            let c = mesh.mesh.vertices[triangle[2] as usize].pos;
            if ray_triangle(&ray, a, b, c).is_some_and(|t| t < limit) {
                return true;
            }
        }
    }
    false
}

/// Distance from a point to a segment plus the normalized position along it.
fn point_segment_distance(p: glam::Vec2, a: glam::Vec2, b: glam::Vec2) -> (f32, f32) {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq < 1e-12 {
        return ((p - a).length(), 0.0);
    }
    let along = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    ((p - (a + ab * along)).length(), along)
}
