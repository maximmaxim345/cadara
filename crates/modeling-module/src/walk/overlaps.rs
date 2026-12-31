//! The pairs of solids known not to overlap each other.

use super::{compound_of, united};
use occara::shape::Shape;
use std::collections::HashSet;

/// The kernel's tolerance for coincident points, `Precision::Confusion`.
const CONFUSION: f64 = 1e-7;

pub(super) type BoundingBox = Option<([f64; 3], [f64; 3])>;

/// The pairs of solids known not to overlap each other, carried from walk to walk so a rebuild tests only the
/// pairs holding a solid the earlier walk didn't test.
#[derive(Clone, Default)]
pub(super) struct Overlaps {
    /// Each solid as the shapes standing for it, a solid of a saved walk and its copy in the walk resumed from it.
    solids: Vec<Vec<Shape>>,
    apart: HashSet<(usize, usize)>,
}

/// Solids as the arguments of one boolean, since a boolean gets an argument that overlaps itself wrong.
pub(super) struct Arguments {
    /// Whether the fuse leaves the solids as they are, so another one can follow when it fails.
    pub(super) intact: bool,
    /// The solids that overlap no other in one compound, then every other solid alone.
    pub(super) shapes: Vec<Shape>,
    alone: Vec<Shape>,
}

impl Arguments {
    /// Every one of `solids` as an argument of its own.
    pub(super) fn alone(solids: &[Shape], intact: bool) -> Self {
        Self {
            intact,
            shapes: solids.to_vec(),
            alone: solids.to_vec(),
        }
    }

    /// `pieces` cut from the solids, fused into one shape, `None` when the fuse fails.
    pub(super) fn united(&self, pieces: &[Shape]) -> Option<Shape> {
        let alone: Vec<BoundingBox> = self.alone.iter().map(Shape::bounding_box).collect();
        // A piece lies in the box of its solid, so only pieces near a solid that went alone may overlap.
        let (near, far): (Vec<Shape>, Vec<Shape>) = pieces.iter().cloned().partition(|piece| {
            let piece = piece.bounding_box();
            alone.iter().any(|solid| !boxes_apart(&piece, solid))
        });
        let mut shapes = near;
        if !far.is_empty() {
            shapes.insert(0, compound_of(&far));
        }
        united(&shapes)
    }
}

impl Overlaps {
    /// `solids` as the arguments of one boolean, `None` when no two of them overlap.
    pub(super) fn arguments(&mut self, solids: &[Shape]) -> Option<Arguments> {
        let overlapping = self.overlapping(solids);
        if !overlapping.contains(&true) {
            return None;
        }
        let (mut apart, mut alone) = (Vec::new(), Vec::new());
        for (solid, overlapping) in solids.iter().zip(overlapping) {
            if overlapping {
                alone.push(solid.clone());
            } else {
                apart.push(solid.clone());
            }
        }
        let mut shapes = match apart.as_slice() {
            [] => Vec::new(),
            [solid] => vec![solid.clone()],
            _ => vec![compound_of(&apart)],
        };
        shapes.extend(alone.iter().cloned());
        Some(Arguments {
            intact: false,
            shapes,
            alone,
        })
    }

    /// Which of `solids` overlap another of them.
    fn overlapping(&mut self, solids: &[Shape]) -> Vec<bool> {
        // The box of a curved solid takes long, and one solid has none to overlap.
        if solids.len() < 2 {
            return vec![false; solids.len()];
        }
        let boxes: Vec<_> = solids.iter().map(Shape::bounding_box).collect();
        let mut indices = vec![None; solids.len()];
        let mut unknown = Vec::new();
        for i in 0..solids.len() {
            for j in i + 1..solids.len() {
                if boxes_apart(&boxes[i], &boxes[j]) {
                    continue;
                }
                let a = *indices[i].get_or_insert_with(|| self.index(&solids[i]));
                let b = *indices[j].get_or_insert_with(|| self.index(&solids[j]));
                let key = (a.min(b), a.max(b));
                if !self.apart.contains(&key) {
                    unknown.push((key, i, j));
                }
            }
        }
        let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
        for &(_, i, j) in &unknown {
            match groups.last_mut() {
                Some((solid, partners)) if *solid == i => partners.push(j),
                _ => groups.push((i, vec![j])),
            }
        }
        let found: HashSet<(usize, usize)> =
            overlapping_pairs(solids, &groups).into_iter().collect();
        let mut overlapping = vec![false; solids.len()];
        for &(i, j) in &found {
            overlapping[i] = true;
            overlapping[j] = true;
        }
        self.apart.extend(
            unknown
                .into_iter()
                .filter(|(_, i, j)| !found.contains(&(*i, *j)))
                .map(|(key, _, _)| key),
        );
        overlapping
    }

    fn index(&mut self, solid: &Shape) -> usize {
        self.solids
            .iter()
            .position(|known| known.iter().any(|known| known.is_same(solid)))
            .unwrap_or_else(|| {
                self.solids.push(vec![solid.clone()]);
                self.solids.len() - 1
            })
    }

    /// Adds the `image` of every solid to the shapes standing for it, forgetting the shapes that have none.
    pub(super) fn map(&mut self, image: impl Fn(&Shape) -> Option<Shape>) {
        let mut solids = Vec::new();
        let moved: Vec<Option<usize>> = self
            .solids
            .iter()
            .map(|shapes| {
                let kept: Vec<Shape> = shapes
                    .iter()
                    .filter_map(|shape| image(shape).map(|image| [shape.clone(), image]))
                    .flatten()
                    .collect();
                (!kept.is_empty()).then(|| {
                    solids.push(kept);
                    solids.len() - 1
                })
            })
            .collect();
        self.apart = self
            .apart
            .iter()
            .filter_map(|&(a, b)| Some((moved[a]?, moved[b]?)))
            .collect();
        self.solids = solids;
    }
}

/// Whether two boxes meet at most on a face, as those of touching solids do, `false` when either is missing.
pub(super) fn boxes_apart(a: &BoundingBox, b: &BoundingBox) -> bool {
    matches!((a, b), (Some(a), Some(b))
        if (0..3).any(|i| a.0[i] >= b.1[i] - CONFUSION || b.0[i] >= a.1[i] - CONFUSION))
}

/// The pairs of `solids` that overlap among each solid and its partners in `groups`.
fn overlapping_pairs(solids: &[Shape], groups: &[(usize, Vec<usize>)]) -> Vec<(usize, usize)> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        let pairs: usize = groups.iter().map(|(_, partners)| partners.len()).sum();
        let chunk = pairs.div_ceil(threads).max(1);
        let tasks: Vec<(usize, Vec<usize>)> = groups
            .iter()
            .flat_map(|(solid, partners)| {
                partners
                    .chunks(chunk)
                    .map(|partners| (*solid, partners.to_vec()))
            })
            .collect();
        if tasks.len() > 1 {
            if let Some(found) = in_parallel(solids, &tasks, threads) {
                return found;
            }
        }
    }
    groups
        .iter()
        .flat_map(|(solid, partners)| overlapping_partners(*solid, partners, |i| solids[i].clone()))
        .collect()
}

/// The pairs of `solid` and those of its `partners` it overlaps, testing it against all of them in one boolean
/// and pair by pair only when that finds an overlap. A failed boolean counts as an overlap.
fn overlapping_partners(
    solid: usize,
    partners: &[usize],
    shape: impl Fn(usize) -> Shape,
) -> Vec<(usize, usize)> {
    let tested = shape(solid);
    let apart = |partners: &[usize]| {
        let partners: Vec<Shape> = partners.iter().map(|&j| shape(j)).collect();
        tested
            .intersect_all_op(&partners)
            .shape()
            // The kernel finds no common solid for solids touching within its tolerance, and one for any thicker overlap.
            .is_ok_and(|common| common.solids().is_empty())
    };
    if apart(partners) {
        return Vec::new();
    }
    if let [partner] = partners {
        return vec![(solid, *partner)];
    }
    partners
        .iter()
        .filter(|&&j| !apart(&[j]))
        .map(|&j| (solid, j))
        .collect()
}

/// The overlapping pairs among `tasks`, tested on up to `threads` threads, each on copies of its solids made
/// beforehand since the kernel's booleans may write into their arguments. `None` when a copy fails.
#[cfg(not(target_arch = "wasm32"))]
fn in_parallel(
    solids: &[Shape],
    tasks: &[(usize, Vec<usize>)],
    threads: usize,
) -> Option<Vec<(usize, usize)>> {
    use std::collections::hash_map::{Entry, HashMap};
    let chunks = tasks
        .chunks(tasks.len().div_ceil(threads))
        .map(|tasks| {
            let mut copies = HashMap::new();
            for (solid, partners) in tasks {
                for &i in std::iter::once(solid).chain(partners) {
                    if let Entry::Vacant(copy) = copies.entry(i) {
                        copy.insert(solids[i].deep_copy().ok()?);
                    }
                }
            }
            Some((tasks, copies))
        })
        .collect::<Option<Vec<_>>>()?;
    let found = std::thread::scope(|scope| {
        let threads: Vec<_> = chunks
            .into_iter()
            .map(|(tasks, copies)| {
                scope.spawn(move || {
                    tasks
                        .iter()
                        .flat_map(|(solid, partners)| {
                            overlapping_partners(*solid, partners, |i| copies[&i].clone())
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().ok())
            .collect::<Option<Vec<_>>>()
    })?;
    Some(found.into_iter().flatten().collect())
}
