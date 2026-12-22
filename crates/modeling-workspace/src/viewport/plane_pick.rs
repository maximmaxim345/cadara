//! Choosing a sketch plane in the view: origin planes, datum planes, and planar faces.

use super::picking::{face_hit, ray_triangle, screen_ray};
use super::state::{ModelingViewportState, SceneBounds, SelectedPick};
use model_mesh::rich_mesh::RichMesh;
use modeling_module::operation::sketch::{Plane, Point2D, ResolvedFrame};
use uuid::Uuid;

/// Half side of the origin planes in an empty scene, and of datum quads in an empty model.
const ORIGIN_HALF_MIN: f64 = 30.0;

/// Smallest half side of a datum quad, for models of a few millimeters.
const DATUM_HALF_MIN: f64 = 0.5;

/// Something a new sketch can be placed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaneCandidate {
    World(Plane),
    Datum(Uuid),
    /// Boxed: a face pick dwarfs the other variants.
    Face(Box<SelectedPick>),
}

/// Corners of a square of half side `half` centered on the frame origin.
#[must_use]
pub fn quad(frame: &ResolvedFrame, half: f64) -> [glam::Vec3; 4] {
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
        let p = frame.lift(Point2D::new(x * half, y * half));
        #[allow(clippy::cast_possible_truncation, reason = "GPU vertices are f32")]
        glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32)
    })
}

/// Half side of the origin planes, 60% of a view fitted to the scene.
#[must_use]
pub fn origin_half(bounds: SceneBounds) -> f64 {
    let extent = bounds.map_or(0.0, |(min, max)| (max - min).max_element());
    (0.45 * f64::from(extent)).max(ORIGIN_HALF_MIN)
}

/// Half side of the datum quads, so they reach a little past the model.
#[must_use]
pub fn datum_half(mesh: &RichMesh) -> f64 {
    let mut points = mesh.mesh.vertices.iter().copied();
    let Some(first) = points.next() else {
        return ORIGIN_HALF_MIN;
    };
    let (min, max) = points.fold((first, first), |(min, max), p| (min.min(p), max.max(p)));
    (0.6 * f64::from((max - min).max_element())).max(DATUM_HALF_MIN)
}

/// Each origin plane reaches a quarter past the scene box where the box spans its origin, so its rim shows beside the model.
#[must_use]
pub fn origin_quads(bounds: SceneBounds) -> Vec<(Plane, [glam::Vec3; 4])> {
    let half = origin_half(bounds);
    [(Plane::XY, 0, 1), (Plane::XZ, 0, 2), (Plane::YZ, 1, 2)]
        .into_iter()
        .map(|(plane, a, b)| {
            let reach = bounds
                .filter(|(min, max)| [a, b].iter().all(|&i| min[i] <= 0.0 && max[i] >= 0.0))
                .map_or(0.0, |(min, max)| {
                    [min[a], max[a], min[b], max[b]]
                        .into_iter()
                        .fold(0.0_f32, |reach, v| reach.max(v.abs()))
                });
            let half = half.max(1.25 * f64::from(reach));
            (plane, quad(&ResolvedFrame::world(plane), half))
        })
        .collect()
}

/// Origin and shown datum plane quads with the candidate each one picks.
#[must_use]
pub fn plane_quads(
    state: &ModelingViewportState,
    mesh: &RichMesh,
) -> Vec<(PlaneCandidate, [glam::Vec3; 4])> {
    let half = datum_half(mesh);
    origin_quads(state.view.scene_bounds)
        .into_iter()
        .map(|(plane, q)| (PlaneCandidate::World(plane), q))
        .chain(
            mesh.datum_frames
                .iter()
                .filter(|(id, _)| !state.view.hidden_datums.contains(id))
                .map(|(id, frame)| (PlaneCandidate::Datum(*id), quad(frame, half))),
        )
        .collect()
}

/// The planar face, datum or origin plane under the cursor, or any face where the pick mode takes
/// curved ones.
///
/// Faces and datums compete by depth, an origin plane competes by depth with a
/// datum parallel to it and gives way to one crossing it, and a curved face in
/// front gives `None` where only flat ones pick.
#[must_use]
pub fn plane_at(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    cursor: iced::Point,
    bounds: iced::Rectangle,
) -> Option<PlaneCandidate> {
    let ray = screen_ray(&state.view.camera, cursor, bounds);
    let hits: Vec<(f32, PlaneCandidate, glam::Vec3)> = plane_quads(state, mesh)
        .into_iter()
        .filter_map(|(candidate, q)| {
            let t = ray_triangle(&ray, q[0], q[1], q[2])
                .or_else(|| ray_triangle(&ray, q[0], q[2], q[3]))?;
            let normal = (q[1] - q[0]).cross(q[3] - q[0]).normalize_or_zero();
            Some((t, candidate, normal))
        })
        .collect();
    let nearest = |origin: bool| {
        hits.iter()
            .filter(|(_, candidate, _)| matches!(candidate, PlaneCandidate::World(_)) == origin)
            .min_by(|a, b| a.0.total_cmp(&b.0))
    };
    let datum = nearest(false);
    match face_hit(mesh, &ray, state.clip(mesh)) {
        Some(face) if datum.is_none_or(|(t, ..)| face.t <= *t) => {
            state.inbox.pick_mode.takes_face(face.planar).then(|| {
                PlaneCandidate::Face(Box::new(SelectedPick {
                    name: face.name,
                    kind: face.kind,
                    fingerprint: face.fingerprint,
                    planar: face.planar,
                    adjacency: face.adjacency,
                }))
            })
        }
        Some(_) => datum.map(|(_, candidate, _)| candidate.clone()),
        None => {
            let origin = hits
                .iter()
                .filter(|(t, candidate, normal)| {
                    matches!(candidate, PlaneCandidate::World(_))
                        && datum.is_none_or(|(datum_t, _, datum_normal)| {
                            t < datum_t && normal.dot(*datum_normal).abs() > 1.0 - 1e-4
                        })
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            origin.or(datum).map(|(_, candidate, _)| candidate.clone())
        }
    }
}

/// The shown datums under the cursor, nearest first.
#[must_use]
pub fn datums_at(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    cursor: iced::Point,
    bounds: iced::Rectangle,
) -> Vec<Uuid> {
    let ray = screen_ray(&state.view.camera, cursor, bounds);
    let mut hits: Vec<(f32, Uuid)> = plane_quads(state, mesh)
        .into_iter()
        .filter_map(|(candidate, q)| {
            let PlaneCandidate::Datum(id) = candidate else {
                return None;
            };
            let t = ray_triangle(&ray, q[0], q[1], q[2])
                .or_else(|| ray_triangle(&ray, q[0], q[2], q[3]))?;
            Some((t, id))
        })
        .collect();
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    hits.into_iter().map(|(_, id)| id).collect()
}
