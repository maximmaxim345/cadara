//! What the crate reads from a solid once, for every direction it is seen from.

use crate::math::{atan2, tan};
use crate::sides::{find_sides, Side};
use crate::vector::{across, cross, dot, length, scale, sub, unit, V3};
use occara::shape::{Edge, Face, MeshError, Shape, SurfaceType};
use std::collections::HashMap;
use std::ops::Range;

/// The surface of a face, as far as its outline can be drawn exactly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Surface {
    Plane,
    Cylinder {
        at: V3,
        axis: V3,
        radius: f64,
    },
    /// The radius at the height h along the axis from `at` is `slope * (h - apex)`, and may be negative.
    Cone {
        at: V3,
        axis: V3,
        slope: f64,
        apex: f64,
    },
    Sphere {
        center: V3,
        radius: f64,
    },
    Free,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelFace {
    pub surface: Surface,
    /// The triangles of the face in [`Solid::triangles`].
    pub triangles: Range<usize>,
    /// How far the triangles lie from the face at most, going by how the normals lean along their sides.
    pub off: f64,
}

/// The curve of an edge, as far as it can be drawn exactly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EdgeCurve {
    Line,
    Circle { center: V3, axis: V3, radius: f64 },
    Free,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelEdge {
    pub curve: EdgeCurve,
    /// The edge's side of the triangles.
    pub points: Vec<V3>,
    /// Points on the edge's curve itself, [`Self::finer`] for each segment of `points`, for an edge
    /// that is neither a line nor a circle and that `points` leave by more than a little.
    pub fine: Vec<V3>,
    pub finer: usize,
    /// How far `points` lie from the edge's curve at most, going by how far it turns.
    pub off: f64,
    /// How far the triangles of the faces beside it lie from them at most.
    pub beside: f64,
    /// Per segment of a smooth edge the triangles on both sides, empty for a sharp edge.
    pub sides: Vec<[Side; 2]>,
    pub smooth: bool,
    /// Whether one face lies on both sides.
    pub seam: bool,
}

/// The triangles, edges and faces of one body.
#[derive(Debug, Clone, PartialEq)]
pub struct Solid {
    pub(crate) vertices: Vec<V3>,
    pub(crate) normals: Vec<[f32; 3]>,
    pub(crate) triangles: Vec<[u32; 3]>,
    pub(crate) faces: Vec<ModelFace>,
    pub(crate) edges: Vec<ModelEdge>,
    /// Whether the faces enclose the solid, so one seen from behind never hides a line another doesn't.
    pub(crate) closed: bool,
}

impl Solid {
    /// Reads every solid of `shape`, or `shape` as one open body when it holds none.
    ///
    /// # Errors
    /// Returns [`MeshError`] when the kernel can't triangulate the shape.
    pub fn read_all(shape: &Shape) -> Result<Vec<Self>, MeshError> {
        let solids = shape.solids();
        if solids.is_empty() {
            return Ok(vec![Self::read(shape)?]);
        }
        solids.iter().map(Self::read).collect()
    }

    /// Reads `shape` as one body, from the triangles it holds or, when it holds none at
    /// [`crate::DEFLECTION`], after making them.
    ///
    /// # Errors
    /// Returns [`MeshError`] when the kernel can't triangulate the shape.
    pub fn read(shape: &Shape) -> Result<Self, MeshError> {
        shape.triangulate_bounded(crate::DEFLECTION)?;
        let mesh = shape.mesh_mapped_with_normals(crate::DEFLECTION)?;
        let (vertices, mut normals) = (mesh.vertices().to_vec(), mesh.normals().to_vec());
        let mut triangles: Vec<[u32; 3]> = mesh
            .indices()
            .as_chunks()
            .0
            .iter()
            .map(|triangle: &[usize; 3]| triangle.map(|i| i as u32))
            .collect();
        let closed = shape.is_closed_solid();
        if closed && inside_out(&vertices, &triangles) {
            for [_, b, c] in &mut triangles {
                std::mem::swap(b, c);
            }
            for normal in &mut normals {
                *normal = normal.map(|n| -n);
            }
        }

        let edges = Edges::of(shape);
        let mut owners: Vec<Vec<u32>> = vec![Vec::new(); edges.kernel.len()];
        let mut seam = vec![false; edges.kernel.len()];
        let mut faces = Vec::new();
        let mut kernel_faces = Vec::new();
        for ((face, span), number) in shape.faces().zip(mesh.face_spans()).zip(0_u32..) {
            let range = span.start / 3..(span.start + span.count) / 3;
            for edge in face.edges() {
                if let Some(index) = edges.index_of(&Shape::from_edge(&edge)) {
                    owners[index].push(number);
                    seam[index] |= face.is_seam(&edge);
                }
            }
            let surface = surface(&face, &vertices, &normals, &triangles[range.clone()]);
            let off = if surface == Surface::Plane {
                0.0
            } else {
                face_off(&vertices, &normals, &triangles[range.clone()])
            };
            faces.push(ModelFace {
                surface,
                triangles: range,
                off,
            });
            kernel_faces.push(face);
        }
        // The kernel can also call an edge between two faces a seam, when one of them is closed there.
        for (seam, owners) in seam.iter_mut().zip(&owners) {
            *seam &= owners.iter().all(|owner| *owner == owners[0]);
        }
        let mut smooth = edges.smooth(shape);
        // The kernel compares the one face beside the border of an open body with itself.
        for ((smooth, owners), seam) in smooth.iter_mut().zip(&owners).zip(&seam) {
            *smooth &= owners.len() > 1 || *seam;
        }

        let mut model_edges: Vec<ModelEdge> = edges
            .kernel
            .iter()
            .zip(mesh.edge_polylines())
            .enumerate()
            .map(|(index, (edge, points))| {
                let curve = curve(edge);
                let off = edge_off(points, curve);
                let owner = owners[index]
                    .first()
                    .map(|&owner| &kernel_faces[owner as usize]);
                let (finer, fine) = match owner {
                    Some(face) if curve == EdgeCurve::Free => fine(face, edge, points.len(), off),
                    _ => (1, Vec::new()),
                };
                ModelEdge {
                    curve,
                    points: points.to_vec(),
                    fine,
                    finer,
                    off,
                    beside: owners[index]
                        .iter()
                        .map(|&owner| faces[owner as usize].off)
                        .fold(0.0, f64::max),
                    sides: Vec::new(),
                    smooth: smooth[index],
                    seam: seam[index],
                }
            })
            .collect();
        find_sides(&mut model_edges, &owners, &faces, &vertices, &triangles);
        Ok(Self {
            vertices,
            normals,
            triangles,
            faces,
            edges: model_edges,
            closed,
        })
    }

    /// The corners of its triangles, in the frame it was read in.
    #[must_use]
    pub fn vertices(&self) -> &[[f64; 3]] {
        &self.vertices
    }

    /// Input to the projection of one placement, counting the solid, its
    /// vertices, triangles, faces and the samples used to project its edges.
    #[must_use]
    pub fn projection_items(&self) -> usize {
        let mesh = 1 + self.vertices.len() + self.triangles.len() + self.faces.len();
        self.edges.iter().fold(mesh, |total, edge| {
            total.saturating_add(edge.points.len().saturating_mul(edge.finer).max(1))
        })
    }

    pub(crate) fn normal(&self, vertex: u32) -> V3 {
        self.normals[vertex as usize].map(f64::from)
    }
}

/// The edges of a shape, to be found again from a face or a list of the kernel.
struct Edges {
    kernel: Vec<Edge>,
    shapes: Vec<Shape>,
    by_hash: HashMap<u64, Vec<usize>>,
}

impl Edges {
    fn of(shape: &Shape) -> Self {
        let kernel: Vec<Edge> = shape.edges().collect();
        let shapes: Vec<Shape> = kernel.iter().map(Shape::from_edge).collect();
        let mut by_hash: HashMap<u64, Vec<usize>> = HashMap::new();
        for (index, edge) in shapes.iter().enumerate() {
            by_hash.entry(edge.identity_hash()).or_default().push(index);
        }
        Self {
            kernel,
            shapes,
            by_hash,
        }
    }

    fn index_of(&self, edge: &Shape) -> Option<usize> {
        let same = self.by_hash.get(&edge.identity_hash())?;
        same.iter()
            .copied()
            .find(|&index| self.shapes[index].is_same(edge))
    }

    /// Per edge whether the faces beside it meet without a corner.
    fn smooth(&self, shape: &Shape) -> Vec<bool> {
        let mut smooth = vec![false; self.kernel.len()];
        for edge in shape.smooth_edges() {
            if let Some(index) = self.index_of(&edge) {
                smooth[index] = true;
            }
        }
        smooth
    }
}

/// Whether the triangles of a closed solid look into it, by the sign of the volume they enclose.
fn inside_out(vertices: &[V3], triangles: &[[u32; 3]]) -> bool {
    let Some(&origin) = vertices.first() else {
        return false;
    };
    let volume: f64 = triangles
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|i| sub(vertices[i as usize], origin));
            dot(a, cross(b, c))
        })
        .sum();
    volume < 0.0
}

/// How many points per segment the curve of a free edge needs, and those points. `points` counts
/// those of its polyline, which leaves the curve by `off`.
fn fine(face: &Face, edge: &Edge, points: usize, off: f64) -> (usize, Vec<V3>) {
    // Two hundredths of a millimeter on the sheet is what a fine pen shows at 10:1.
    let finer = (off / 0.002).sqrt().ceil().clamp(1.0, 8.0) as usize;
    if finer == 1 {
        return (1, Vec::new());
    }
    let fine = face.edge_curve_points(edge, finer);
    if fine.len() == (points - 1) * finer + 1 {
        (finer, fine)
    } else {
        (1, Vec::new())
    }
}

/// How far a chord of `length` lies from an arc that turns by the angle between `a` and `b` along it.
fn bulge(length: f64, a: V3, b: V3) -> f64 {
    let turn = atan2(crate::vector::length(cross(a, b)), dot(a, b));
    length * tan(turn / 4.0) / 2.0
}

fn face_off(vertices: &[V3], normals: &[[f32; 3]], triangles: &[[u32; 3]]) -> f64 {
    let mut off = 0.0_f64;
    for triangle in triangles {
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (triangle[i] as usize, triangle[j] as usize);
            let (na, nb) = (normals[a].map(f64::from), normals[b].map(f64::from));
            // At a tip the normals say nothing about how the face bends.
            if a < b && dot(na, nb) > 0.5 {
                let side = sub(vertices[b], vertices[a]);
                // Only the part of a side that rises from the face bends. A long side of a cylinder has little of it.
                off = off.max((dot(side, na).abs() + dot(side, nb).abs()) / 8.0);
            }
        }
    }
    off
}

fn edge_off(points: &[V3], curve: EdgeCurve) -> f64 {
    match curve {
        EdgeCurve::Line => 0.0,
        EdgeCurve::Circle { center, .. } => points
            .windows(2)
            .map(|p| {
                let chord = length(sub(p[1], p[0]));
                bulge(chord, sub(p[0], center), sub(p[1], center))
            })
            .fold(0.0, f64::max),
        // The curve turns by about as much along a segment as between it and the next.
        EdgeCurve::Free => points
            .windows(3)
            .map(|p| {
                let (a, b) = (sub(p[1], p[0]), sub(p[2], p[1]));
                bulge(length(a).max(length(b)), a, b)
            })
            .fold(0.0, f64::max),
    }
}

fn curve(edge: &Edge) -> EdgeCurve {
    if edge.is_line() {
        return EdgeCurve::Line;
    }
    match (edge.circle_axis(), edge.circle_radius()) {
        (Some(axis), Some(radius)) => EdgeCurve::Circle {
            center: axis.location().get_coordinates().into(),
            axis: axis.direction().get_components().into(),
            radius,
        },
        _ => EdgeCurve::Free,
    }
}

fn surface(face: &Face, vertices: &[V3], normals: &[[f32; 3]], triangles: &[[u32; 3]]) -> Surface {
    let used = || triangles.iter().flatten().map(|&i| i as usize);
    let on_axis = || Some(face.revolution_axis()?.location().get_coordinates().into());
    match face.surface_type() {
        Some(SurfaceType::Plane { .. }) => Surface::Plane,
        Some(SurfaceType::Cylinder { axis, radius }) => {
            on_axis().map_or(Surface::Free, |at| Surface::Cylinder { at, axis, radius })
        }
        Some(SurfaceType::Cone { axis, half_angle }) => on_axis()
            .and_then(|at| cone(at, axis, half_angle, used().map(|i| vertices[i])))
            .unwrap_or(Surface::Free),
        Some(SurfaceType::Sphere { radius }) => {
            let of = |i: usize| (vertices[i], normals[i].map(f64::from));
            sphere(radius, || used().map(of)).unwrap_or(Surface::Free)
        }
        _ => Surface::Free,
    }
}

/// The cone around `axis` through `at` that holds `points`, whose farthest from the axis settles which way it opens.
fn cone(at: V3, axis: V3, half_angle: f64, points: impl Iterator<Item = V3>) -> Option<Surface> {
    let (mut widest, mut narrowest) = ((f64::NEG_INFINITY, 0.0), (f64::INFINITY, 0.0));
    for point in points {
        let from = sub(point, at);
        let (radius, height) = (length(across(from, axis)), dot(from, axis));
        if radius > widest.0 {
            widest = (radius, height);
        }
        if radius < narrowest.0 {
            narrowest = (radius, height);
        }
    }
    let rise = widest.1 - narrowest.1;
    if rise.abs() < 1e-9 {
        return None;
    }
    let slope = tan(half_angle).abs() * rise.signum();
    Some(Surface::Cone {
        at,
        axis,
        slope,
        apex: widest.1 - widest.0 / slope,
    })
}

/// The sphere of `radius` through the points of a face, given with their normals. The kernel's
/// face doesn't say its center, which lies on the inner side of a ball and the outer of a hollow.
fn sphere<P: Iterator<Item = (V3, V3)>>(radius: f64, points: impl Fn() -> P) -> Option<Surface> {
    let (first, normal) = points().find_map(|(p, n)| Some((p, unit(n)?)))?;
    let [inner, outer] = [radius, -radius].map(|depth| sub(first, scale(normal, depth)));
    let off = |center: V3| {
        points()
            .map(|(p, _)| (length(sub(p, center)) - radius).abs())
            .fold(0.0, f64::max)
    };
    let center = if off(inner) <= off(outer) {
        inner
    } else {
        outer
    };
    Some(Surface::Sphere { center, radius })
}
