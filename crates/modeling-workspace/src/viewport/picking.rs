//! CPU ray picking over a [`RichMesh`]: pure math, no GPU readback, so it
//! behaves identically on native and WASM.

use std::cell::OnceCell;
use std::rc::Rc;

use super::camera::Camera;
use glam::Vec3;
use model_mesh::rich_mesh::{PickableEdge, PickableFace, RichMesh};
use modeling_module::topo::name::{Fingerprint, SubshapeKind, TopoName};
use scene::clip::Clip;

/// Cursor-to-edge pick radius in logical pixels.
pub const EDGE_PICK_RADIUS: f32 = 12.0;
/// [`EDGE_PICK_RADIUS`] under touch density.
pub const TOUCH_EDGE_PICK_RADIUS: f32 = 20.0;

/// World distance within which mesh triangles and edge polylines, which
/// approximate curved geometry to ~0.01, count as touching.
pub(super) const MESH_SLACK: f32 = 0.02;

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
    pub adjacency: Vec<TopoName>,
    /// The Thread step, for a hit that stands for a whole thread.
    pub thread: Option<uuid::Uuid>,
    /// Ray parameter of the hit (world distance).
    pub t: f32,
}

/// A visible edge within the pick radius of the cursor.
#[derive(Debug, Clone, PartialEq)]
pub struct NearEdge {
    pub hit: PickHit,
    /// Screen distance to the cursor in logical pixels.
    pub distance: f32,
    /// From the cursor to the edge's nearest point, in logical pixels.
    pub toward: glam::Vec2,
}

/// Nearest face hit, then edge override.
///
/// An edge wins when its screen-space distance to the cursor is within the
/// pick radius and no face occludes its own hit point, so every visible
/// edge is pickable along its whole length. On a face narrower on screen
/// than four pick radii across the cursor, the edge wins only within a
/// quarter of that width.
/// Geometry `clip` hides is skipped.
#[must_use]
pub fn pick(
    mesh: &RichMesh,
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
    clip: Clip,
) -> Option<PickHit> {
    pick_within(mesh, camera, cursor, bounds, clip, EDGE_PICK_RADIUS)
}

/// [`pick`] with edges within `radius` logical pixels of the cursor.
#[must_use]
pub fn pick_within(
    mesh: &RichMesh,
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
    clip: Clip,
    radius: f32,
) -> Option<PickHit> {
    let probe = Probe::new(
        mesh,
        camera,
        cursor,
        bounds,
        clip,
        radius / STRIP_EDGE_SHARE,
    );
    let face_hit = face_hit(mesh, &probe.ray, clip);
    let near = near_edges_of(&probe.with_reach(radius), radius);
    let width = face_hit
        .as_ref()
        .and_then(|face| strip_width(&probe, face, &near, radius));
    // The edge wins whenever it is itself visible: no face may lie strictly
    // in front of the edge's own hit point. Comparing against the face hit
    // under the cursor instead would let an adjacent face steal the pick
    // along most of the edge.
    near.into_iter()
        .next()
        .filter(|edge| width.is_none_or(|width| edge.distance <= width * STRIP_EDGE_SHARE))
        .map(|edge| edge.hit)
        .or(face_hit)
}

/// Share of a narrow face's screen width next to each of its edges where the edge wins.
const STRIP_EDGE_SHARE: f32 = 0.25;

/// Screen width of the face under the cursor, when under four pick radii: from
/// its own edge nearest the cursor to the nearer of its own edges on the other
/// side within `radius` and its nearest visible boundary straight across the
/// cursor, which is the same edge on a round face.
fn strip_width(probe: &Probe, face: &PickHit, near: &[NearEdge], radius: f32) -> Option<f32> {
    let bounding = &probe
        .mesh
        .faces
        .iter()
        .find(|f| f.name == face.name && f.fingerprint == face.fingerprint)?
        .edges;
    let mut own = near.iter().filter(|e| bounding.contains(&e.hit.name));
    let first = own.next()?;
    let opposite = own
        .filter(|other| {
            first
                .toward
                .normalize_or_zero()
                .dot(other.toward.normalize_or_zero())
                < -0.5
        })
        .map(|other| other.distance)
        .reduce(f32::min);
    let across = -first.toward.normalize_or_zero();
    let reach = radius / STRIP_EDGE_SHARE - first.distance;
    let mut crossings: Vec<_> = probe
        .mesh
        .edges
        .iter()
        .filter(|edge| bounding.contains(&edge.name))
        .flat_map(|edge| {
            probe
                .crossings(edge, across)
                .map(move |(distance, point)| (distance, edge, point))
        })
        .filter(|(distance, ..)| *distance <= reach)
        .collect();
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
    let straight = crossings
        .into_iter()
        .find(|(_, edge, point)| probe.visible(edge, *point))
        .map(|(distance, ..)| distance);
    opposite
        .into_iter()
        .chain(straight)
        .reduce(f32::min)
        .map(|distance| first.distance + distance)
}

/// Every edge within `radius` logical pixels whose nearest point the model
/// does not hide, nearest first, and of edges drawn over each other the one
/// nearest the camera first.
#[must_use]
pub fn near_edges(
    mesh: &RichMesh,
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
    clip: Clip,
    radius: f32,
) -> Vec<NearEdge> {
    near_edges_of(
        &Probe::new(mesh, camera, cursor, bounds, clip, radius),
        radius,
    )
}

/// [`near_edges`] of `probe`'s cursor.
fn near_edges_of(probe: &Probe, radius: f32) -> Vec<NearEdge> {
    let mut near: Vec<NearEdge> = probe
        .mesh
        .edges
        .iter()
        .filter_map(|edge| probe.nearest(edge, radius))
        .collect();
    near.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    // Of edges drawn over each other, the one nearest the camera comes first.
    if let Some(front) = near
        .iter()
        .take_while(|e| e.distance - near[0].distance < OVERLAP_PX)
        .enumerate()
        .min_by(|(_, a), (_, b)| a.hit.t.total_cmp(&b.hit.t))
        .map(|(i, _)| i)
    {
        near[..=front].rotate_right(1);
    }
    near
}

/// The cursor and view that edge searches measure against.
struct Probe<'a> {
    mesh: &'a RichMesh,
    ray: Ray,
    view_proj: glam::Mat4,
    bounds: iced::Rectangle,
    cursor: glam::Vec2,
    clip: Clip,
    /// Logical pixels from the cursor within which `visible` checks only `blockers`.
    reach: f32,
    /// The triangles that can hide a point within `reach` of the cursor.
    blockers: OnceCell<Vec<[Vec3; 3]>>,
    /// Where each vertex of the mesh lies on screen, shared with the probes
    /// made by [`Probe::with_reach`].
    screen: Rc<OnceCell<Vec<Option<glam::Vec2>>>>,
}

impl<'a> Probe<'a> {
    fn new(
        mesh: &'a RichMesh,
        camera: &Camera,
        cursor: iced::Point,
        bounds: iced::Rectangle,
        clip: Clip,
        reach: f32,
    ) -> Self {
        Self {
            mesh,
            ray: screen_ray(camera, cursor, bounds),
            view_proj: camera.view_projection_matrix(),
            bounds,
            cursor: glam::Vec2::new(cursor.x, cursor.y),
            clip,
            reach,
            blockers: OnceCell::new(),
            screen: Rc::default(),
        }
    }

    /// This probe with another `reach`, sharing its projected vertices.
    fn with_reach(&self, reach: f32) -> Self {
        Self {
            mesh: self.mesh,
            ray: self.ray,
            view_proj: self.view_proj,
            bounds: self.bounds,
            cursor: self.cursor,
            clip: self.clip,
            reach,
            blockers: OnceCell::new(),
            screen: Rc::clone(&self.screen),
        }
    }

    /// Where each vertex of the mesh lies on screen, `None` where
    /// [`Probe::to_pixels`] gives none.
    fn screen(&self) -> &[Option<glam::Vec2>] {
        self.screen.get_or_init(|| {
            self.mesh
                .mesh
                .vertices
                .iter()
                .map(|v| self.to_pixels(*v))
                .collect()
        })
    }

    /// The triangles whose screen box comes within `reach` of the cursor, or
    /// with a corner outside the depth range.
    ///
    /// The line of sight from the cursor to a point within `reach` stays within
    /// `reach` on screen, so only these triangles can cross it.
    fn blockers(&self) -> &[[Vec3; 3]] {
        self.blockers.get_or_init(|| {
            let reach = self.reach + BLOCKER_MARGIN_PX;
            let (low, high) = (self.cursor - reach, self.cursor + reach);
            let screen = self.screen();
            let mut blockers = Vec::new();
            for face in &self.mesh.faces {
                for triangle in self.mesh.mesh.indices[face.start..face.start + face.count]
                    .as_chunks::<3>()
                    .0
                {
                    let corners = triangle.map(|i| screen[i as usize]);
                    let near = match corners {
                        [Some(a), Some(b), Some(c)] => {
                            let (min, max) = (a.min(b).min(c), a.max(b).max(c));
                            min.cmple(high).all() && max.cmpge(low).all()
                        }
                        _ => true,
                    };
                    if near {
                        blockers.push(triangle.map(|i| self.mesh.mesh.vertices[i as usize]));
                    }
                }
            }
            blockers
        })
    }

    fn to_pixels(&self, p: Vec3) -> Option<glam::Vec2> {
        let ndc = self.view_proj.project_point3(p);
        // Points behind the camera or outside the depth range are unusable.
        if !(0.0..=1.0).contains(&ndc.z) {
            return None;
        }
        let x = f32::midpoint(ndc.x, 1.0).mul_add(self.bounds.width, self.bounds.x);
        let y = ((1.0 - ndc.y) / 2.0).mul_add(self.bounds.height, self.bounds.y);
        Some(glam::Vec2::new(x, y))
    }

    /// The point of `edge` nearest the cursor within `radius` logical pixels
    /// that the model does not hide.
    fn nearest(&self, edge: &PickableEdge, radius: f32) -> Option<NearEdge> {
        let mut candidates = Vec::new();
        let mut projected = edge.polyline.iter().map(|&p| (p, self.to_pixels(p)));
        let mut previous = projected.next()?;
        for next in projected {
            let ((a, a_px), (b, b_px)) = (previous, next);
            previous = next;
            let (Some(a_px), Some(b_px)) = (a_px, b_px) else {
                continue;
            };
            let (distance, along) = point_segment_distance(self.cursor, a_px, b_px);
            if distance <= radius {
                candidates.push((distance, along, a, b, a_px, b_px));
            }
        }
        // Nearest first, so the visibility checks stop at the first visible segment.
        candidates.sort_by(|x, y| x.0.total_cmp(&y.0));
        let ray = &self.ray;
        candidates
            .iter()
            .find_map(|&(distance, along, a, b, a_px, b_px)| {
                let point = a + (b - a) * along;
                // A hidden edge behind the one under the cursor must not take its place.
                self.visible(edge, point).then(|| {
                    let (a_t, b_t) = ((a - ray.origin).length(), (b - ray.origin).length());
                    NearEdge {
                        hit: PickHit {
                            name: edge.name.clone(),
                            kind: SubshapeKind::Edge,
                            fingerprint: edge.fingerprint,
                            planar: true,
                            adjacency: edge.adjacency.clone(),
                            thread: None,
                            t: (b_t - a_t).mul_add(along, a_t),
                        },
                        distance,
                        toward: a_px.lerp(b_px, along) - self.cursor,
                    }
                })
            })
    }

    /// Whether the model hides no part of `edge` at `point`.
    fn visible(&self, edge: &PickableEdge, point: Vec3) -> bool {
        let origin = self.ray.origin;
        let cutting = !self.clip.planes().is_empty();
        let within_reach = self
            .to_pixels(point)
            .is_some_and(|px| px.distance(self.cursor) <= self.reach);
        let occluded = if within_reach {
            edge_point_occluded(self.blockers().iter().copied(), origin, point, self.clip)
        } else {
            let all = self
                .mesh
                .faces
                .iter()
                .flat_map(|f| face_triangles(self.mesh, f));
            edge_point_occluded(all, origin, point, self.clip)
        };
        self.clip.keeps(point)
            && !occluded
            && !(cutting && behind_cap(self.mesh, edge, point, point - origin))
    }

    /// Where the screen line from the cursor along `dir` crosses `edge`: the
    /// distance in logical pixels and the edge's point at each crossing.
    fn crossings<'s>(
        &'s self,
        edge: &PickableEdge,
        dir: glam::Vec2,
    ) -> impl Iterator<Item = (f32, Vec3)> + 's {
        let projected: Vec<_> = edge
            .polyline
            .iter()
            .map(|&p| (p, self.to_pixels(p)))
            .collect();
        (1..projected.len()).filter_map(move |i| {
            let ((a, a_px), (b, b_px)) = (projected[i - 1], projected[i]);
            let ab = b_px? - a_px?;
            let denominator = dir.perp_dot(ab);
            if denominator.abs() < 1e-9 {
                return None;
            }
            let to_a = a_px? - self.cursor;
            let distance = to_a.perp_dot(ab) / denominator;
            let along = to_a.perp_dot(dir) / denominator;
            (distance >= 0.0 && (0.0..=1.0).contains(&along))
                .then(|| (distance, a + (b - a) * along))
        })
    }
}

/// Screen distance under which two edges count as drawn over each other.
const OVERLAP_PX: f32 = 0.5;

/// Slack around [`Probe::reach`] for rounding between world and screen space.
const BLOCKER_MARGIN_PX: f32 = 2.0;

/// Nearest face along the ray that `clip` keeps, ignoring edges.
#[must_use]
pub fn face_hit(mesh: &RichMesh, ray: &Ray, clip: Clip) -> Option<PickHit> {
    let mut face_hit: Option<PickHit> = None;
    for face in &mesh.faces {
        for triangle in mesh.mesh.indices[face.start..face.start + face.count]
            .as_chunks::<3>()
            .0
        {
            let a = mesh.mesh.vertices[triangle[0] as usize];
            let b = mesh.mesh.vertices[triangle[1] as usize];
            let c = mesh.mesh.vertices[triangle[2] as usize];
            // While a plane cuts, inner sides draw as its cap, which never picks.
            let behind = !clip.planes().is_empty() && (b - a).cross(c - a).dot(ray.dir) > 0.0;
            if let Some(t) = ray_triangle(ray, a, b, c)
                .filter(|t| !behind && clip.keeps(ray.origin + ray.dir * *t))
            {
                if face_hit.as_ref().is_none_or(|hit| t < hit.t) {
                    face_hit = Some(PickHit {
                        name: face.name.clone(),
                        kind: SubshapeKind::Face,
                        fingerprint: face.fingerprint,
                        planar: face.planar,
                        adjacency: face.adjacency.clone(),
                        thread: None,
                        t,
                    });
                }
            }
        }
    }
    face_hit
}

/// The thread `hit` belongs to, as the face that stands for it, else `hit` itself.
#[must_use]
pub fn whole_thread(mesh: &RichMesh, hit: PickHit) -> PickHit {
    let of = match hit.kind {
        SubshapeKind::Face => {
            let mut faces = mesh.faces.iter();
            faces
                .find(|f| f.name == hit.name && f.fingerprint == hit.fingerprint)
                .and_then(|face| face.thread)
        }
        SubshapeKind::Edge => {
            let mut edges = mesh.edges.iter();
            edges
                .find(|e| e.name == hit.name && e.fingerprint == hit.fingerprint)
                .and_then(|edge| edge.thread)
        }
        SubshapeKind::Vertex => None,
    };
    let Some((of, face)) = of.and_then(|of| Some((of, mesh.faces.get(of.stands)?))) else {
        return hit;
    };
    PickHit {
        name: face.name.clone(),
        kind: SubshapeKind::Face,
        fingerprint: face.fingerprint,
        planar: face.planar,
        adjacency: face.adjacency.clone(),
        thread: Some(of.step),
        t: hit.t,
    }
}

/// Whether every face meeting `edge` at `point` faces away along `view`,
/// so the cut's cap drawn on their inner sides hides the edge.
fn behind_cap(mesh: &RichMesh, edge: &PickableEdge, point: Vec3, view: Vec3) -> bool {
    let mut met = false;
    for face in mesh.faces.iter().filter(|f| f.edges.contains(&edge.name)) {
        for [a, b, c] in face_triangles(mesh, face) {
            let touches = [(a, b), (b, c), (c, a)]
                .into_iter()
                .any(|(from, to)| point_segment_distance_3d(point, from, to) < MESH_SLACK);
            if !touches {
                continue;
            }
            if (b - a).cross(c - a).dot(view) < 0.0 {
                return false;
            }
            met = true;
        }
    }
    met
}

pub(super) fn face_triangles<'a>(
    mesh: &'a RichMesh,
    face: &PickableFace,
) -> impl Iterator<Item = [Vec3; 3]> + 'a {
    mesh.mesh.indices[face.start..face.start + face.count]
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(|i| mesh.mesh.vertices[i as usize]))
}

pub(super) fn point_segment_distance_3d(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let along = ((p - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
    p.distance(a + ab * along)
}

/// Whether any face lies strictly between the camera and an edge point.
/// Faces adjacent to the edge meet the ray at the point itself and do not
/// count as blockers.
fn edge_point_occluded(
    triangles: impl IntoIterator<Item = [Vec3; 3]>,
    origin: Vec3,
    point: Vec3,
    clip: Clip,
) -> bool {
    let distance = (point - origin).length();
    if distance < 1e-6 {
        return false;
    }
    let ray = Ray {
        origin,
        dir: (point - origin) / distance,
    };
    let limit = distance - (distance * 1e-3).max(MESH_SLACK);
    triangles.into_iter().any(|[a, b, c]| {
        ray_triangle(&ray, a, b, c)
            .is_some_and(|t| t < limit && clip.keeps(ray.origin + ray.dir * t))
    })
}

/// Distance from a point to a segment plus the normalized position along it.
#[must_use]
pub fn point_segment_distance(p: glam::Vec2, a: glam::Vec2, b: glam::Vec2) -> (f32, f32) {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq < 1e-12 {
        return ((p - a).length(), 0.0);
    }
    let along = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    ((p - (a + ab * along)).length(), along)
}
