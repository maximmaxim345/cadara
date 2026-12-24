//! Finds the triangles on both sides of a smooth edge.

use crate::solid::{ModelEdge, ModelFace};
use crate::vector::{length, sub, V3};
use std::collections::HashMap;

/// The triangle of a face at a segment of its boundary, as vertices of the solid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Side {
    pub ends: [u32; 2],
    pub third: u32,
}

/// Numbers places, one closer than a quarter of [`CELL`] to another being the same.
#[derive(Default)]
struct Places {
    cells: HashMap<[i64; 3], Vec<(V3, u32)>>,
    count: u32,
}

const CELL: f64 = 1e-4;

impl Places {
    fn cell(at: V3, shift: f64) -> [i64; 3] {
        at.map(|v| (v / CELL + shift).floor() as i64)
    }

    fn find(&self, place: V3) -> Option<u32> {
        let low = Self::cell(place, -0.5);
        (0..8)
            .filter_map(|corner| {
                let [x, y, z] = [corner & 1, corner >> 1 & 1, corner >> 2];
                self.cells.get(&[low[0] + x, low[1] + y, low[2] + z])
            })
            .flatten()
            .find(|(at, _)| length(sub(*at, place)) < CELL / 4.0)
            .map(|(_, number)| *number)
    }

    fn number(&mut self, place: V3) -> u32 {
        self.find(place).unwrap_or_else(|| {
            let number = self.count;
            self.count += 1;
            self.cells
                .entry(Self::cell(place, 0.0))
                .or_default()
                .push((place, number));
            number
        })
    }
}

/// Fills [`ModelEdge::sides`] of the smooth edges, by finding the edge's points among the
/// vertices of its faces. An edge whose triangles aren't all found keeps none.
pub fn find_sides(
    edges: &mut [ModelEdge],
    owners: &[Vec<u32>],
    faces: &[ModelFace],
    vertices: &[V3],
    triangles: &[[u32; 3]],
) {
    let mut places = Places::default();
    let mut touched = vec![false; faces.len()];
    let wanted: Vec<Vec<u32>> = edges
        .iter()
        .zip(owners)
        .map(|(edge, owners)| {
            if !edge.smooth || edge.seam || owners.len() != 2 {
                return Vec::new();
            }
            for &owner in owners {
                touched[owner as usize] = true;
            }
            edge.points.iter().map(|&p| places.number(p)).collect()
        })
        .collect();
    if places.count == 0 {
        return;
    }

    // Per face and two places the triangle with a side between them.
    let mut between: HashMap<(u32, u32, u32), Side> = HashMap::new();
    for (face, number) in faces.iter().zip(0_u32..) {
        if !touched[number as usize] {
            continue;
        }
        let mut place_of: HashMap<u32, Option<u32>> = HashMap::new();
        for triangle in &triangles[face.triangles.clone()] {
            let found = triangle.map(|v| {
                *place_of
                    .entry(v)
                    .or_insert_with(|| places.find(vertices[v as usize]))
            });
            for (i, j, k) in [(0, 1, 2), (1, 2, 0), (2, 0, 1)] {
                if let (Some(a), Some(b)) = (found[i], found[j]) {
                    let side = |i: usize, j: usize| Side {
                        ends: [triangle[i], triangle[j]],
                        third: triangle[k],
                    };
                    between.insert((number, a, b), side(i, j));
                    between.insert((number, b, a), side(j, i));
                }
            }
        }
    }
    for ((edge, owners), wanted) in edges.iter_mut().zip(owners).zip(wanted) {
        let sides: Option<Vec<[Side; 2]>> = wanted
            .windows(2)
            .map(|pair| {
                let beside = |owner: u32| between.get(&(owner, pair[0], pair[1])).copied();
                Some([beside(owners[0])?, beside(owners[1])?])
            })
            .collect();
        edge.sides = sides.unwrap_or_default();
    }
}
