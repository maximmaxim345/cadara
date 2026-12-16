//! A bounding volume hierarchy for each mesh and one over the placed meshes.
//! Each node skips its whole subtree by a relative offset, so a ray needs no stack
//! and placing a mesh in a different forest leaves all its links intact.

use std::collections::HashMap;

use glam::{Affine3A, Vec3};
use uuid::Uuid;

/// One storage buffer element in `bvh.wgsl`.
type Word = [u32; 4];

#[derive(Debug)]
pub(super) struct Bvh {
    bounds: Option<Bounds>,
    words: Vec<Word>,
}

#[derive(Debug)]
pub(super) struct Forest {
    roots: Vec<u32>,
    words: Vec<Word>,
}

#[derive(Debug, Default)]
pub(super) struct MeshCache {
    meshes: HashMap<Uuid, Bvh>,
}

impl MeshCache {
    /// Keep only sources in this geometry, including those whose placements changed.
    pub(super) fn assemble(
        &mut self,
        ids: &[Uuid],
        instances: &[(usize, Affine3A)],
        build: impl Fn(usize) -> Bvh,
    ) -> Forest {
        let mut previous = std::mem::take(&mut self.meshes);
        for (i, &id) in ids.iter().enumerate() {
            self.meshes
                .entry(id)
                .or_insert_with(|| previous.remove(&id).unwrap_or_else(|| build(i)));
        }
        let meshes: Vec<_> = ids.iter().map(|id| &self.meshes[id]).collect();
        Forest::new(&meshes, instances)
    }
}

impl Bvh {
    pub(super) fn build(positions: &[Vec3], indices: &[u32]) -> Self {
        let mut triangles: Vec<_> = indices
            .as_chunks::<3>()
            .0
            .iter()
            .enumerate()
            .map(|(index, triangle)| {
                let mut bounds = Bounds::EMPTY;
                for &vertex in triangle {
                    bounds.include(positions[vertex as usize]);
                }
                Item {
                    bounds,
                    index: index as u32,
                }
            })
            .collect();
        let mut words = Vec::with_capacity(triangles.len() * 2);
        let bounds = (!triangles.is_empty()).then(|| write_tree(&mut triangles, &mut words, 4));
        Self { bounds, words }
    }
}

impl Forest {
    #[cfg(target_arch = "wasm32")]
    pub(super) const fn from_words(roots: Vec<u32>, words: Vec<Word>) -> Self {
        Self { roots, words }
    }

    pub(super) fn new(meshes: &[&Bvh], instances: &[(usize, Affine3A)]) -> Self {
        let mut placed: Vec<_> = instances
            .iter()
            .enumerate()
            .filter_map(|(index, &(mesh, transform))| {
                Some(Item {
                    bounds: meshes[mesh].bounds?.placed(transform),
                    index: index as u32,
                })
            })
            .collect();
        let mut words = Vec::with_capacity(
            placed.len() * 4 + meshes.iter().map(|mesh| mesh.words.len()).sum::<usize>(),
        );
        if placed.is_empty() {
            words.push([0; 4]);
        } else {
            write_tree(&mut placed, &mut words, 1);
        }
        let roots = meshes
            .iter()
            .map(|mesh| {
                let first = words.len() as u32;
                words.extend_from_slice(&mesh.words);
                first
            })
            .collect();
        Self { roots, words }
    }

    pub(super) fn roots(&self) -> &[u32] {
        &self.roots
    }

    pub(super) fn bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.words)
    }
}

#[derive(Clone, Copy, Debug)]
struct Bounds {
    low: Vec3,
    high: Vec3,
}

impl Bounds {
    const EMPTY: Self = Self {
        low: Vec3::splat(f32::INFINITY),
        high: Vec3::splat(f32::NEG_INFINITY),
    };

    fn include(&mut self, point: Vec3) {
        self.low = self.low.min(point);
        self.high = self.high.max(point);
    }

    fn center(self) -> Vec3 {
        (self.low + self.high) * 0.5
    }

    fn placed(self, transform: Affine3A) -> Self {
        let center = transform.transform_point3(self.center());
        let extent = transform.matrix3.abs() * ((self.high - self.low) * 0.5);
        Self {
            low: center - extent,
            high: center + extent,
        }
    }
}

struct Item {
    bounds: Bounds,
    index: u32,
}

fn write_tree(items: &mut [Item], words: &mut Vec<Word>, leaf_size: usize) -> Bounds {
    let mut bounds = Bounds::EMPTY;
    let mut centers = Bounds::EMPTY;
    for item in &*items {
        bounds.include(item.bounds.low);
        bounds.include(item.bounds.high);
        centers.include(item.bounds.center());
    }
    // Keep grazing rays inside flat boxes after transforming and rounding.
    let pad = bounds.low.abs().max(bounds.high.abs()).max(Vec3::ONE) * (8.0 * f32::EPSILON);
    let first = words.len();
    words.push((bounds.low - pad).extend(0.0).to_array().map(f32::to_bits));
    words.push((bounds.high + pad).extend(0.0).to_array().map(f32::to_bits));
    if items.len() <= leaf_size {
        if leaf_size == 1 {
            words[first + 1][3] = items[0].index + 1;
        } else {
            words[first + 1][3] = items.len() as u32;
            let mut ids = [0; 4];
            for (id, item) in ids.iter_mut().zip(items) {
                *id = item.index;
            }
            words.push(ids);
        }
    } else {
        let axis = (centers.high - centers.low).max_position();
        let middle = centers.center()[axis];
        let mut split = 0;
        for i in 0..items.len() {
            if items[i].bounds.center()[axis] < middle {
                items.swap(i, split);
                split += 1;
            }
        }
        // Coincident centers or a midpoint rounded onto one end still need two children.
        if split == 0 || split == items.len() {
            split = items.len() / 2;
        }
        let (left, right) = items.split_at_mut(split);
        write_tree(left, words, leaf_size);
        write_tree(right, words, leaf_size);
    }
    words[first][3] = (words.len() - first) as u32;
    bounds
}
