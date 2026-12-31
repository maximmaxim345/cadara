//! CPU ray picking over a [`RichMesh`]: pure math, no GPU readback, so it
//! behaves identically on native and WASM.

use std::cell::Cell;
use std::collections::HashSet;
use std::ops::ControlFlow;

use super::camera::Camera;
use glam::{DVec3, Vec3};
use model_mesh::names_around::NamesAround;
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

/// Distance `t` along the ray to the triangle, `None` when missed. Backface
/// culling is off.
///
/// Swapping the ends of a side only flips the sign of its value, also after
/// rounding, so two triangles sharing a side never both miss a ray that meets it.
///
/// A triangle seen edge-on can still have its hit placed beside it by rounding. Such a hit is a
/// miss.
#[must_use]
pub fn ray_triangle(ray: &Ray, v0: Vec3, v1: Vec3, v2: Vec3) -> Option<f32> {
    let dir = ray.dir.as_dvec3();
    let [a, b, c] = [v0, v1, v2].map(|v| v.as_dvec3() - ray.origin.as_dvec3());
    let side = |from: DVec3, to: DVec3| dir.dot(from.cross(to));
    let weights = DVec3::new(side(b, c), side(c, a), side(a, b));
    if weights.min_element() < 0.0 && weights.max_element() > 0.0 {
        return None;
    }
    let det = weights.element_sum();
    if det.abs() < 1e-9 {
        return None;
    }
    let t = weights.dot(DVec3::new(a.dot(dir), b.dot(dir), c.dot(dir))) / det;
    #[expect(clippy::cast_possible_truncation, reason = "the mesh is f32 as well")]
    let t = t as f32;
    if t <= 1e-6 {
        return None;
    }
    let at = ray.origin + ray.dir * t;
    let beside = (v0.min(v1).min(v2) - at).max(at - v0.max(v1).max(v2));
    (beside.max_element() <= t * HIT_ROUNDING).then_some(t)
}

/// How far beside its triangle's box a hit may lie, as a share of its distance.
const HIT_ROUNDING: f32 = 2e-4;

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
    /// The point hit, in the model.
    pub at: Vec3,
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
    let face = face_hit(mesh, &screen_ray(camera, cursor, bounds), clip);
    edge_beside(mesh, camera, cursor, bounds, clip, radius, face.as_ref())
        .map(|edge| edge.hit)
        .or(face)
}

/// The nearest visible edge within `radius` logical pixels, `None` in the middle half of a
/// narrow `face` under the cursor.
pub(super) fn edge_beside(
    mesh: &RichMesh,
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
    clip: Clip,
    radius: f32,
    face: Option<&PickHit>,
) -> Option<NearEdge> {
    let probe = Probe::new(mesh, camera, cursor, bounds, clip);
    let nothing = NamesAround::default();
    let bounding = face
        .and_then(|hit| {
            let mut faces = mesh.faces.iter();
            faces.find(|f| f.fingerprint == hit.fingerprint && f.name == hit.name)
        })
        .map_or(&nothing, |face| &face.edges);
    let near = near_edges_of(&probe, radius, |edge| bounding.contains(&edge.name));
    let width = strip_width(&probe, bounding, &near, radius);
    // The edge wins whenever it is itself visible: no face may lie strictly
    // in front of the edge's own hit point. Comparing against the face hit
    // under the cursor instead would let an adjacent face steal the pick
    // along most of the edge.
    near.first()
        .filter(|edge| width.is_none_or(|width| edge.distance <= width * STRIP_EDGE_SHARE))
        .map(Near::named)
}

/// Share of a narrow face's screen width next to each of its edges where the edge wins.
pub(super) const STRIP_EDGE_SHARE: f32 = 0.25;

/// Screen width of the face under the cursor, which the edges `bounding` bound, when under four pick radii: from
/// its own edge nearest the cursor to the nearer of its own edges on the other
/// side within `radius` and its nearest visible boundary straight across the
/// cursor, which is the same edge on a round face.
fn strip_width(probe: &Probe, bounding: &NamesAround, near: &[Near], radius: f32) -> Option<f32> {
    let mut own = near.iter().filter(|e| bounding.contains(&e.edge.name));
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
        .segments_within(reach)
        .chunk_by(|a, b| a.0 == b.0)
        .map(|segments| (&probe.mesh.edges[segments[0].0], segments))
        .filter(|(edge, _)| bounding.contains(&edge.name))
        .flat_map(|(edge, segments)| {
            segments.iter().filter_map(move |(_, first)| {
                let (distance, point) = probe.crossing(edge, *first, across)?;
                (distance <= reach).then_some((distance, edge, point))
            })
        })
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
    let probe = Probe::new(mesh, camera, cursor, bounds, clip);
    near_edges_of(&probe, radius, |_| true)
        .into_iter()
        .map(|near| near.named())
        .collect()
}

/// A [`NearEdge`] that names its edge only once it is asked to.
struct Near<'a> {
    edge: &'a PickableEdge,
    distance: f32,
    toward: glam::Vec2,
    /// How far from the camera its nearest point lies.
    t: f32,
    /// Its nearest point.
    at: Vec3,
}

impl Near<'_> {
    fn named(&self) -> NearEdge {
        NearEdge {
            hit: self.hit(),
            distance: self.distance,
            toward: self.toward,
        }
    }

    fn hit(&self) -> PickHit {
        PickHit {
            name: self.edge.name.clone(),
            kind: SubshapeKind::Edge,
            fingerprint: self.edge.fingerprint,
            planar: true,
            adjacency: self.edge.adjacency.to_vec(),
            t: self.t,
            thread: None,
            at: self.at,
        }
    }
}

/// [`near_edges`] of `probe`'s cursor, but for edges that are not `wanted` and lie farther from
/// it than the ones drawn over the nearest.
fn near_edges_of<'a>(
    probe: &Probe<'a>,
    radius: f32,
    mut wanted: impl FnMut(&PickableEdge) -> bool,
) -> Vec<Near<'a>> {
    let mut candidates: Vec<_> = probe
        .segments_within(radius)
        .into_iter()
        .filter_map(|(edge, first)| {
            let spot = probe.beside(&probe.mesh.edges[edge], first)?;
            (spot.distance <= radius).then_some((edge, spot))
        })
        .collect();
    // Nearest first, so the visibility checks of an edge stop at its first visible segment.
    candidates.sort_by(|(_, a), (_, b)| a.distance.total_cmp(&b.distance));
    let mut near: Vec<Near> = Vec::new();
    let mut settled = HashSet::new();
    for (at, spot) in candidates {
        if settled.contains(&at) {
            continue;
        }
        let edge = &probe.mesh.edges[at];
        let over_nearest = near
            .first()
            .is_none_or(|nearest| spot.distance - nearest.distance < OVERLAP_PX);
        if !over_nearest && !wanted(edge) {
            settled.insert(at);
        } else if probe.visible(edge, spot.point) {
            // A hidden edge behind the one under the cursor must not take its place.
            settled.insert(at);
            near.push(Near {
                edge,
                distance: spot.distance,
                toward: spot.toward,
                t: spot.t,
                at: spot.point,
            });
        }
    }
    // Of edges drawn over each other, the one nearest the camera comes first.
    if let Some(front) = near
        .iter()
        .take_while(|e| e.distance - near[0].distance < OVERLAP_PX)
        .enumerate()
        .min_by(|(_, a), (_, b)| a.t.total_cmp(&b.t))
        .map(|(i, _)| i)
    {
        near[..=front].rotate_right(1);
    }
    near
}

/// The point of an edge's segment nearest the cursor on screen.
struct Beside {
    /// How far it lies from the cursor, and where from there, in logical pixels.
    distance: f32,
    toward: glam::Vec2,
    point: Vec3,
    /// How far from the camera it lies.
    t: f32,
}

/// The cursor and view that edge searches measure against.
struct Probe<'a> {
    mesh: &'a RichMesh,
    ray: Ray,
    view_proj: glam::Mat4,
    bounds: iced::Rectangle,
    cursor: glam::Vec2,
    clip: Clip,
    /// The first index of the triangle that hid a point last, which often hides the next one.
    blocker: Cell<Option<usize>>,
}

impl<'a> Probe<'a> {
    fn new(
        mesh: &'a RichMesh,
        camera: &Camera,
        cursor: iced::Point,
        bounds: iced::Rectangle,
        clip: Clip,
    ) -> Self {
        count(|work| work.picks += 1);
        Self {
            mesh,
            ray: screen_ray(camera, cursor, bounds),
            view_proj: camera.view_projection_matrix(),
            bounds,
            cursor: glam::Vec2::new(cursor.x, cursor.y),
            clip,
            blocker: Cell::new(None),
        }
    }

    /// Every segment of an edge that may come within `reach` logical pixels of the cursor, as
    /// its edge and its first point there, in the mesh's order.
    fn segments_within(&self, reach: f32) -> Vec<(usize, usize)> {
        let around = Around::new(self, reach + AROUND_MARGIN_PX);
        let mut found = Vec::new();
        self.mesh.pick_index().visit_segments(
            |min, max| around.meets(min, max).then_some(0.0),
            |edge, first| {
                found.push((edge, first));
                ControlFlow::Continue(())
            },
        );
        count(|work| work.segments += found.len() as u64);
        found.sort_unstable();
        found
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

    /// The point nearest the cursor of the segment of `edge` from its point `first`.
    fn beside(&self, edge: &PickableEdge, first: usize) -> Option<Beside> {
        let (a, b) = (edge.polyline[first], edge.polyline[first + 1]);
        let (a_px, b_px) = (self.to_pixels(a)?, self.to_pixels(b)?);
        let (distance, along) = point_segment_distance(self.cursor, a_px, b_px);
        let origin = self.ray.origin;
        let (a_t, b_t) = ((a - origin).length(), (b - origin).length());
        Some(Beside {
            distance,
            toward: a_px.lerp(b_px, along) - self.cursor,
            point: a + (b - a) * along,
            t: (b_t - a_t).mul_add(along, a_t),
        })
    }

    /// Whether the model hides no part of `edge` at `point`.
    fn visible(&self, edge: &PickableEdge, point: Vec3) -> bool {
        let origin = self.ray.origin;
        let cutting = !self.clip.planes().is_empty();
        let hidden_by_cut = || {
            let beside = triangles_beside(self.mesh, edge, point);
            // An edge in a cutting plane borders the cap instead of lying behind it.
            (!self.clip.cuts_at(point) && behind_cap(&beside, point - origin))
                || cut_away(&beside, [point; 2], &self.clip)
        };
        self.clip.keeps(point) && !self.hidden_from(origin, point) && !(cutting && hidden_by_cut())
    }

    /// Whether any face lies strictly between the camera and an edge point.
    /// Faces adjacent to the edge meet the ray at the point itself and do not
    /// count as blockers.
    fn hidden_from(&self, origin: Vec3, point: Vec3) -> bool {
        let mesh = self.mesh;
        let distance = (point - origin).length();
        if distance < 1e-6 {
            return false;
        }
        let ray = Ray {
            origin,
            dir: (point - origin) / distance,
        };
        let limit = distance - (distance * 1e-3).max(MESH_SLACK);
        let mut looked = 0;
        let mut hides = |start: usize| {
            looked += 1;
            let [a, b, c] = corners(mesh, start);
            let outward = (b - a).cross(c - a);
            ray_triangle(&ray, a, b, c).is_some_and(|t| {
                t < limit && self.clip.keeps_face(ray.origin + ray.dir * t, outward)
            })
        };
        let mut hidden = self.blocker.get().is_some_and(&mut hides);
        if !hidden {
            let boxes = BoxRay::new(mesh, &ray);
            mesh.pick_index().visit_triangles(
                |min, max| boxes.enter(min, max, limit),
                |_, start| {
                    if !hides(start) {
                        return ControlFlow::Continue(());
                    }
                    hidden = true;
                    self.blocker.set(Some(start));
                    ControlFlow::Break(())
                },
            );
        }
        count(|work| work.triangles += looked);
        hidden
    }

    /// Where the screen line from the cursor along `dir` crosses the segment of `edge` from its
    /// point `first`: the distance in logical pixels and the edge's point there.
    fn crossing(&self, edge: &PickableEdge, first: usize, dir: glam::Vec2) -> Option<(f32, Vec3)> {
        let (a, b) = (edge.polyline[first], edge.polyline[first + 1]);
        let (a_px, b_px) = (self.to_pixels(a)?, self.to_pixels(b)?);
        let ab = b_px - a_px;
        let denominator = dir.perp_dot(ab);
        if denominator.abs() < 1e-9 {
            return None;
        }
        let to_a = a_px - self.cursor;
        let distance = to_a.perp_dot(ab) / denominator;
        let along = to_a.perp_dot(dir) / denominator;
        (distance >= 0.0 && (0.0..=1.0).contains(&along)).then(|| (distance, a + (b - a) * along))
    }
}

/// Screen distance under which two edges count as drawn over each other.
pub(super) const OVERLAP_PX: f32 = 0.5;

/// Slack around the pixels a pick reaches for rounding between world and screen space.
const AROUND_MARGIN_PX: f32 = 2.0;

/// The part of space drawn within some pixels of the cursor.
struct Around {
    /// Positive where a point in front of the camera lies inside the left, right, bottom and top.
    sides: [glam::Vec4; 4],
}

impl Around {
    fn new(probe: &Probe, reach: f32) -> Self {
        let (bounds, m) = (probe.bounds, probe.view_proj);
        let (low, high) = (probe.cursor - reach, probe.cursor + reach);
        let x = |px: f32| 2.0f32.mul_add((px - bounds.x) / bounds.width, -1.0);
        let y = |px: f32| 2.0f32.mul_add(-((px - bounds.y) / bounds.height), 1.0);
        Self {
            sides: [
                m.row(0) - m.row(3) * x(low.x),
                m.row(3) * x(high.x) - m.row(0),
                m.row(1) - m.row(3) * y(high.y),
                m.row(3) * y(low.y) - m.row(1),
            ],
        }
    }

    /// Whether a point in front of the camera in the box may lie within the pixels.
    fn meets(&self, min: Vec3, max: Vec3) -> bool {
        let (middle, half) = ((min + max) / 2.0, (max - min) / 2.0);
        self.sides.iter().all(|side| {
            let normal = side.truncate();
            let reach = normal.abs().dot(half);
            let rounding = (normal.abs().dot(middle.abs()) + reach + side.w.abs()) * 1e-5;
            normal.dot(middle) + side.w + reach + rounding >= 0.0
        })
    }
}

/// A ray to test boxes against before the triangles in them.
struct BoxRay {
    origin: Vec3,
    inverse: Vec3,
    /// How far around a box a triangle in it may still be hit, for rounding.
    slack: f32,
}

impl BoxRay {
    fn new(mesh: &RichMesh, ray: &Ray) -> Self {
        let slack = mesh.bounds().map_or(0.0, |(min, max)| {
            let away = (ray.origin - (min + max) / 2.0).length();
            // Farther than any hit lies beside its triangle, so no box holding one is missed.
            ((max - min).length() + away) * HIT_ROUNDING * 1.25
        });
        Self {
            origin: ray.origin,
            inverse: ray.dir.recip(),
            slack,
        }
    }

    /// Where the ray enters the box, `None` when it misses it or enters it past `limit`.
    fn enter(&self, min: Vec3, max: Vec3, limit: f32) -> Option<f32> {
        let (mut from, mut to) = (0.0_f32, limit + self.slack);
        for axis in 0..3 {
            let a = (min[axis] - self.slack - self.origin[axis]) * self.inverse[axis];
            let b = (max[axis] + self.slack - self.origin[axis]) * self.inverse[axis];
            // A NaN means the ray runs along the widened side, where no triangle of the box lies.
            from = from.max(a.min(b));
            to = to.min(a.max(b));
        }
        (from <= to).then_some(from)
    }
}

fn corners(mesh: &RichMesh, first: usize) -> [Vec3; 3] {
    [first, first + 1, first + 2].map(|i| mesh.mesh.vertices[mesh.mesh.indices[i] as usize])
}

/// Nearest face along the ray that `clip` keeps, ignoring edges.
#[must_use]
pub fn face_hit(mesh: &RichMesh, ray: &Ray, clip: Clip) -> Option<PickHit> {
    let boxes = BoxRay::new(mesh, ray);
    // Of triangles hit at the same place, the first one in the mesh.
    let nearest: Cell<Option<(f32, usize, usize)>> = Cell::new(None);
    let mut looked = 0;
    mesh.pick_index().visit_triangles(
        |min, max| boxes.enter(min, max, nearest.get().map_or(f32::INFINITY, |(t, ..)| t)),
        |face, start| {
            looked += 1;
            let [a, b, c] = corners(mesh, start);
            let outward = (b - a).cross(c - a);
            // While a plane cuts, inner sides draw as its cap, which never picks.
            let behind = !clip.planes().is_empty() && outward.dot(ray.dir) > 0.0;
            if let Some(t) = ray_triangle(ray, a, b, c)
                .filter(|t| !behind && clip.keeps_face(ray.origin + ray.dir * *t, outward))
            {
                if nearest
                    .get()
                    .is_none_or(|(best, first, _)| t < best || (t <= best && start < first))
                {
                    nearest.set(Some((t, start, face)));
                }
            }
            ControlFlow::Continue(())
        },
    );
    count(|work| work.triangles += looked);
    let (t, _, face) = nearest.get()?;
    let face = &mesh.faces[face];
    Some(PickHit {
        name: face.name.clone(),
        kind: SubshapeKind::Face,
        fingerprint: face.fingerprint,
        planar: face.planar,
        adjacency: face.adjacency.to_vec(),
        t,
        thread: None,
        at: ray.origin + ray.dir * t,
    })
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
        adjacency: face.adjacency.to_vec(),
        thread: Some(of.step),
        t: hit.t,
        at: hit.at,
    }
}

/// The triangles of the faces meeting `edge` at `point`.
pub(super) fn triangles_beside(
    mesh: &RichMesh,
    edge: &PickableEdge,
    point: Vec3,
) -> Vec<[Vec3; 3]> {
    let mut beside = Vec::new();
    let rounding = (point.abs().max_element() * 1e-5).max(MESH_SLACK * 0.1);
    let near = Vec3::splat(MESH_SLACK + rounding);
    mesh.pick_index().visit_triangles(
        |min, max| (point.cmpge(min - near).all() && point.cmple(max + near).all()).then_some(0.0),
        |face, start| {
            let [a, b, c] = corners(mesh, start);
            let touches = [(a, b), (b, c), (c, a)]
                .into_iter()
                .any(|(from, to)| point_segment_distance_3d(point, from, to) < MESH_SLACK);
            if touches && mesh.faces[face].edges.contains(&edge.name) {
                beside.push([a, b, c]);
            }
            ControlFlow::Continue(())
        },
    );
    beside
}

/// Whether every triangle `beside` an edge faces away along `view`,
/// so the cut's cap drawn on their inner sides hides the edge.
fn behind_cap(beside: &[[Vec3; 3]], view: Vec3) -> bool {
    !beside.is_empty()
        && beside
            .iter()
            .all(|[a, b, c]| (b - a).cross(c - a).dot(view) >= 0.0)
}

/// Whether the piece of an edge between `ends` lies on a plane that removes the body it bounds,
/// whose triangles are `beside` it.
pub(super) fn cut_away(beside: &[[Vec3; 3]], ends: [Vec3; 2], clip: &Clip) -> bool {
    clip.touches(ends)
        && !beside.is_empty()
        && !beside
            .iter()
            .any(|[a, b, c]| clip.reaches([*a, *b, *c], (b - a).cross(c - a)))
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

/// Whether neither the model nor `clip` hides the world point `at`.
pub(super) fn point_visible(
    mesh: &RichMesh,
    camera: &Camera,
    bounds: iced::Rectangle,
    at: Vec3,
    clip: Clip,
) -> bool {
    let Some(px) = super::sketch_picks::to_screen(camera, bounds, at) else {
        return false;
    };
    if !clip.keeps(at) {
        return false;
    }
    let origin = screen_ray(camera, iced::Point::new(px.x, px.y), bounds).origin;
    let distance = (at - origin).length();
    if distance < 1e-6 {
        return true;
    }
    let ray = Ray {
        origin,
        dir: (at - origin) / distance,
    };
    // Faces meeting at the point hide nothing.
    let limit = distance - (distance * 1e-3).max(MESH_SLACK);
    let boxes = BoxRay::new(mesh, &ray);
    let mut visible = true;
    mesh.pick_index().visit_triangles(
        |min, max| boxes.enter(min, max, limit),
        |_, start| {
            let [a, b, c] = corners(mesh, start);
            let outward = (b - a).cross(c - a);
            let hides = ray_triangle(&ray, a, b, c)
                .is_some_and(|t| t < limit && clip.keeps_face(ray.origin + ray.dir * t, outward));
            if hides {
                visible = false;
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(())
        },
    );
    visible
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

/// What the picks of this thread looked at since it started, for tests that bound it.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Work {
    /// How many times the edges near a cursor were searched.
    pub picks: u64,
    /// The edge segments measured against a cursor.
    pub segments: u64,
    /// The triangles tested against a ray.
    pub triangles: u64,
}

thread_local! {
    static WORK: Cell<Work> = const {
        Cell::new(Work {
            picks: 0,
            segments: 0,
            triangles: 0,
        })
    };
}

fn count(add: impl FnOnce(&mut Work)) {
    WORK.with(|work| {
        let mut done = work.get();
        add(&mut done);
        work.set(done);
    });
}

/// [`Work`] so far.
#[doc(hidden)]
#[must_use]
pub fn work() -> Work {
    WORK.with(Cell::get)
}
