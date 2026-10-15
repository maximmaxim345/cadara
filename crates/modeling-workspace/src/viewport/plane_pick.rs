//! Choosing a sketch plane in the view: origin planes, datum planes, and planar faces.

use super::picking::{face_hit, ray_triangle, screen_ray};
use super::rich_mesh::RichMesh;
use super::state::{ModelingViewportState, SceneBounds, SelectedPick};
use modeling_module::operation::sketch::{Plane, Point2D, ResolvedFrame};
use uuid::Uuid;

/// Half side length of the displayed datum plane quad.
pub const DATUM_HALF: f64 = 30.0;

/// Half side of the origin planes in an empty scene.
const ORIGIN_HALF_MIN: f64 = 30.0;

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

#[must_use]
pub fn origin_quads(bounds: SceneBounds) -> Vec<(Plane, [glam::Vec3; 4])> {
    let half = origin_half(bounds);
    [Plane::XY, Plane::XZ, Plane::YZ]
        .into_iter()
        .map(|plane| (plane, quad(&ResolvedFrame::world(plane), half)))
        .collect()
}

/// Origin and shown datum plane quads with the candidate each one picks.
#[must_use]
pub fn plane_quads(
    state: &ModelingViewportState,
    mesh: &RichMesh,
) -> Vec<(PlaneCandidate, [glam::Vec3; 4])> {
    origin_quads(state.scene_bounds)
        .into_iter()
        .map(|(plane, q)| (PlaneCandidate::World(plane), q))
        .chain(
            mesh.datum_frames
                .iter()
                .filter(|(id, _)| !state.hidden_datums.contains(id))
                .map(|(id, frame)| (PlaneCandidate::Datum(*id), quad(frame, DATUM_HALF))),
        )
        .collect()
}

/// The nearest plane or planar face under the cursor, `None` behind a non-planar face.
#[must_use]
pub fn plane_at(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    cursor: iced::Point,
    bounds: iced::Rectangle,
) -> Option<PlaneCandidate> {
    let ray = screen_ray(&state.camera, cursor, bounds);
    let quad_hit = plane_quads(state, mesh)
        .into_iter()
        .filter_map(|(candidate, q)| {
            let t = ray_triangle(&ray, q[0], q[1], q[2])
                .or_else(|| ray_triangle(&ray, q[0], q[2], q[3]))?;
            Some((t, candidate))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let clip = state.clip(mesh);
    match (face_hit(mesh, &ray, clip), quad_hit) {
        (Some(face), quad) if quad.as_ref().is_none_or(|(t, _)| face.t <= *t) => {
            face.planar.then(|| {
                PlaneCandidate::Face(Box::new(SelectedPick {
                    name: face.name,
                    kind: face.kind,
                    fingerprint: face.fingerprint,
                    planar: true,
                    adjacency: face.adjacency,
                }))
            })
        }
        (_, quad) => quad.map(|(_, candidate)| candidate),
    }
}
