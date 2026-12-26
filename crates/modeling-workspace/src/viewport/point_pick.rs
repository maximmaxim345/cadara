//! Choosing a point in the view: sketch and datum points, corners and the centers of circular edges.

use super::model_picks::edge_pick;
use super::picking::{face_hit, pick_within, point_visible, screen_ray, MESH_SLACK};
use super::plane_pick::datum_points;
use super::sketch_picks::{point_hit_within, to_screen, VisibleSketch, POINT_PICK_PX};
use super::state::{vertex_at, ModelingViewportState, PointPick};
use model_mesh::rich_mesh::{PickableEdge, RichMesh};
use model_mesh::snap::SnapKind;
use modeling_module::operation::point::PointRef;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::name::{NameTag, SubshapeKind};

/// A point a click picks, with where it lies.
#[derive(Debug, Clone, PartialEq)]
pub struct PointCandidate {
    pub pick: PointPick,
    pub at: glam::Vec3,
}

/// Points nearer than this on screen are drawn over each other.
const OVERLAP_PX: f32 = 0.5;

/// A corner or circle center near the cursor.
struct Near<'m> {
    /// From the cursor, in logical pixels.
    distance: f32,
    depth: f32,
    edge: &'m PickableEdge,
    kind: SnapKind,
    at: glam::Vec3,
}

fn own_edges(mesh: &RichMesh) -> impl Iterator<Item = &PickableEdge> {
    mesh.edges
        .iter()
        .filter(|e| e.name.tag != NameTag::Inserted)
}

/// The corners and circle centers of `edge`.
fn points_of(edge: &PickableEdge) -> impl Iterator<Item = (SnapKind, glam::Vec3)> + '_ {
    edge.snaps
        .iter()
        .filter(|s| matches!(s.kind, SnapKind::EdgeEnd(_) | SnapKind::CircleCenter))
        .map(|s| (s.kind, s.at))
}

fn candidate(
    model: &BuiltModel,
    edge: &PickableEdge,
    kind: SnapKind,
    at: glam::Vec3,
) -> Option<PointCandidate> {
    let edge = edge_pick(edge).reference();
    let point = match kind {
        SnapKind::EdgeEnd(end) => PointRef::Vertex(Box::new(vertex_at(model, &edge, end)?)),
        _ => PointRef::CircleCenter(Box::new(edge)),
    };
    Some(PointCandidate {
        pick: PointPick::Model { point },
        at,
    })
}

/// The point a click picks, the nearest to the cursor that the model does not hide.
///
/// Sketch and datum points come first where several draw over each other, but not a datum point behind a
/// corner. Away from every point it is the center of the circular edge under the cursor.
#[must_use]
pub fn point_at(
    state: &ModelingViewportState,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    cursor: iced::Point,
    bounds: iced::Rectangle,
) -> Option<PointCandidate> {
    let camera = &state.view.camera;
    let clip = state.clip(mesh);
    let radius = POINT_PICK_PX.max(state.edge_pick_radius());
    let at_cursor = glam::Vec2::new(cursor.x, cursor.y);
    let near_cursor = |at: glam::Vec3| {
        let px = to_screen(camera, bounds, at)?;
        let distance = px.distance(at_cursor);
        let origin = screen_ray(camera, iced::Point::new(px.x, px.y), bounds).origin;
        (distance <= radius).then(|| (distance, at.distance(origin)))
    };
    let model = &mesh.model.as_ref()?.0;
    let mut near: Vec<Near<'_>> = own_edges(mesh)
        .flat_map(|edge| points_of(edge).map(move |(kind, at)| (edge, kind, at)))
        .filter_map(|(edge, kind, at)| {
            let (distance, depth) = near_cursor(at)?;
            Some(Near {
                distance,
                depth,
                edge,
                kind,
                at,
            })
        })
        .collect();
    near.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    let mut shown = near
        .into_iter()
        .filter(|near| point_visible(mesh, camera, bounds, near.at, clip));
    let corner = shown.next().map(|first| {
        let reach = first.distance + OVERLAP_PX;
        shown
            .take_while(|near| near.distance <= reach)
            .fold(first, |front, near| {
                if near.depth < front.depth {
                    near
                } else {
                    front
                }
            })
    });
    let datums = datum_points(mesh)
        .filter(|(id, _)| !state.view.hidden_datums.contains(id))
        .filter_map(|(id, at)| {
            let (distance, depth) = near_cursor(at)?;
            let covered = corner.as_ref().is_some_and(|corner| {
                corner.distance <= distance + OVERLAP_PX && corner.depth + MESH_SLACK < depth
            });
            let shown = !covered && point_visible(mesh, camera, bounds, at, clip);
            let point = PointRef::Datum(id);
            let pick = PointPick::Model { point };
            shown.then_some((distance, PointCandidate { pick, at }))
        });
    let drawn = point_hit_within(sketches, camera, cursor, bounds, radius, |_, _| true)
        .map(|(distance, sketch, point, at)| {
            let pick = PointPick::Sketch { sketch, point };
            (distance, PointCandidate { pick, at })
        })
        .into_iter()
        .chain(datums)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((distance, drawn)) = drawn {
        if corner
            .as_ref()
            .is_none_or(|corner| distance <= corner.distance + OVERLAP_PX)
        {
            return Some(drawn);
        }
    }
    if let Some(Near { edge, kind, at, .. }) = corner {
        return candidate(model, edge, kind, at);
    }
    let edge = pick_within(mesh, camera, cursor, bounds, clip, state.edge_pick_radius())
        .filter(|hit| hit.kind == SubshapeKind::Edge)?;
    let edge =
        own_edges(mesh).find(|e| e.name == edge.name && e.fingerprint == edge.fingerprint)?;
    let (kind, at) = points_of(edge).find(|(kind, _)| *kind == SnapKind::CircleCenter)?;
    candidate(model, edge, kind, at)
}

/// The corners and circle centers of the own face under the cursor, which show where to click.
#[must_use]
pub fn points_of_face(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    cursor: iced::Point,
    bounds: iced::Rectangle,
) -> Vec<glam::Vec3> {
    let ray = screen_ray(&state.view.camera, cursor, bounds);
    let Some(hit) = face_hit(mesh, &ray, state.clip(mesh)) else {
        return Vec::new();
    };
    let Some(face) = mesh
        .faces
        .iter()
        .find(|f| f.name == hit.name && f.fingerprint == hit.fingerprint)
    else {
        return Vec::new();
    };
    own_edges(mesh)
        .filter(|e| face.edges.contains(&e.name))
        .flat_map(points_of)
        .map(|(_, at)| at)
        .collect()
}
