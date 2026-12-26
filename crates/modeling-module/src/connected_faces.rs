//! The faces that make up one hole, pocket, boss or run of fillets, read from the shape alone.

use nalgebra::Vector3;
use occara::shape::{Edge, Face, Shape, SurfaceType};
use std::collections::{HashMap, HashSet};

/// Fillets whose radii differ by less than this share of them count as one run.
const SAME_RADIUS: f64 = 1e-3;
/// Two pieces of one round face go around the same line to within this many mm.
const SAME_AXIS: f64 = 1e-3;

/// How the faces of one solid meet.
struct Meetings {
    faces: Vec<Face>,
    /// The faces around each edge, seams left out.
    around: HashMap<u64, Vec<usize>>,
    /// The edges between faces that run smoothly into each other.
    smooth: HashSet<u64>,
}

fn id(edge: &Edge) -> u64 {
    Shape::from_edge(edge).identity_hash()
}

impl Meetings {
    fn of(solid: &Shape) -> Self {
        let faces: Vec<Face> = solid.faces().collect();
        let mut around: HashMap<u64, Vec<usize>> = HashMap::new();
        for (index, face) in faces.iter().enumerate() {
            for edge in face.edges() {
                let owners = around.entry(id(&edge)).or_default();
                if !owners.contains(&index) {
                    owners.push(index);
                }
            }
        }
        let smooth = solid
            .smooth_edges()
            .iter()
            .map(Shape::identity_hash)
            .collect();
        Self {
            faces,
            around,
            smooth,
        }
    }

    fn index_of(&self, face: &Face) -> Option<usize> {
        let face = Shape::from_face(face);
        self.faces
            .iter()
            .position(|f| Shape::from_face(f).is_same(&face))
    }

    fn faces_at(&self, indices: &[usize]) -> Vec<Face> {
        indices.iter().map(|i| self.faces[*i].clone()).collect()
    }

    /// The faces across each edge of the face at `index`, with that edge.
    fn neighbors(&self, index: usize) -> impl Iterator<Item = (u64, usize)> + '_ {
        self.faces[index]
            .edges()
            .map(|edge| id(&edge))
            .flat_map(move |edge| {
                self.around[&edge]
                    .iter()
                    .filter(move |other| **other != index)
                    .map(move |other| (edge, *other))
            })
    }

    /// The faces reached from `start` through the edges `crosses` lets pass, sorted.
    fn reached(&self, start: usize, crosses: impl Fn(u64, usize) -> bool) -> Vec<usize> {
        let mut seen = vec![false; self.faces.len()];
        seen[start] = true;
        let mut reached = vec![start];
        let mut next = 0;
        while let Some(&index) = reached.get(next) {
            next += 1;
            for (edge, other) in self.neighbors(index) {
                if !seen[other] && crosses(edge, other) {
                    seen[other] = true;
                    reached.push(other);
                }
            }
        }
        reached.sort_unstable();
        reached
    }

    /// The radius of the face at `index` when it is round and runs smoothly into others on two sides.
    fn round_radius(&self, index: usize) -> Option<f64> {
        let radius = match self.faces[index].surface_type()? {
            SurfaceType::Cylinder { radius, .. } | SurfaceType::Sphere { radius } => radius,
            SurfaceType::Torus { minor, .. } => minor,
            _ => return None,
        };
        (self.smooth_edges(index).count() >= 2).then_some(radius)
    }

    fn smooth_edges(&self, index: usize) -> impl Iterator<Item = Edge> + '_ {
        let face = &self.faces[index];
        face.edges()
            .filter(|edge| !face.is_seam(edge) && self.smooth.contains(&id(edge)))
    }

    /// The radius of the face at `index` when it rounds an edge or corner, `None` for other faces.
    fn fillet_radius(&self, index: usize) -> Option<f64> {
        self.round_radius(index)
            .filter(|radius| !self.turns_half(index, *radius))
    }

    /// Whether the round face at `index`, with the pieces it may be split into along its axis, turns by half a turn.
    /// The round end of a slot and the wall of a hole or boss do, and no fillet between two faces.
    fn turns_half(&self, index: usize, radius: f64) -> bool {
        if self.is_closed_wall(index) {
            return true;
        }
        let lines: HashSet<u64> = (0..self.faces.len())
            .flat_map(|i| self.smooth_edges(i))
            .filter(Edge::is_line)
            .map(|edge| id(&edge))
            .collect();
        let pieces = self.reached(index, |edge, other| {
            lines.contains(&edge) && self.has_radius(other, radius)
        });
        let normals: Vec<[f64; 3]> = pieces
            .iter()
            .flat_map(|piece| {
                let face = &self.faces[*piece];
                self.smooth_edges(*piece)
                    .filter(Edge::is_line)
                    .filter_map(|edge| {
                        let normal = face.normal_at(&edge.endpoints()?.0.point())?;
                        Some(<[f64; 3]>::from(normal.get_components()))
                    })
            })
            .collect();
        normals.iter().enumerate().any(|(i, a)| {
            normals[i + 1..]
                .iter()
                .any(|b| (0..3).map(|k| a[k] * b[k]).sum::<f64>() < -0.9999)
        })
    }

    /// Whether the face at `index` is a cylinder closed around its axis.
    fn is_closed_wall(&self, index: usize) -> bool {
        let face = &self.faces[index];
        matches!(face.surface_type(), Some(SurfaceType::Cylinder { .. }))
            && face.edges().any(|edge| face.is_seam(&edge))
    }

    fn has_radius(&self, index: usize, radius: f64) -> bool {
        self.round_radius(index)
            .is_some_and(|r| (r - radius).abs() < radius * SAME_RADIUS)
    }

    /// The round faces of one radius running smoothly into the one at `start`.
    fn round_run(&self, start: usize, radius: f64) -> Vec<usize> {
        self.reached(start, |edge, other| {
            self.smooth.contains(&edge) && self.has_radius(other, radius)
        })
    }

    /// Whether the faces at `a` and `b`, which run smoothly into each other, are pieces of one cylinder, cone or ball.
    fn is_same_round(&self, a: usize, b: usize) -> bool {
        let [a, b] = [&self.faces[a], &self.faces[b]];
        let around_one_line = || {
            let (Some(a), Some(b)) = (a.revolution_axis(), b.revolution_axis()) else {
                return false;
            };
            let [from, to] =
                [a.location(), b.location()].map(|p| Vector3::new(p.x(), p.y(), p.z()));
            let along = Vector3::from(<[f64; 3]>::from(a.direction().get_components()));
            (to - from).cross(&along).norm() < SAME_AXIS
        };
        let near = |a: f64, b: f64| (a - b).abs() < a.abs() * SAME_RADIUS;
        match (a.surface_type(), b.surface_type()) {
            (
                Some(SurfaceType::Cylinder { radius: a, .. }),
                Some(SurfaceType::Cylinder { radius: b, .. }),
            )
            | (
                Some(SurfaceType::Cone { half_angle: a, .. }),
                Some(SurfaceType::Cone { half_angle: b, .. }),
            ) => near(a, b) && around_one_line(),
            (Some(SurfaceType::Sphere { radius: a }), Some(SurfaceType::Sphere { radius: b })) => {
                near(a, b)
            }
            _ => false,
        }
    }

    /// The faces around the one at `start` up to the holes in other faces they come out of,
    /// as the walls and floor of a pocket or all of a closed void, `None` when no such border closes them in.
    fn enclosed(&self, start: usize) -> Option<Vec<usize>> {
        let outer: Vec<HashSet<u64>> = self
            .faces
            .iter()
            .map(|face| {
                face.outer_wire().map_or_default(|wire| {
                    Shape::from_wire(&wire).edges().map(|e| id(&e)).collect()
                })
            })
            .collect();
        let reached = self.reached(start, |edge, other| outer[other].contains(&edge));
        let shell = self.reached(start, |_, _| true);
        (reached.len() < shell.len() || !self.is_outer(&shell)).then_some(reached)
    }

    /// Whether the faces of `shell` hold the solid from outside instead of around a void in it.
    fn is_outer(&self, shell: &[usize]) -> bool {
        let lowest = |index: &usize| {
            Shape::from_face(&self.faces[*index])
                .enclosing_box()
                .map_or(f64::INFINITY, |(low, _)| low[0])
        };
        (0..self.faces.len())
            .min_by(|a, b| lowest(a).total_cmp(&lowest(b)))
            .is_some_and(|outermost| shell.contains(&outermost))
    }
}

/// `face` of `solid` with the faces it runs smoothly into, and those they run into.
pub fn smooth_faces(solid: &Shape, face: &Face) -> Vec<Face> {
    let meetings = Meetings::of(solid);
    let Some(start) = meetings.index_of(face) else {
        return vec![face.clone()];
    };
    let smooth = meetings.reached(start, |edge, _| meetings.smooth.contains(&edge));
    meetings.faces_at(&smooth)
}

/// `face` of `solid` with the other pieces of the cylinder, cone or ball it is part of.
pub fn round_pieces(solid: &Shape, face: &Face) -> Vec<Face> {
    let meetings = Meetings::of(solid);
    let Some(start) = meetings.index_of(face) else {
        return vec![face.clone()];
    };
    let pieces = meetings.reached(start, |edge, other| {
        meetings.smooth.contains(&edge) && meetings.is_same_round(start, other)
    });
    meetings.faces_at(&pieces)
}

/// Whether one of `picks` runs smoothly into a face of `solid` that is not among them.
pub fn parts_smooth_faces(solid: &Shape, picks: &[Shape]) -> bool {
    let meetings = Meetings::of(solid);
    let picked: Vec<bool> = meetings
        .faces
        .iter()
        .map(|face| {
            let face = Shape::from_face(face);
            picks.iter().any(|pick| pick.is_same(&face))
        })
        .collect();
    (0..picked.len())
        .filter(|index| picked[*index])
        .any(|index| {
            meetings
                .neighbors(index)
                .any(|(edge, other)| !picked[other] && meetings.smooth.contains(&edge))
        })
}

/// `picks` of `solid` with the fillets they run smoothly into where the edge between them can't stay, as `keeps` tells
/// for the edge, the face that moves and the one beside it. `None` when that face is no fillet.
pub fn with_fillets(
    solid: &Shape,
    picks: &[Shape],
    keeps: impl Fn(&Edge, &Face, &Face) -> bool,
) -> Option<Vec<Shape>> {
    let meetings = Meetings::of(solid);
    let mut picked: Vec<usize> = picks
        .iter()
        .filter_map(|pick| meetings.index_of(&pick.as_face()?))
        .collect();
    let mut next = 0;
    while let Some(&index) = picked.get(next) {
        next += 1;
        for edge in meetings.smooth_edges(index) {
            for &other in &meetings.around[&id(&edge)] {
                if picked.contains(&other)
                    || keeps(&edge, &meetings.faces[index], &meetings.faces[other])
                {
                    continue;
                }
                meetings.fillet_radius(other)?;
                picked.push(other);
            }
        }
    }
    Some(
        meetings
            .faces_at(&picked)
            .iter()
            .map(Shape::from_face)
            .collect(),
    )
}

/// `face` of `solid` with the faces that make up one hole, pocket, boss or run of fillets with it,
/// alone when it belongs to none.
pub fn connected_faces(solid: &Shape, face: &Face) -> Vec<Face> {
    let meetings = Meetings::of(solid);
    let Some(start) = meetings.index_of(face) else {
        return vec![face.clone()];
    };
    let fillets = |radius| meetings.round_run(start, radius);
    let connected = meetings
        .fillet_radius(start)
        .map(fillets)
        .or_else(|| meetings.enclosed(start))
        .or_else(|| meetings.round_radius(start).map(fillets))
        .unwrap_or_else(|| vec![start]);
    meetings.faces_at(&connected)
}
