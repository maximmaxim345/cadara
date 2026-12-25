use std::sync::Arc;

use std::ops::Range;

use model_mesh::mesh_cache::{MeshCache, SharedModel};
use model_mesh::rich_mesh::{mesh_with, RichMesh};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use scene::{Geometry, NO_BODY};
use uuid::Uuid;

mod common;
use common::{assembled, assembly, data_id, plate, shown, sources, two_plates, Table, HIDDEN};

#[test]
fn a_part_placed_twice_is_one_source_mesh_drawn_by_two_occurrences() {
    let world = shown(&assembly(&sources()));
    let geometry = Geometry::of(&world);
    let paths: Vec<_> = geometry
        .occurrences()
        .iter()
        .map(|o| o.path.clone())
        .collect();

    assert_eq!(paths, [1, 2, 4].map(|id| vec![Uuid::from_u128(id)]));
    assert_eq!(geometry.meshes().len(), 2);
    let [first, second, post] = [0, 1, 2].map(|i| &geometry.occurrences()[i]);
    assert_eq!(first.mesh, second.mesh);
    assert_ne!(first.mesh, post.mesh);
    assert_ne!(first.transform, second.transform);
}

#[test]
fn a_hidden_instance_draws_nothing_but_keeps_its_bodies() {
    let geometry = Geometry::of(&shown(&assembly(&sources())));
    let hidden = vec![Uuid::from_u128(HIDDEN)];

    assert!(geometry.occurrences().iter().all(|o| o.path != hidden));
    assert_eq!(geometry.body_count(), 4);
    let firsts: Vec<_> = geometry
        .occurrences()
        .iter()
        .map(|o| o.first_body)
        .collect();
    assert_eq!(firsts, [0, 1, 3]);
}

#[test]
fn a_source_mesh_moved_by_each_occurrence_lands_on_the_world_mesh() {
    let geometry = Geometry::of(&shown(&assembly(&sources())));
    let world = geometry.world_positions();
    assert_eq!(geometry.world_normals().len(), world.len());

    for occurrence in geometry.occurrences() {
        let mesh = &geometry.meshes()[occurrence.mesh];
        let run = &occurrence.world;
        assert_eq!(mesh.positions().len(), run.vertices.len());
        for (local, placed) in mesh.positions().iter().zip(&world[run.vertices.clone()]) {
            let moved = occurrence.transform.transform_point3(local.as_dvec3());
            assert!(moved.as_vec3().distance(*placed) < 1e-4, "{moved} {placed}");
        }
        assert_eq!(mesh.normals().len(), run.vertices.len());
        for (local, placed) in mesh
            .normals()
            .iter()
            .zip(&geometry.world_normals()[run.vertices.clone()])
        {
            assert!(local.is_normalized());
            let rotated = occurrence.transform.transform_vector3(local.as_dvec3());
            assert!(rotated.as_vec3().distance(*placed) < 1e-6);
        }
        let first = run.vertices.start as u32;
        let placed: Vec<u32> = geometry.world_indices()[run.indices.clone()]
            .iter()
            .map(|i| i - first)
            .collect();
        assert_eq!(mesh.indices(), placed);
        let bodies: Vec<u32> = mesh
            .bodies()
            .iter()
            .map(|&b| {
                if b == NO_BODY {
                    b
                } else {
                    b + occurrence.first_body
                }
            })
            .collect();
        assert_eq!(bodies, geometry.world_bodies()[run.vertices.clone()]);
    }
}

#[test]
fn the_face_spans_of_a_source_mesh_lie_apart_within_its_triangles() {
    let geometry = Geometry::of(&shown(&assembly(&sources())));

    for mesh in geometry.meshes() {
        let mut spans = mesh.faces().to_vec();
        assert!(!spans.is_empty());
        spans.sort_by_key(|span| span.start);
        assert!(spans.windows(2).all(|pair| pair[0].end <= pair[1].start));
        assert!(spans
            .iter()
            .all(|span| span.end as usize <= mesh.indices().len() && span.len() % 3 == 0));
    }
}

/// The id of the first source mesh and the bits of its positions.
fn first_mesh(geometry: &Geometry) -> (Uuid, Vec<[u32; 3]>) {
    let mesh = &geometry.meshes()[0];
    let bits = mesh
        .positions()
        .iter()
        .map(|p| p.to_array().map(f32::to_bits))
        .collect();
    (mesh.id(), bits)
}

#[test]
fn a_source_mesh_stays_the_same_when_its_first_occurrence_moves_or_hides() {
    let sources = sources();
    let cache = MeshCache::default();
    let geometry = |first, hide_first| {
        let model = SharedModel(two_plates(&sources, first, hide_first), true);
        Geometry::of(&cache.mesh(&model))
    };
    let placed = geometry([1000.0, 0.0, 0.0], false);
    let moved = geometry([1010.0, 0.0, 0.0], false);
    let hidden = geometry([1000.0, 0.0, 0.0], true);

    assert_eq!(placed.meshes().len(), 1);
    assert_eq!(placed.occurrences().len(), 2);
    assert_eq!(hidden.occurrences().len(), 1);
    assert!(!first_mesh(&placed).1.is_empty());
    assert_eq!(first_mesh(&placed), first_mesh(&moved));
    assert_eq!(first_mesh(&placed), first_mesh(&hidden));
    assert_ne!(placed.occurrences()[0].key, moved.occurrences()[0].key);
    assert_eq!(placed.occurrences()[1].key, moved.occurrences()[1].key);
}

type Read = (Vec<[u32; 3]>, Vec<u32>, Vec<u32>, Vec<Range<u32>>);

/// Each source mesh's position bits, indices, bodies and face spans.
fn read(geometry: &Geometry) -> Vec<Read> {
    geometry
        .meshes()
        .iter()
        .map(|mesh| {
            let bits = mesh
                .positions()
                .iter()
                .map(|p| p.to_array().map(f32::to_bits))
                .collect();
            (
                bits,
                mesh.indices().to_vec(),
                mesh.bodies().to_vec(),
                mesh.faces().to_vec(),
            )
        })
        .collect()
}

#[test]
fn an_assembly_sent_from_the_worker_reads_the_source_meshes_the_worker_made() {
    let sources = sources();
    for (_, part) in &sources.0 {
        mesh_with(part);
    }
    let built = assembly(&sources);
    let made = read(&Geometry::of(&shown(&built)));

    assert_eq!(made.len(), 2);
    assert!(made.iter().all(|(positions, ..)| !positions.is_empty()));
    assert_eq!(read(&Geometry::of(&sent(&built))), made);
}

/// What the page shows of `built` after the worker sends it.
fn sent(built: &Arc<BuiltModel>) -> Arc<RichMesh> {
    let mut writer = Writer::new();
    let index = writer.model(built);
    let (reader, index): (Reader, ModelIndex) =
        Reader::read(&writer.message(&index).unwrap()).unwrap();
    shown(reader.model(index).unwrap())
}

#[test]
fn a_nested_assembly_sent_from_the_worker_is_one_source_mesh_drawn_by_each_instance() {
    let sources = sources();
    let inner = assembled(
        &sources,
        &[
            (1, 0, [0.0; 3], [0.0; 3]),
            (2, 1, [20.0, 0.0, 0.0], [0.0; 3]),
        ],
        &[],
    );
    let outer = Table(vec![(data_id(), inner)]);
    let built = assembled(
        &outer,
        &[
            (5, 0, [0.0; 3], [0.0; 3]),
            (6, 0, [0.0, 30.0, 0.0], [0.0; 3]),
        ],
        &[],
    );

    let geometry = Geometry::of(&sent(&built));

    assert_eq!(geometry.occurrences().len(), 2);
    assert_eq!(geometry.meshes().len(), 1);
    assert_eq!(read(&geometry), read(&Geometry::of(&shown(&built))));
}

#[test]
fn a_mesh_landing_with_the_same_sources_reads_them_again_without_work() {
    let sources = sources();
    let cache = MeshCache::default();
    let mesh = |first| cache.mesh(&SharedModel(two_plates(&sources, first, false), true));
    let before = Geometry::of(&mesh([0.0, 0.0, 0.0]));
    let after = Geometry::of(&mesh([5.0, 0.0, 0.0]));

    assert!(Arc::ptr_eq(&before.meshes()[0], &after.meshes()[0]));
}

#[test]
fn an_assembly_placed_in_another_counts_the_bodies_of_all_its_parts() {
    let sources = sources();
    let inner = assembled(
        &sources,
        &[
            (1, 0, [0.0; 3], [0.0; 3]),
            (2, 1, [20.0, 0.0, 0.0], [0.0; 3]),
        ],
        &[],
    );
    let mut outer = Table(vec![
        (data_id(), inner),
        (sources.0[0].0, Arc::clone(&sources.0[0].1)),
    ]);
    outer.0.push((sources.0[1].0, Arc::clone(&sources.0[1].1)));
    let built = assembled(
        &outer,
        &[
            (5, 0, [0.0, 0.0, 10.0], [0.0; 3]),
            (6, 1, [0.0; 3], [0.0; 3]),
        ],
        &[],
    );
    let geometry = Geometry::of(&shown(&built));

    assert_eq!(geometry.body_count(), 3);
    let firsts: Vec<_> = geometry
        .occurrences()
        .iter()
        .map(|o| o.first_body)
        .collect();
    assert_eq!(firsts, [0, 2]);
    let nested = &geometry.meshes()[geometry.occurrences()[0].mesh];
    let bodies: std::collections::BTreeSet<_> = nested.bodies().iter().copied().collect();
    assert_eq!(bodies, [0, 1].into());
}

#[test]
fn a_part_is_one_occurrence_of_its_own_mesh_at_the_origin() {
    let world = shown(&Arc::new(plate().build()));
    let geometry = Geometry::of(&world);

    let [part] = geometry.occurrences() else {
        panic!("a part shows itself once");
    };
    assert!(part.path.is_empty());
    assert_eq!(part.transform, glam::DAffine3::IDENTITY);
    assert_eq!(geometry.meshes()[0].positions(), world.mesh.vertices);
    assert_eq!(geometry.meshes()[0].normals(), world.normals);
    assert_eq!(geometry.body_count(), 1);
}
