//! Section view: planes that hide the model on one side without changing it.

use glam::Vec3;
use model_mesh::rich_mesh::RichMesh;
use scene::clip::{Clip, ClipPlane};

/// Where the cut planes of `clip` meet the faces of `mesh`, and where two
/// cut planes meet inside the solid, as segments clipped to what the other planes keep.
#[must_use]
pub fn cut_outline(mesh: &RichMesh, clip: &Clip) -> Vec<[Vec3; 2]> {
    let planes = clip.planes();
    let sections: Vec<Vec<[Vec3; 2]>> = planes.iter().map(|p| cross_section(mesh, p)).collect();
    let others = |skip: &[usize]| {
        planes
            .iter()
            .enumerate()
            .filter(|(k, _)| !skip.contains(k))
            .map(|(_, p)| p)
            .collect::<Vec<_>>()
    };
    let mut segments = Vec::new();
    for (i, section) in sections.iter().enumerate() {
        let others = others(&[i]);
        segments.extend(
            section
                .iter()
                .filter_map(|s| clipped(*s, others.iter().copied())),
        );
    }
    for i in 0..planes.len() {
        for j in i + 1..planes.len() {
            let others = others(&[i, j]);
            segments.extend(
                meeting_line(&planes[i], &planes[j], &sections[i])
                    .into_iter()
                    .filter_map(|s| clipped(s, others.iter().copied())),
            );
        }
    }
    segments
}

/// Where `plane` crosses the triangles of `mesh`, one segment per triangle.
fn cross_section(mesh: &RichMesh, plane: &ClipPlane) -> Vec<[Vec3; 2]> {
    let mut segments = Vec::new();
    for triangle in mesh.mesh.indices.as_chunks::<3>().0 {
        let corners = triangle.map(|v| mesh.mesh.vertices[v as usize]);
        let side = corners.map(|p| plane.normal.dot(p) - plane.distance);
        let mut crossings = (0..3).filter_map(|a| {
            let b = (a + 1) % 3;
            ((side[a] < 0.0) != (side[b] < 0.0)).then(|| {
                let t = side[a] / (side[a] - side[b]);
                corners[a].lerp(corners[b], t)
            })
        });
        if let (Some(a), Some(b)) = (crossings.next(), crossings.next()) {
            segments.push([a, b]);
        }
    }
    segments
}

/// The pieces of the line where `a` and `b` meet that lie inside the solid
/// whose cross-section on `a` is `section`, by counting its boundary crossings.
fn meeting_line(a: &ClipPlane, b: &ClipPlane, section: &[[Vec3; 2]]) -> Vec<[Vec3; 2]> {
    let direction = a.normal.cross(b.normal);
    let length = direction.length_squared();
    if length < 1e-8 {
        return Vec::new();
    }
    let along = a.normal.dot(b.normal);
    let origin = (a.normal * b.distance.mul_add(-along, a.distance)
        + b.normal * a.distance.mul_add(-along, b.distance))
        / along.mul_add(-along, 1.0);
    let direction = direction / length.sqrt();
    let across = a.normal.cross(direction);
    let mut stops: Vec<f32> = section
        .iter()
        .filter_map(|[p, q]| {
            let (dp, dq) = ((*p - origin).dot(across), (*q - origin).dot(across));
            ((dp >= 0.0) != (dq >= 0.0))
                .then(|| (p.lerp(*q, dp / (dp - dq)) - origin).dot(direction))
        })
        .collect();
    stops.sort_by(f32::total_cmp);
    stops
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[from, to]| [origin + direction * *from, origin + direction * *to])
        .collect()
}

/// The part of `segment` every one of `planes` keeps.
pub(super) fn clipped<'a>(
    [a, b]: [Vec3; 2],
    planes: impl Iterator<Item = &'a ClipPlane>,
) -> Option<[Vec3; 2]> {
    let (mut start, mut end) = (0.0_f32, 1.0_f32);
    for plane in planes {
        let (da, db) = (
            plane.normal.dot(a) - plane.distance,
            plane.normal.dot(b) - plane.distance,
        );
        if da > 0.0 && db > 0.0 {
            return None;
        }
        if (da > 0.0) != (db > 0.0) {
            let t = da / (da - db);
            if da > 0.0 {
                start = start.max(t);
            } else {
                end = end.min(t);
            }
        }
    }
    (start < end).then(|| [a.lerp(b, start), a.lerp(b, end)])
}
