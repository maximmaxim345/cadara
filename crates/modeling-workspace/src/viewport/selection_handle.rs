//! The handle on the selection: an arrow on the last picked flat face or region, a knob on the last picked edge.

use super::picking::{face_triangles, point_segment_distance_3d};
use super::state::{ModelingViewportState, SelectedPick};
use super::value_handle::{HandleShape, HandleTarget, SelectionTool, ValueHandle};
use glam::Vec3;
use model_mesh::rich_mesh::RichMesh;
use modeling_module::number::Number;
use modeling_module::operation::sketch::ResolvedFrame;
use modeling_module::topo::name::SubshapeKind;

/// The handle of `tool` on the selection of `state`, `None` when the selection is not what the tool's handle sits on.
#[must_use]
pub fn selection_handle(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    sketch_frames: &[(uuid::Uuid, ResolvedFrame)],
    tool: SelectionTool,
) -> Option<ValueHandle> {
    let only = |kind| state.view.selected.iter().all(|p| p.kind == kind);
    let shape = match tool {
        SelectionTool::Extrude if state.view.selected.is_empty() => {
            let (zero, direction) = region_anchor(state, sketch_frames)?;
            HandleShape::Arrow { zero, direction }
        }
        SelectionTool::Extrude
            if state.view.picked_regions.is_empty()
                && only(SubshapeKind::Face)
                && state.view.selected.iter().all(|p| p.planar) =>
        {
            let (zero, direction) = face_anchor(mesh, last_pick(state)?)?;
            HandleShape::Arrow { zero, direction }
        }
        SelectionTool::Edge
            if !state.view.selected.is_empty()
                && state.view.picked_regions.is_empty()
                && only(SubshapeKind::Edge) =>
        {
            let (zero, direction) = edge_anchor(mesh, last_pick(state)?)?;
            HandleShape::Knob { zero, direction }
        }
        _ => return None,
    };
    Some(ValueHandle {
        target: HandleTarget::Selection(tool),
        number: match tool {
            SelectionTool::Extrude => Number::Depth,
            SelectionTool::Edge => Number::Radius,
        },
        value: 0.0,
        shape,
    })
}

fn last_pick(state: &ModelingViewportState) -> Option<&SelectedPick> {
    state
        .view
        .selected
        .iter()
        .find(|p| state.view.last_pick.as_ref() == Some(&p.name))
        .or_else(|| state.view.selected.last())
}

/// The face's center, else the middle of its triangle nearest to it, and its outward normal.
fn face_anchor(mesh: &RichMesh, pick: &SelectedPick) -> Option<(Vec3, Vec3)> {
    let face = mesh
        .faces
        .iter()
        .find(|f| f.name == pick.name && f.fingerprint == pick.fingerprint)
        .or_else(|| mesh.faces.iter().find(|f| f.name == pick.name))?;
    let triangles: Vec<[Vec3; 3]> = face_triangles(mesh, face).collect();
    let (mut area, mut center, mut normal) = (0.0, Vec3::ZERO, Vec3::ZERO);
    for [a, b, c] in &triangles {
        let cross = (*b - *a).cross(*c - *a);
        area += cross.length();
        center += (*a + *b + *c) / 3.0 * cross.length();
        normal += cross;
    }
    if area <= f32::EPSILON {
        return None;
    }
    let center = center / area;
    let inside = triangles.iter().any(|t| contains(t, center));
    let at = if inside {
        center
    } else {
        triangles
            .iter()
            .map(|[a, b, c]| (*a + *b + *c) / 3.0)
            .min_by(|p, q| p.distance(center).total_cmp(&q.distance(center)))?
    };
    Some((at, normal.try_normalize()?))
}

fn contains([a, b, c]: &[Vec3; 3], p: Vec3) -> bool {
    let normal = (*b - *a).cross(*c - *a);
    [(*a, *b), (*b, *c), (*c, *a)]
        .into_iter()
        .all(|(from, to)| (to - from).cross(p - from).dot(normal) >= -1e-6 * normal.length())
}

/// The point inside the last picked region farthest from its outline, and the sketch plane's normal.
fn region_anchor(
    state: &ModelingViewportState,
    sketch_frames: &[(uuid::Uuid, ResolvedFrame)],
) -> Option<(Vec3, Vec3)> {
    let (sketch, region) = state.view.picked_regions.last()?;
    let shown = state
        .view
        .sketch_profiles
        .iter()
        .find(|shown| shown.step_id == *sketch)?;
    let probe = shown
        .profile
        .picked_by(&shown.sketch, region)
        .and_then(|covered| covered.first().map(|r| r.probe))
        .unwrap_or(region.probe);
    let (_, frame) = sketch_frames.iter().find(|(id, _)| id == sketch)?;
    let world = frame.origin + frame.x_axis * probe.x + frame.y_axis * probe.y;
    #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
    let lift = |v: [f64; 3]| Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32);
    Some((
        lift([world.x, world.y, world.z]),
        lift([frame.normal.x, frame.normal.y, frame.normal.z]).try_normalize()?,
    ))
}

/// The edge's middle and the bisector of its faces' inward normals, pointing into the empty corner at a concave edge.
fn edge_anchor(mesh: &RichMesh, pick: &SelectedPick) -> Option<(Vec3, Vec3)> {
    let edge = mesh
        .edges
        .iter()
        .find(|e| e.name == pick.name && e.fingerprint == pick.fingerprint)
        .or_else(|| mesh.edges.iter().find(|e| e.name == pick.name))?;
    let (middle, tangent) = polyline_middle(&edge.polyline)?;
    let sides: Vec<(Vec3, Vec3)> = mesh
        .faces
        .iter()
        .filter(|f| f.edges.contains(&edge.name))
        .filter_map(|face| {
            let [a, b, c] = face_triangles(mesh, face).min_by(|s, t| {
                triangle_distance(s, middle).total_cmp(&triangle_distance(t, middle))
            })?;
            Some(((b - a).cross(c - a).try_normalize()?, (a + b + c) / 3.0))
        })
        .collect();
    let [(normal_a, inside_a), (normal_b, _)] = sides.as_slice() else {
        return None;
    };
    let into_a = *inside_a - middle;
    let concave = (into_a - tangent * tangent.dot(into_a)).dot(*normal_b) > 0.0;
    let outward = *normal_a + *normal_b;
    let direction = if concave { outward } else { -outward };
    Some((middle, direction.try_normalize()?))
}

fn triangle_distance([a, b, c]: &[Vec3; 3], p: Vec3) -> f32 {
    [(*a, *b), (*b, *c), (*c, *a)]
        .into_iter()
        .map(|(from, to)| point_segment_distance_3d(p, from, to))
        .fold(f32::INFINITY, f32::min)
}

/// The point halfway along `points` and the direction the polyline runs there.
fn polyline_middle(points: &[Vec3]) -> Option<(Vec3, Vec3)> {
    let total: f32 = points.windows(2).map(|p| p[0].distance(p[1])).sum();
    let mut left = total / 2.0;
    for pair in points.windows(2) {
        let length = pair[0].distance(pair[1]);
        if length > 0.0 && length >= left {
            return Some((
                pair[0].lerp(pair[1], left / length),
                (pair[1] - pair[0]) / length,
            ));
        }
        left -= length;
    }
    None
}
