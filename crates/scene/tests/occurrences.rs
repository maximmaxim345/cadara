use std::sync::Arc;

use std::ops::Range;

use model_mesh::mesh_cache::{MeshCache, SharedModel};
use model_mesh::rich_mesh::{mesh_of, mesh_with, RichMesh};
use modeling_module::occurrence::Occurrence;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use occara::shape::Compound;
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
    assert_lands_on_the_world_mesh(&Geometry::of(&shown(&assembly(&sources()))));
}

fn assert_lands_on_the_world_mesh(geometry: &Geometry) {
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

type Read = (Uuid, Vec<[u32; 3]>, Vec<u32>, Vec<u32>, Vec<Range<u32>>);

/// Each source mesh's id, position bits, indices, bodies and face spans.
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
                mesh.id(),
                bits,
                mesh.indices().to_vec(),
                mesh.bodies().to_vec(),
                mesh.faces().to_vec(),
            )
        })
        .collect()
}

#[test]
fn a_mesh_sent_from_the_worker_reads_the_source_meshes_the_worker_made() {
    let sources = sources();
    for (_, part) in &sources.0 {
        mesh_with(part);
    }
    let built = assembly(&sources);
    mesh_with(&built);
    let worker = shown(&built);
    let made = read(&Geometry::of(&worker));
    let mut writer = Writer::new();
    let index = writer.model(&built);
    let (reader, index): (Reader, ModelIndex) =
        Reader::read(&writer.finish(&index).unwrap()).unwrap();
    drop((worker, built));
    let page = shown(reader.model(index).unwrap());

    assert!(page.pieces[0].parts[0].mesh.is_none());
    assert_eq!(made.len(), 2);
    assert!(made.iter().all(|(_, positions, ..)| !positions.is_empty()));
    assert_eq!(read(&Geometry::of(&page)), made);
}

/// What the page shows of `built`, which the worker meshed, after the worker sends it.
fn sent(built: &Arc<BuiltModel>) -> Arc<RichMesh> {
    let mut writer = Writer::new();
    let index = writer.model(built);
    let (reader, index): (Reader, ModelIndex) =
        Reader::read(&writer.finish(&index).unwrap()).unwrap();
    shown(reader.model(index).unwrap())
}

/// The plate on its own, in an assembly and in an assembly of assemblies, each deeper one moved
/// and turned, with a post beside each inner plate. `mesh` runs on each assembly once built.
fn at_three_depths(
    sources: &Table,
    deepest: [f64; 3],
    mesh: impl Fn(&BuiltModel),
) -> Arc<BuiltModel> {
    let assembled = |table: &Table, placed: &[_]| {
        let built = assembled(table, placed, &[]);
        mesh(&built);
        built
    };
    let beside = [
        (1, 0, [5.0, 0.0, 0.0], [0.0, 30.0, 0.0]),
        (2, 1, [20.0, 0.0, 0.0], [0.0; 3]),
    ];
    let mut table = Table(sources.0.clone());
    table.0.push((data_id(), assembled(sources, &beside)));
    let outer = [
        (3, 2, [0.0, 30.0, 0.0], [10.0, 0.0, 45.0]),
        (4, 0, [0.0, 0.0, 9.0], [0.0; 3]),
    ];
    let outer = assembled(&table, &outer);
    table.0.push((data_id(), outer));
    let shown = [
        (5, 0, [0.0; 3], [0.0; 3]),
        (6, 2, [100.0, 0.0, 0.0], [0.0, 0.0, 90.0]),
        (7, 3, deepest, [0.0, 20.0, 0.0]),
    ];
    assembled(&table, &shown)
}

fn ids(path: &[u128]) -> Vec<Uuid> {
    path.iter().map(|id| Uuid::from_u128(*id)).collect()
}

#[test]
fn a_part_placed_at_three_depths_is_one_source_mesh_here_and_from_the_worker() {
    let sources = sources();
    let deepest = [-100.0, 0.0, 0.0];
    let here = Geometry::of(&shown(&at_three_depths(&sources, deepest, |_| ())));
    for (_, part) in &sources.0 {
        mesh_with(part);
    }
    let page = Geometry::of(&sent(&at_three_depths(&sources, deepest, mesh_with)));

    for geometry in [&here, &page] {
        let occurrences = geometry.occurrences();
        let paths: Vec<_> = occurrences.iter().map(|o| o.path.clone()).collect();
        assert_eq!(
            paths,
            [&[5][..], &[6, 1], &[6, 2], &[7, 3, 1], &[7, 3, 2], &[7, 4]].map(ids)
        );
        let meshes: Vec<_> = occurrences.iter().map(|o| o.mesh).collect();
        assert_eq!(meshes, [0, 0, 1, 0, 1, 0]);
        assert_eq!(geometry.meshes().len(), 2);
        assert_lands_on_the_world_mesh(geometry);
    }
    assert!(!read(&here)[0].1.is_empty());
}

#[test]
fn moving_an_assembly_keeps_the_source_meshes_and_the_keys_of_the_others() {
    let sources = sources();
    let cache = MeshCache::default();
    let geometry = |deepest| {
        let built = at_three_depths(&sources, deepest, |_| ());
        Geometry::of(&cache.mesh(&SharedModel(built, true)))
    };
    let before = geometry([-100.0, 0.0, 0.0]);
    let after = geometry([-120.0, 0.0, 0.0]);

    for (before, after) in before.meshes().iter().zip(after.meshes()) {
        assert!(Arc::ptr_eq(before, after));
    }
    let occurrences = before.occurrences().iter().zip(after.occurrences());
    for (before, after) in occurrences {
        let moved = before.path[0] == Uuid::from_u128(7);
        assert_eq!(before.key != after.key, moved, "{:?}", before.path);
    }
    let instances: Vec<_> = before.instances().zip(after.instances()).collect();
    let same: Vec<_> = instances.iter().map(|((a, _), (b, _))| a == b).collect();
    assert_eq!(same, [true, true, false]);
}

/// So a renderer of the world mesh makes no draw call for a part inside a placed assembly.
#[test]
fn the_parts_of_a_placed_assembly_are_one_instance() {
    let built = at_three_depths(&sources(), [-100.0, 0.0, 0.0], |_| ());
    let world = shown(&built);
    let geometry = Geometry::of(&world);

    let runs: Vec<_> = geometry.instances().map(|(_, run)| run).collect();
    let pieces: Vec<_> = world
        .pieces
        .iter()
        .map(|piece| scene::Run {
            vertices: piece.vertices.clone(),
            indices: piece.indices.clone(),
        })
        .collect();
    assert_eq!(runs.len(), 3);
    assert_eq!(runs, pieces);
}

#[test]
fn a_part_hidden_inside_a_placed_assembly_draws_nothing_but_keeps_its_bodies() {
    let sources = sources();
    let table = Table(vec![(data_id(), assembly(&sources)), sources.0[1].clone()]);
    let placed = [
        (5, 0, [0.0, 0.0, 50.0], [0.0; 3]),
        (6, 1, [0.0; 3], [0.0; 3]),
    ];
    let geometry = Geometry::of(&shown(&assembled(&table, &placed, &[])));

    let firsts: Vec<_> = geometry
        .occurrences()
        .iter()
        .map(|o| (o.path.clone(), o.first_body))
        .collect();
    assert_eq!(
        firsts,
        [
            (ids(&[5, 1]), 0),
            (ids(&[5, 2]), 1),
            (ids(&[5, 4]), 3),
            (ids(&[6]), 4)
        ]
    );
    assert_eq!(geometry.body_count(), 5);
}

#[test]
fn a_part_sent_from_the_worker_is_read_from_its_mesh_and_not_its_shape() {
    let sources = sources();
    for (_, part) in &sources.0 {
        mesh_with(part);
    }
    let built = assembly(&sources);
    mesh_with(&built);
    let hollow = |part: &Arc<BuiltModel>| {
        let mut model = (**part).clone();
        model.shape = Compound::builder().build();
        model.derived.set(mesh_of(part));
        Arc::new(model)
    };
    let mut copy = (*built).clone();
    copy.occurrences = built
        .occurrences
        .iter()
        .map(|o| Occurrence {
            source: hollow(&o.source),
            ..o.clone()
        })
        .collect();
    copy.derived.set(mesh_of(&built));
    let page = Geometry::of(&sent(&Arc::new(copy)));
    let shown = built.occurrences.iter().filter(|o| o.shown);

    assert_eq!(page.occurrences().len(), 3);
    for (occurrence, placed) in page.occurrences().iter().zip(shown) {
        let positions = page.meshes()[occurrence.mesh].positions();
        assert!(!positions.is_empty());
        assert_eq!(positions, mesh_of(&placed.source).mesh.vertices);
    }
}

/// One body of a part comes that way, since the worker meshes only what it builds.
#[test]
fn a_part_sent_without_its_mesh_is_its_own_run_of_the_world_mesh_at_every_depth() {
    let sources = sources();
    let built = at_three_depths(&sources, [-100.0, 0.0, 0.0], mesh_with);
    let geometry = Geometry::of(&sent(&built));

    assert_eq!(geometry.meshes().len(), 6);
    assert_lands_on_the_world_mesh(&geometry);
    for occurrence in geometry.occurrences() {
        let mesh = &geometry.meshes()[occurrence.mesh];
        let world = &geometry.world_positions()[occurrence.world.vertices.clone()];
        assert_eq!(occurrence.transform, glam::DAffine3::IDENTITY);
        assert_eq!(mesh.positions(), world);
    }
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
