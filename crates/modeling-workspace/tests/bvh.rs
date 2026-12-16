//! The portable tracer's packed trees and the source cache shared by both workers.

use std::cell::RefCell;

use glam::{Affine3A, Quat, Vec3};
use uuid::Uuid;

#[path = "../src/viewport/rendering/tracer/bvh.rs"]
mod bvh;
use bvh::{Bvh, Forest, MeshCache};

type Word = [u32; 4];

fn words(forest: &Forest) -> &[Word] {
    bytemuck::cast_slice(forest.bytes())
}

fn assert_contains(node: &[Word], point: Vec3) {
    let corner = |word: Word| Vec3::from_slice(&word.map(f32::from_bits));
    let (low, high) = (corner(node[0]), corner(node[1]));
    assert!(
        low.cmple(point).all() && point.cmple(high).all(),
        "{point} outside {low} to {high}"
    );
}

#[test]
fn each_subtree_skips_exactly_its_triangles_and_contains_their_vertices() {
    fn check(tree: &[Word], triangles: &[[Vec3; 3]], ids: &mut Vec<u32>) {
        assert_eq!(tree[0][3] as usize, tree.len());
        let start = ids.len();
        let count = tree[1][3] as usize;
        if count == 0 {
            let children = &tree[2..];
            let (left, right) = children.split_at(children[0][3] as usize);
            check(left, triangles, ids);
            check(right, triangles, ids);
        } else {
            assert_eq!(tree.len(), 3);
            ids.extend_from_slice(&tree[2][..count]);
        }
        for &id in &ids[start..] {
            for point in triangles[id as usize] {
                assert_contains(tree, point);
            }
        }
    }

    // More triangles with coincident box centers than fit in one leaf.
    let triangles = [5., 1., 5., -4., 5., 5., 2., 5., 6., 1., 9.].map(|x| {
        let p = Vec3::X * x;
        [p, p + Vec3::X, p + Vec3::Y * 0.0001]
    });
    let indices: Vec<_> = (0..triangles.len() as u32 * 3).collect();
    let mesh = Bvh::build(triangles.as_flattened(), &indices);
    let forest = Forest::new(&[&mesh], &[(0, Affine3A::IDENTITY)]);
    let mut ids = Vec::new();
    check(
        &words(&forest)[forest.roots()[0] as usize..],
        &triangles,
        &mut ids,
    );
    ids.sort_unstable();
    assert_eq!(ids, (0..triangles.len() as u32).collect::<Vec<_>>());
}

#[test]
fn rotated_occurrences_keep_their_indices_across_an_empty_mesh() {
    let points = [Vec3::ZERO, Vec3::X * 5., Vec3::Y * 2.];
    let mesh = Bvh::build(&points, &[0, 1, 2]);
    let empty = Bvh::build(&[], &[]);
    let instances = [
        (
            0,
            Affine3A::from_rotation_translation(Quat::from_rotation_z(2.4), Vec3::X * 10.),
        ),
        (1, Affine3A::IDENTITY),
        (0, Affine3A::from_rotation_y(0.7)),
    ];
    let forest = Forest::new(&[&mesh, &empty], &instances);
    let tree = &words(&forest)[..forest.roots()[0] as usize];
    assert_eq!(tree[0][3] as usize, tree.len());
    let mut ids = Vec::new();
    let (leaves, remainder) = tree[2..].as_chunks::<2>();
    assert!(remainder.is_empty());
    for leaf in leaves {
        assert_eq!(leaf[0][3], 2);
        let id = (leaf[1][3] - 1) as usize;
        ids.push(id);
        for point in points {
            let world = instances[id].1.transform_point3(point);
            assert_contains(leaf, world);
            assert_contains(tree, world);
        }
    }
    ids.sort_unstable();
    assert_eq!(ids, [0, 2]);
    let empty_scene = Forest::new(&[&empty], &[(0, Affine3A::IDENTITY)]);
    assert_eq!(words(&empty_scene)[0][3], 0);
}

#[test]
fn moving_and_reordering_sources_only_rebuilds_the_occurrence_tree() {
    let [a, b, c] = [1, 2, 3].map(Uuid::from_u128);
    let mut cache = MeshCache::default();
    let built = RefCell::new(Vec::new());
    let mut assemble = |ids: [Uuid; 2], x| {
        let instances = [
            (0, Affine3A::IDENTITY),
            (1, Affine3A::from_translation(Vec3::X * x)),
        ];
        cache.assemble(&ids, &instances, |i| {
            built.borrow_mut().push(ids[i]);
            let width = if ids[i] == a { 1. } else { 2. };
            Bvh::build(&[Vec3::ZERO, Vec3::X * width, Vec3::Y], &[0, 1, 2])
        })
    };
    let before = assemble([a, b], 0.);
    assert_eq!(built.take(), [a, b]);
    let moved = assemble([b, a], 30.);
    assert!(built.take().is_empty());
    assert_contains(words(&moved), Vec3::X * 31.);
    for (old, new) in [(0, 1), (1, 0)] {
        let old_root = before.roots()[old] as usize;
        let new_root = moved.roots()[new] as usize;
        assert_eq!(words(&before)[old_root], words(&moved)[new_root]);
        assert_eq!(words(&before)[old_root + 1], words(&moved)[new_root + 1]);
    }
    assemble([b, c], 30.);
    assert_eq!(built.take(), [c]);
    assemble([a, c], 30.);
    assert_eq!(built.take(), [a]);
}
