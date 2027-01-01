//! The lines of cosmetic threads: a helix on the wall of a hole and an arc around each of its
//! flat openings, the sign for a thread on a drawing.

use modeling_module::persistent_data::{BuiltModel, WallThread};
use modeling_module::VIEW_DEFLECTION;
use nalgebra::{Point3, Vector3};
use occara::shape::{Face, FaceSpan, Shape};
use std::collections::{HashMap, HashSet};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::iter::successors;

/// A vertex or a point of a line in the kernel's precision.
type Exact = [f64; 3];

/// The triangles of the flat faces beside each edge, by the identity of the edge.
type FlatBeside<'a> = HashMap<u64, Vec<&'a [u32]>>;

/// Turns one wall shows at most, a longer thread skips some.
const MAX_TURNS: f64 = 100.0;

/// Straight pieces of an arc, which leaves a quarter of the circle open.
const ARC_STEPS: u32 = 54;

/// Radii and distances up to this far apart count as equal, in mm.
const SAME: f64 = 1e-6;

/// The lines of every thread in `built`, whose faces hold `spans` of the `indices` into `nodes`.
pub fn lines(
    built: &BuiltModel,
    nodes: &[Exact],
    indices: &[u32],
    spans: &[FaceSpan],
) -> Vec<Vec<Exact>> {
    if built.threads.is_empty() {
        return Vec::new();
    }
    let faces: Vec<(Face, &[u32])> = spans
        .iter()
        .zip(built.shape.faces())
        .map(|(span, face)| (face, &indices[span.start..span.start + span.count]))
        .collect();
    let mut flat = FlatBeside::new();
    for (face, triangles) in &faces {
        if face.surface().as_plane().is_some() {
            for edge in face.edges() {
                let id = Shape::from_edge(&edge).identity_hash();
                flat.entry(id).or_default().push(triangles);
            }
        }
    }
    let cut = edges_of_cut_threads(built);
    let mut lines = Vec::new();
    for (face, triangles) in &faces {
        // A wall a real thread was cut into shows that one.
        if face
            .edges()
            .any(|edge| cut.contains(&Shape::from_edge(&edge).identity_hash()))
        {
            continue;
        }
        let thread = built
            .names
            .live_of(&Shape::from_face(face))
            .and_then(|(name, _)| built.thread_on(name));
        let Some((thread, wall)) = thread.zip(Wall::of(face)) else {
            continue;
        };
        let thread = thread.on_wall(wall.radius * 2.0);
        lines.extend(wall.helix(thread.pitch, nodes, triangles));
        if thread.diameter > thread.bore {
            lines.extend(wall.arcs(thread.diameter / 2.0, face, &flat, nodes));
        }
    }
    lines
}

/// The edges of the faces a Thread step cut, by identity.
fn edges_of_cut_threads(built: &BuiltModel) -> HashSet<u64> {
    let cut = |face: &Face| {
        let name = built.names.name_of(&Shape::from_face(face));
        name.is_some_and(|name| name.thread_face().is_some())
    };
    built
        .shape
        .faces()
        .filter(cut)
        .flat_map(|face| face.edges().collect::<Vec<_>>())
        .map(|edge| Shape::from_edge(&edge).identity_hash())
        .collect()
}

/// The helix of `thread` on the walls of `cut`, the material a hole takes away.
pub fn cut_lines(cut: &Shape, thread: &WallThread) -> Vec<Vec<Exact>> {
    let _ = cut.triangulate_bounded(VIEW_DEFLECTION);
    let Ok(mapped) = cut.mesh_mapped(VIEW_DEFLECTION) else {
        return Vec::new();
    };
    let indices: Vec<u32> = mapped.indices().iter().map(|i| *i as u32).collect();
    let mut lines = Vec::new();
    for (span, face) in mapped.face_spans().iter().zip(cut.faces()) {
        // The cut has no names, so its other walls differ from the bore by their width only.
        let bore = |wall: &Wall| (wall.radius - thread.bore / 2.0).abs() < SAME;
        if let Some(wall) = Wall::of(&face).filter(bore) {
            let triangles = &indices[span.start..span.start + span.count];
            lines.extend(wall.helix(thread.pitch, mapped.vertices(), triangles));
        }
    }
    lines
}

/// The cylinder a thread is cut into.
struct Wall {
    start: Point3<f64>,
    axis: Vector3<f64>,
    /// Across the axis, `y` a quarter turn counterclockwise from `x`.
    x: Vector3<f64>,
    y: Vector3<f64>,
    length: f64,
    radius: f64,
}

impl Wall {
    /// The wall of `face`, `None` unless it is a cylinder.
    fn of(face: &Face) -> Option<Self> {
        let radius = face.cylinder_radius()?;
        let span = face.cylinder_span()?;
        let start = Point3::from(span.start);
        let along = Point3::from(span.end) - start;
        let axis = along.try_normalize(SAME)?;
        let across = if axis.x.abs() < 0.9 {
            Vector3::x()
        } else {
            Vector3::y()
        };
        let x = axis.cross(&across).normalize();
        Some(Self {
            start,
            axis,
            x,
            y: axis.cross(&x),
            length: along.norm(),
            radius,
        })
    }

    /// A right-hand helix rising `pitch` per turn, cut to the `triangles` of the wall.
    fn helix(&self, pitch: f64, nodes: &[Exact], triangles: &[u32]) -> Vec<Vec<Exact>> {
        if pitch <= SAME {
            return Vec::new();
        }
        let pitch = pitch * (self.length / pitch / MAX_TURNS).ceil().max(1.0);
        let mut lines = Vec::new();
        for triangle in triangles.as_chunks::<3>().0 {
            let corners = [0, 1, 2].map(|i| Point3::from(nodes[triangle[i] as usize]));
            let turned = corners.map(|p| {
                let out = p - self.start;
                out.dot(&self.y).atan2(out.dot(&self.x)) / TAU
            });
            // The turns each corner lies above the helix, whole numbers being on it.
            let above = [0, 1, 2].map(|i| {
                let from_first = turned[i] - turned[0];
                let turn = turned[0] + from_first - from_first.round();
                (corners[i] - self.start).dot(&self.axis) / pitch - turn
            });
            let first = above.iter().copied().fold(f64::INFINITY, f64::min).ceil();
            let last = above.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            for turn in successors(Some(first), |t| Some(t + 1.0)).take_while(|t| *t <= last) {
                let crossed: Vec<Exact> = [(0, 1), (1, 2), (2, 0)]
                    .into_iter()
                    .filter(|&(a, b)| (above[a] < turn) != (above[b] < turn))
                    .map(|(a, b)| {
                        let t = (turn - above[a]) / (above[b] - above[a]);
                        (corners[a] + (corners[b] - corners[a]) * t).into()
                    })
                    .collect();
                if crossed.len() == 2 {
                    lines.push(crossed);
                }
            }
        }
        lines
    }

    /// Three quarters of a circle of `radius` around each round edge of the wall `face`, where
    /// the flat faces beside the edge hold it.
    fn arcs(
        &self,
        radius: f64,
        face: &Face,
        flat: &FlatBeside<'_>,
        nodes: &[Exact],
    ) -> Vec<Vec<Exact>> {
        let mut lines = Vec::new();
        for edge in face.edges() {
            let round = edge
                .circle_radius()
                .is_some_and(|r| (r - self.radius).abs() < SAME);
            let Some(center) = edge.circle_axis().filter(|_| round) else {
                continue;
            };
            let (cx, cy, cz) = center.location().get_coordinates();
            let center = Point3::new(cx, cy, cz);
            // Far fewer than the faces have, which may hold many holes.
            let near = |t: &[Point3<f64>; 3]| {
                [self.x, -self.x, self.y, -self.y]
                    .iter()
                    .all(|way| t.iter().any(|p| (p - center).dot(way) <= radius))
            };
            let beside: Vec<[Point3<f64>; 3]> = flat
                .get(&Shape::from_edge(&edge).identity_hash())
                .into_iter()
                .flatten()
                .flat_map(|triangles| triangles.as_chunks::<3>().0)
                .map(|t| [0, 1, 2].map(|i| Point3::from(nodes[t[i] as usize])))
                .filter(near)
                .collect();
            let at = |step: u32| {
                let angle = 3.0 * FRAC_PI_2 * f64::from(step) / f64::from(ARC_STEPS);
                center + (self.x * angle.cos() + self.y * angle.sin()) * radius
            };
            let mut line: Vec<Exact> = Vec::new();
            for step in 0..ARC_STEPS {
                let (from, to) = (at(step), at(step + 1));
                if beside
                    .iter()
                    .any(|t| holds(t, &nalgebra::center(&from, &to)))
                {
                    if line.is_empty() {
                        line.push(from.into());
                    }
                    line.push(to.into());
                } else if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
            }
            if !line.is_empty() {
                lines.push(line);
            }
        }
        lines
    }
}

/// Whether `p`, a point in the plane of `triangle`, lies inside it.
fn holds(triangle: &[Point3<f64>; 3], p: &Point3<f64>) -> bool {
    let [a, b, c] = triangle;
    let normal = (b - a).cross(&(c - a));
    [(a, b), (b, c), (c, a)]
        .into_iter()
        .all(|(from, to)| (to - from).cross(&(p - from)).dot(&normal) >= 0.0)
}
