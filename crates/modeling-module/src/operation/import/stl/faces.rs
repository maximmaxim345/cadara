//! The flat faces of a mesh, each of the triangles in one plane that touch.

use super::mesh::{after, Mesh};
use super::Corner;
use crate::step_error::ImportError;
use nalgebra::Vector3;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

/// A plane by a point and its normal of length 1.
#[derive(Clone, Copy)]
pub(super) struct Plane {
    pub(super) point: Corner,
    pub(super) normal: Vector3<f64>,
}

impl Plane {
    pub(super) fn distance(&self, at: Corner) -> f64 {
        (at - self.point).dot(&self.normal).abs()
    }
}

/// The faces of a mesh, each of triangles in one plane that touch.
pub(super) struct Regions {
    /// The region each triangle belongs to.
    of: Vec<usize>,
    pub(super) planes: Vec<Plane>,
    /// The first triangle of each region.
    pub(super) first: Vec<usize>,
}

impl Regions {
    pub(super) fn of(mesh: &Mesh) -> Self {
        let count = mesh.triangles.len();
        let areas: Vec<f64> = (0..count).map(|t| mesh.normal(t).norm()).collect();
        // The largest triangle gives the plane of its face best.
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by(|a, b| areas[*b].total_cmp(&areas[*a]));
        let mut regions = Self {
            of: vec![usize::MAX; count],
            planes: Vec::new(),
            first: Vec::new(),
        };
        for seed in order {
            if regions.of[seed] != usize::MAX {
                continue;
            }
            let [point, ..] = mesh.at(seed);
            // A triangle without an area lies in the plane of a neighbor, which took it in before,
            // unless its corners lie apart from every plane.
            let normal = mesh
                .normal(seed)
                .try_normalize(0.0)
                .unwrap_or_else(Vector3::z);
            let mut plane = Plane { point, normal };
            let mut grown = regions.grown(mesh, seed, &plane);
            if grown.len() > 1 {
                let summed: Vector3<f64> = grown.iter().map(|t| mesh.normal(*t)).sum();
                let corners = || grown.iter().flat_map(|t| mesh.at(*t));
                let middle = corners().map(|at| at.coords).sum::<Vector3<f64>>();
                #[expect(clippy::cast_precision_loss, reason = "the triangles are limited")]
                let middle = middle / corners().count() as f64;
                if let Some(normal) = summed.try_normalize(0.0) {
                    let fitted = Plane {
                        point: middle.into(),
                        normal,
                    };
                    let again = regions.grown(mesh, seed, &fitted);
                    if again.len() >= grown.len() {
                        (plane, grown) = (fitted, again);
                    }
                }
            }
            for triangle in grown {
                regions.of[triangle] = regions.planes.len();
            }
            regions.planes.push(plane);
            regions.first.push(seed);
        }
        regions
    }

    /// The triangles around `seed` in `plane` that no region holds yet.
    fn grown(&self, mesh: &Mesh, seed: usize, plane: &Plane) -> Vec<usize> {
        let mut grown = vec![seed];
        let mut reached = HashSet::from([seed]);
        let mut open = VecDeque::from([seed]);
        while let Some(triangle) = open.pop_front() {
            for next in mesh.neighbors(triangle) {
                if self.of[next] != usize::MAX || reached.contains(&next) {
                    continue;
                }
                let corners = mesh.at(next);
                let flat = corners
                    .iter()
                    .all(|at| plane.distance(*at) <= mesh.rounding);
                let longest = (0..3).map(|i| (corners[i] - corners[(i + 1) % 3]).norm());
                let longest = longest.fold(0.0, f64::max);
                let normal = mesh.normal(next);
                // The normal of a sliver is rounding alone.
                let sliver = normal.norm() <= longest * mesh.rounding * 4.0;
                if flat && (sliver || normal.dot(&plane.normal) > 0.0) {
                    reached.insert(next);
                    grown.push(next);
                    open.push_back(next);
                }
            }
        }
        grown
    }

    /// Whether `side` leads out of the region of its triangle.
    fn bounds(&self, mesh: &Mesh, side: usize) -> bool {
        self.of[mesh.across(side) / 3] != self.of[side / 3]
    }

    /// The corners around each region and its holes.
    fn loops(&self, mesh: &Mesh) -> Vec<Vec<Vec<u32>>> {
        let mut loops = vec![Vec::new(); self.planes.len()];
        let mut walked = vec![false; 3 * mesh.triangles.len()];
        for start in 0..walked.len() {
            if walked[start] || !self.bounds(mesh, start) {
                continue;
            }
            let mut around = Vec::new();
            let mut side = start;
            while !std::mem::replace(&mut walked[side], true) {
                around.push(mesh.ends(side).0);
                side = self.next(mesh, side);
            }
            loops[self.of[start / 3]].push(around);
        }
        loops
    }

    /// The side around a region that follows `side`, found by turning around the corner between
    /// them through the triangles of the region.
    fn next(&self, mesh: &Mesh, side: usize) -> usize {
        let mut next = after(side);
        while !self.bounds(mesh, next) {
            next = after(mesh.across(next));
        }
        next
    }

    /// The corners around each region and its holes, without those in the middle of an edge.
    pub(super) fn outlines(&self, mesh: &Mesh) -> Result<Vec<Vec<Vec<u32>>>, ImportError> {
        let mut loops = self.loops(mesh);
        let mut straight = straight(mesh, &loops);
        for around in loops.iter().flatten() {
            // The border of a face without a width keeps its corners.
            if around.iter().filter(|c| !straight.contains(c)).count() < 3 {
                for corner in around {
                    straight.remove(corner);
                }
            }
        }
        for around in loops.iter_mut().flatten() {
            around.retain(|corner| !straight.contains(corner));
        }
        if meets_itself(mesh, &loops) {
            return Err(ImportError::MeetsItself);
        }
        Ok(loops)
    }
}

/// Whether an edge joins more than two faces or the border of a face touches itself where the
/// surface does, which the kernel takes for no solid.
fn meets_itself(mesh: &Mesh, loops: &[Vec<Vec<u32>>]) -> bool {
    let mut edges = HashSet::new();
    loops.iter().any(|loops| {
        let mut places = HashMap::new();
        loops.iter().any(|around| {
            around
                .iter()
                .zip(around.iter().cycle().skip(1))
                .any(|edge| {
                    let at = mesh.corners[*edge.0 as usize].coords.map(f64::to_bits);
                    let own = *places.entry(at).or_insert(edge.0);
                    own != edge.0 || !edges.insert(edge)
                })
        })
    })
}

/// The corners left out where an edge runs straight on through them.
fn straight(mesh: &Mesh, loops: &[Vec<Vec<u32>>]) -> HashSet<u32> {
    let mut beside: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for around in loops.iter().flatten() {
        for (a, b) in around.iter().zip(around.iter().cycle().skip(1)) {
            beside.entry(*a).or_default().insert(*b);
            beside.entry(*b).or_default().insert(*a);
        }
    }
    let ends = |corner: u32| beside[&corner].len() != 2;
    let mut out = HashSet::new();
    for start in beside.keys().copied().filter(|corner| ends(*corner)) {
        for first in &beside[&start] {
            let mut chain = vec![start, *first];
            while let [.., before, last] = chain[..] {
                if ends(last) {
                    break;
                }
                let next = beside[&last].iter().find(|next| **next != before);
                chain.push(*next.expect("two corners lie beside it"));
            }
            // Its other end finds the same chain.
            if (chain[0], chain[1]) <= (chain[chain.len() - 1], chain[chain.len() - 2]) {
                leave_out(mesh, &chain, &mut out);
            }
        }
    }
    out
}

/// Adds the corners between the ends of `chain` that lie on the line between those it keeps.
fn leave_out(mesh: &Mesh, chain: &[u32], out: &mut HashSet<u32>) {
    let [first, between @ .., last] = chain else {
        return;
    };
    let at = |corner: u32| mesh.corners[corner as usize];
    let (from, to) = (at(*first), at(*last));
    let along = (to - from).try_normalize(0.0).unwrap_or_default();
    let off = |corner: &u32| {
        let beside = at(*corner) - from;
        (beside - along * beside.dot(&along)).norm()
    };
    let farthest =
        (0..between.len()).max_by(|a, b| off(&between[*a]).total_cmp(&off(&between[*b])));
    let Some(farthest) = farthest else {
        return;
    };
    if off(&between[farthest]) <= mesh.rounding {
        out.extend(between);
    } else {
        leave_out(mesh, &chain[..farthest + 2], out);
        leave_out(mesh, &chain[farthest + 1..], out);
    }
}
