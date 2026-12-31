//! The round edges a hole centers on.

use glam::Vec3;
use model_mesh::rich_mesh::{PickableEdge, PickableFace, RichMesh};
use model_mesh::snap::SnapKind;
use modeling_module::topo::name::{NameTag, SubshapeKind};

use super::model_picks::selected_pick;
use super::picking::{
    face_triangles, point_segment_distance_3d, NearEdge, PickHit, MESH_SLACK, STRIP_EDGE_SHARE,
};
use super::state::{PointPick, SelectedPick};

/// The center of the round `edge` near the cursor, on the flat face it bounds.
///
/// `None` where a click means the flat face or cylinder `under` the cursor instead: the edge bounds another
/// face and is not right under the cursor, or a hole at its center would miss the face or
/// start under a boss.
pub(super) fn center_of(
    mesh: &RichMesh,
    edge: NearEdge,
    under: Option<&PickHit>,
    radius: f32,
) -> Option<PointPick> {
    if edge.hit.name.tag == NameTag::Inserted {
        return None;
    }
    let round = mesh
        .edges
        .iter()
        .find(|e| e.name == edge.hit.name && e.fingerprint == edge.hit.fingerprint)?;
    let center = round
        .snaps
        .iter()
        .find(|s| s.kind == SnapKind::CircleCenter)?
        .at;
    let is_under = |f: &PickableFace| {
        under.is_some_and(|u| u.name == f.name && u.fingerprint == f.fingerprint)
    };
    let flat: Vec<&PickableFace> = mesh
        .faces
        .iter()
        .filter(|f| f.planar && f.edges.contains(&round.name))
        .collect();
    let clicked = flat.iter().copied().find(|f| is_under(f));
    let bounds_under = mesh
        .faces
        .iter()
        .any(|f| is_under(f) && f.edges.contains(&round.name));
    if !bounds_under && under.is_some() && edge.distance > radius * STRIP_EDGE_SHARE {
        return None;
    }
    let face = clicked
        .map_or(flat, |face| vec![face])
        .into_iter()
        .find(|face| takes_center(mesh, face, round, center))?;
    Some(PointPick::Face {
        face: Box::new(SelectedPick {
            name: face.name.clone(),
            kind: SubshapeKind::Face,
            fingerprint: face.fingerprint,
            planar: true,
            adjacency: face.adjacency.to_vec(),
            thread: None,
        }),
        at: center.as_dvec3().to_array(),
        round: Some(Box::new(selected_pick(edge.hit))),
    })
}

/// Whether `center` lies on `face`, or inside the hole or the outline of it that `edge` is part of.
fn takes_center(mesh: &RichMesh, face: &PickableFace, edge: &PickableEdge, center: Vec3) -> bool {
    let area = |[a, b, c]: &[Vec3; 3]| (b - a).cross(c - a).length();
    let Some(largest) = face_triangles(mesh, face).max_by(|a, b| area(a).total_cmp(&area(b)))
    else {
        return false;
    };
    let [a, b, c] = largest;
    let Some(normal) = (b - a).cross(c - a).try_normalize() else {
        return false;
    };
    let outline = outline_with(mesh, face, edge);
    let encloses = |at| encloses(&outline, normal, at);
    // Only the outer outline has the face itself inside.
    if encloses((a + b + c) / 3.0) {
        return encloses(center);
    }
    let on_face = || face_triangles(mesh, face).any(|t| self::encloses(&t, normal, center));
    let is_foot = || {
        mesh.faces
            .iter()
            .filter(|f| !std::ptr::eq(*f, face) && f.edges.contains(&edge.name))
            .flat_map(|f| face_triangles(mesh, f))
            .flatten()
            .any(|p| (p - a).dot(normal) > MESH_SLACK)
    };
    on_face() || (encloses(center) && !is_foot())
}

/// The closed outline of `face` that `edge` is part of.
fn outline_with(mesh: &RichMesh, face: &PickableFace, edge: &PickableEdge) -> Vec<Vec3> {
    let mut outline = edge.polyline.clone();
    let mut left: Vec<&[Vec3]> = mesh
        .edges
        .iter()
        .filter(|e| !std::ptr::eq(*e, edge) && face.edges.contains(&e.name))
        .map(|e| e.polyline.as_slice())
        .collect();
    while let (Some(&start), Some(&end)) = (outline.first(), outline.last()) {
        let next = left
            .iter()
            .enumerate()
            .flat_map(|(i, line)| {
                [(i, line.first(), false), (i, line.last(), true)]
                    .into_iter()
                    .filter_map(|(i, at, reversed)| Some((at?.distance(end), i, reversed)))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|(gap, ..)| *gap < start.distance(end));
        let Some((_, i, reversed)) = next else {
            break;
        };
        let line = left.swap_remove(i);
        if reversed {
            outline.extend(line.iter().rev());
        } else {
            outline.extend(line);
        }
    }
    outline
}

/// Whether `at` lies inside the closed `outline` seen along `normal`, or on it.
fn encloses(outline: &[Vec3], normal: Vec3, at: Vec3) -> bool {
    let (x, y) = normal.any_orthonormal_pair();
    let mut inside = false;
    for (&from, &to) in outline.iter().zip(outline.iter().cycle().skip(1)) {
        if point_segment_distance_3d(at, from, to) < MESH_SLACK {
            return true;
        }
        let ((ax, ay), (bx, by)) = (
            ((from - at).dot(x), (from - at).dot(y)),
            ((to - at).dot(x), (to - at).dot(y)),
        );
        if (ay > 0.0) != (by > 0.0) && ax - ay * (bx - ax) / (by - ay) > 0.0 {
            inside = !inside;
        }
    }
    inside
}
