//! Which points on the model the view shows, for marks drawn over it.

use super::camera::Camera;
use super::picking::{face_triangles, point_segment_distance_3d, ray_triangle, screen_ray, Ray};
use super::state::ModelingViewportState;
use glam::Vec3;
use model_mesh::rich_mesh::RichMesh;
use scene::clip::Clip;

/// How much nearer than a point the model has to be to hide it, as a share of the distance.
const NEARER: f32 = 2e-3;
/// Slack in millimeters around a point, since clicks land on triangles that stray from curved faces.
const SLACK: f32 = 0.1;

/// Whether the view shows a point on the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sight {
    /// Nothing is in front of it. It can lie off the screen.
    Clear,
    /// The model is in front of it.
    Behind,
    /// A section cut it away.
    Cut,
}

/// Whether the view shows each of `points`.
///
/// Goes over the triangles once whatever the number of points.
#[must_use]
pub fn sights(
    mesh: &RichMesh,
    camera: &Camera,
    bounds: iced::Rectangle,
    clip: Clip,
    points: &[Vec3],
) -> Vec<Sight> {
    struct Spot {
        index: usize,
        at: glam::Vec2,
        ray: Ray,
        limit: f32,
    }
    let kept = |point: Vec3| clip.keeps(point - camera.front() * SLACK) || clip.keeps(point);
    let mut sights: Vec<Sight> = points
        .iter()
        .map(|point| {
            if kept(*point) {
                Sight::Clear
            } else {
                Sight::Cut
            }
        })
        .collect();
    let to_screen = camera.to_screen(bounds);
    let screen = |p: Vec3| to_screen.at(p).map(|p| glam::Vec2::new(p.x, p.y));
    let mut spots: Vec<Spot> = points
        .iter()
        .enumerate()
        .filter(|(index, _)| sights[*index] == Sight::Clear)
        .filter_map(|(index, point)| {
            let at = screen(*point)?;
            let ray = screen_ray(camera, iced::Point::new(at.x, at.y), bounds);
            let distance = (*point - ray.origin).dot(ray.dir);
            Some(Spot {
                index,
                at,
                ray,
                limit: distance - (distance * NEARER).max(SLACK),
            })
        })
        .collect();
    spots.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    if spots.is_empty() {
        return sights;
    }
    let drawn: Vec<Option<glam::Vec2>> = mesh.mesh.vertices.iter().map(|v| screen(*v)).collect();
    for triangle in mesh.mesh.indices.as_chunks::<3>().0 {
        let corners = triangle.map(|i| drawn[i as usize]);
        // A triangle reaching behind the camera has no box on screen, so every point asks it.
        let near = if let [Some(a), Some(b), Some(c)] = corners {
            let (low, high) = (a.min(b).min(c) - 1.0, a.max(b).max(c) + 1.0);
            let from = spots.partition_point(|spot| spot.at.x < low.x);
            let to = spots.partition_point(|spot| spot.at.x <= high.x);
            if from >= to {
                continue;
            }
            &spots[from..to]
        } else {
            &spots[..]
        };
        let [a, b, c] = triangle.map(|i| mesh.mesh.vertices[i as usize]);
        for spot in near {
            if sights[spot.index] == Sight::Clear
                && ray_triangle(&spot.ray, a, b, c).is_some_and(|t| {
                    t < spot.limit && clip.keeps(spot.ray.origin + spot.ray.dir * t)
                })
            {
                sights[spot.index] = Sight::Behind;
            }
        }
    }
    sights
}

/// The way out of the model at `point`, between the faces that meet there.
#[must_use]
pub fn outward(mesh: &RichMesh, point: Vec3) -> Option<Vec3> {
    let mut nearest = (f32::INFINITY, Vec3::ZERO);
    let mut met = Vec3::ZERO;
    for face in &mesh.faces {
        let mut own: Option<Vec3> = None;
        for [a, b, c] in face_triangles(mesh, face) {
            let normal = (b - a).cross(c - a).normalize_or_zero();
            let apart = triangle_distance(point, [a, b, c], normal);
            if apart < nearest.0 {
                nearest = (apart, normal);
            }
            if apart <= SLACK {
                own = Some(own.map_or(normal, |own| (own + normal).normalize_or(normal)));
            }
        }
        met += own.unwrap_or_default();
    }
    met.try_normalize().or_else(|| nearest.1.try_normalize())
}

fn triangle_distance(p: Vec3, [a, b, c]: [Vec3; 3], normal: Vec3) -> f32 {
    let inside = [(a, b), (b, c), (c, a)]
        .into_iter()
        .all(|(from, to)| (to - from).cross(p - from).dot(normal) >= 0.0);
    if inside {
        return (p - a).dot(normal).abs();
    }
    [(a, b), (b, c), (c, a)]
        .into_iter()
        .map(|(from, to)| point_segment_distance_3d(p, from, to))
        .fold(f32::INFINITY, f32::min)
}

impl ModelingViewportState {
    /// Moves the camera so `point` shows in the free part of the view, turning it toward the
    /// way `out` of the model there when given. The zoom stays.
    pub fn look_at_point(&mut self, point: Vec3, out: Option<Vec3>, bounds: iced::Rectangle) {
        let from = self.view.camera.clone();
        let sketching = self.view.last_active_sketch.is_some();
        let orthographic = self.view.orthographic;
        let camera = &mut self.view.camera;
        let distance = camera.distance();
        if let Some(out) = out {
            // Half the way from where the camera is, so the turn stays small and never ends edge on.
            let front = -(out - 0.6 * camera.front()).normalize_or(out);
            camera.yaw = front.y.atan2(front.x);
            camera.pitch = front.z.clamp(-1.0, 1.0).asin();
            camera.roll = 0.0;
        }
        if out.is_some() || camera.to_screen(bounds).at(point).is_none() {
            camera.target = point;
            camera.set_distance(distance);
        }
        if out.is_some() && !sketching {
            camera.set_orthographic(orthographic);
        }
        if let Some(at) = camera.to_screen(bounds).at(point) {
            let room = 48.0;
            let shift = self.free_frame_shift(
                iced::Rectangle {
                    x: at.x - room,
                    y: at.y - room,
                    width: 2.0 * room,
                    height: 2.0 * room,
                },
                bounds,
            );
            let camera = &mut self.view.camera;
            let scale = camera.world_per_pixel_at(point, bounds.height);
            camera.pan(-shift.x * scale, shift.y * scale);
        }
        if self.view.camera != from {
            self.animate_to(from);
        }
    }
}
