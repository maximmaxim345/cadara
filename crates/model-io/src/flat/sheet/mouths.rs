//! Where a bore from the side, like that of a set screw, comes into the walls of a hole. A hole is
//! followed along its own walls only, so not through those edges.

use super::check::in_box;
use super::{Sheet, Wall};
use crate::path2::{apart, box_of, LEVEL};
use occara::shape::{Edge, Shape};
use std::collections::{HashMap, HashSet};

/// The share of the size of a hole an edge around it has at least when it is sampled.
const AROUND: f64 = 0.9;

type Bounds = [[f64; 2]; 2];

impl Sheet<'_> {
    /// Leaves the edges of such bores out of [`Wall::onward`].
    pub(super) fn close_mouths(&mut self) {
        let mut seen: HashSet<usize> = self.slants.iter().map(|(wall, _)| *wall).collect();
        for first in 0..self.walls.len() {
            if !seen.insert(first) {
                continue;
            }
            // Walls running straight down that lie side by side make up one closed or open band.
            let mut band = vec![first];
            let mut next = 0;
            while let Some(&wall) = band.get(next) {
                next += 1;
                for (hash, _) in self.walls[wall]
                    .edges
                    .iter()
                    .filter(|e| self.is_upright(e.0))
                {
                    let beside = &self.walls_at[hash];
                    band.extend(beside.iter().filter(|wall| seen.insert(**wall)));
                }
            }
            let mouths = self.mouths(&band);
            if !mouths.is_empty() {
                for wall in band {
                    let onward = &mut self.walls[wall].onward;
                    onward.retain(|edge| !mouths.contains(edge));
                }
            }
        }
    }

    /// Whether an edge runs straight down.
    fn is_upright(&self, edge: u64) -> bool {
        let marks = &self.marks_at[&edge];
        (marks.first()).is_some_and(|(at, _)| marks.iter().all(|(p, _)| apart(*at, *p) < LEVEL))
    }

    /// The edges of the loops around a band of `walls` that are too small to run around the hole.
    fn mouths(&self, walls: &[usize]) -> HashSet<u64> {
        let mut uses: HashMap<u64, usize> = HashMap::new();
        for (hash, _) in walls.iter().flat_map(|wall| &self.walls[*wall].edges) {
            *uses.entry(*hash).or_default() += 1;
        }
        let rim = |wall: &Wall, (hash, edge): &(u64, Edge)| {
            uses[hash] == 1 && !(self.is_upright(*hash) && wall.face.is_seam(edge))
        };
        let mut loops: Vec<Loop> = Vec::new();
        for wall in walls.iter().map(|wall| &self.walls[*wall]) {
            for (hash, edge) in wall.edges.iter().filter(|edge| rim(wall, edge)) {
                let ends = Shape::from_edge(edge).children();
                let mut whole = Loop {
                    edges: vec![*hash],
                    corners: ends.iter().map(Shape::identity_hash).collect(),
                };
                let touches = |other: &mut Loop| !other.corners.is_disjoint(&whole.corners);
                let joined: Vec<Loop> = loops.extract_if(.., touches).collect();
                for other in joined {
                    whole.edges.extend(other.edges);
                    whole.corners.extend(other.corners);
                }
                loops.push(whole);
            }
        }
        if loops.len() < 2 {
            return HashSet::new();
        }
        let edges: HashMap<u64, &Edge> = (walls.iter())
            .flat_map(|wall| &self.walls[*wall].edges)
            .map(|(hash, edge)| (*hash, edge))
            .collect();
        let bounds = |edges_of: &Loop| {
            let points = edges_of
                .edges
                .iter()
                .flat_map(|hash| self.along(*hash, edges[hash]));
            box_of(points).unwrap_or_default()
        };
        let bounds: Vec<Bounds> = loops.iter().map(bounds).collect();
        let whole = box_of(bounds.iter().flatten().copied()).unwrap_or_default();
        let around = |bounds: &Bounds| {
            (0..2).all(|axis| {
                let size = |[low, high]: &Bounds| high[axis] - low[axis];
                size(bounds) >= AROUND.mul_add(size(&whole), -LEVEL)
            })
        };
        let mouth = |edges: &[u64]| {
            let marks = || edges.iter().flat_map(|edge| &self.marks_at[edge]);
            let depths = || marks().map(|(_, depth)| *depth);
            let level = depths().fold(f64::MIN, f64::max) - depths().fold(f64::MAX, f64::min);
            level > LEVEL && self.leads_out(edges, walls, whole)
        };
        (loops.into_iter().zip(&bounds))
            .filter(|(small, bounds)| !around(bounds) && mouth(&small.edges))
            .flat_map(|(small, _)| small.edges)
            .collect()
    }

    /// Whether what meets a band of `walls` at `edges` reaches out of its box `whole`, as a bar in
    /// a window does not.
    fn leads_out(&self, edges: &[u64], walls: &[usize], whole: Bounds) -> bool {
        let out = |p: &[f64; 2]| !in_box(whole, *p, LEVEL);
        let mut beyond = (edges.iter().flat_map(|edge| &self.walls_at[edge]))
            .filter(|wall| !walls.contains(wall))
            .flat_map(|wall| &self.walls[*wall].edges)
            .flat_map(|(edge, _)| &self.marks_at[edge]);
        let sides = edges.iter().filter_map(|edge| self.rings_at.get(edge));
        let mut corners = (sides.flatten()).flat_map(|at| self.ring((at.0, 0)).bounds);
        beyond.any(|(p, _)| out(p)) || corners.any(|p| out(&p))
    }

    /// Points along an edge, dense enough for its size.
    fn along(&self, hash: u64, edge: &Edge) -> Vec<[f64; 2]> {
        let marks = &self.marks_at[&hash];
        if edge.is_line() {
            return marks.iter().map(|(p, _)| *p).collect();
        }
        let points = edge.sample(17).into_iter().flatten();
        points.map(|p| super::flattened(self.frame, &p)).collect()
    }
}

/// Edges that hang together.
struct Loop {
    edges: Vec<u64>,
    /// [`Shape::identity_hash`] of the vertices they end at.
    corners: HashSet<u64>,
}
