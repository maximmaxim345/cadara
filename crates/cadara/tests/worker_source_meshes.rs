//! The source meshes a renderer reads of an assembly built in the Web Worker are the ones the
//! worker made, bit for bit, read from the meshes it sends with each part. A source the worker
//! sent no mesh of is its occurrence's run of the world mesh.

use model_cache::{ModelCache, Remote, Replica};
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use scene::Geometry;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use storage::files::{deserialize_project, unarchive_project};

/// Holds the requests the page sends until the test serves them.
#[derive(Debug, Default)]
struct Wire(Mutex<Vec<(u64, Vec<u8>)>>);

impl Remote for Wire {
    fn send(&self, id: u64, request: Vec<u8>) {
        self.0.lock().unwrap().push((id, request));
    }

    fn draw(&self, _id: u64, _request: Vec<u8>) {}

    fn forget(&self, _id: u64) {}

    fn read(&self, _id: u64, _file: &[u8], _to_store: bool) {}

    fn drop_read(&self, _id: u64) {}

    fn compare(&self, _id: u64, _request: Vec<u8>) {}

    fn restart(&self) {
        self.0.lock().unwrap().clear();
    }

    fn first_away(&self) -> bool {
        true
    }
}

fn open(file: &str) -> Arc<project::ProjectView> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/baselines")
        .join(file);
    let archive = unarchive_project(&std::fs::read(path).unwrap()).unwrap();
    let reg = modules::registry();
    let project = deserialize_project(&archive.project_file, &reg).unwrap();
    Arc::new(project.create_view(&reg).unwrap())
}

type Read = (
    Vec<[u32; 3]>,
    Vec<[u32; 3]>,
    Vec<u32>,
    Vec<u32>,
    Vec<std::ops::Range<u32>>,
);

/// The triangles of each occurrence's source mesh.
fn read(geometry: &Geometry) -> Vec<Read> {
    geometry
        .occurrences()
        .iter()
        .map(|occurrence| {
            let mesh = &geometry.meshes()[occurrence.mesh];
            (
                bits(mesh.positions()),
                bits(mesh.normals()),
                mesh.indices().to_vec(),
                mesh.bodies().to_vec(),
                mesh.faces().to_vec(),
            )
        })
        .collect()
}

fn bits(positions: &[glam::Vec3]) -> Vec<[u32; 3]> {
    positions
        .iter()
        .map(|p| p.to_array().map(f32::to_bits))
        .collect()
}

#[test]
fn the_desk_lamp_built_in_the_worker_reads_the_source_meshes_the_worker_made() {
    let view = open("example-desk-lamp.cadara");
    let reg = modules::registry();
    let wire = Arc::new(Wire::default());
    let page = Arc::new(ModelCache::remote(modules::kinds(), wire.clone()));
    let here = ModelCache::new(modules::kinds());
    let mut replica = Replica::new(modules::kinds());
    let (mut compared, mut run) = (0, 0);
    for document in view.documents() {
        for data in document.data() {
            let Some(shown) = here.shown(&view, *data) else {
                continue;
            };
            if shown.model().occurrences.is_empty() {
                continue;
            }
            let made = read(&Geometry::of(
                &here
                    .attached::<MeshCache>()
                    .mesh(&SharedModel(Arc::clone(shown.model()), true)),
            ));
            loop {
                let _ = page.shown_ready(&view, *data);
                let sent = std::mem::take(&mut *wire.0.lock().unwrap());
                if sent.is_empty() {
                    break;
                }
                for (id, request) in sent {
                    let mut land = |reply: Vec<u8>| assert!(page.land(id, Some(&reply)));
                    replica.serve(&request, &reg, &mut land).unwrap();
                }
            }
            let sent = page.shown_ready(&view, *data).unwrap();
            let mesh = page
                .attached::<MeshCache>()
                .mesh(&SharedModel(Arc::clone(sent.model()), true));
            assert!(mesh.pieces.iter().all(|piece| piece.mesh.is_none()));
            let geometry = Geometry::of(&mesh);
            let read = read(&geometry);
            let parts = sent.model().occurrences.iter().filter(|o| o.shown);

            assert_eq!(read.len(), made.len(), "{}", document.name());
            for (((read, made), occurrence), part) in read
                .iter()
                .zip(&made)
                .zip(geometry.occurrences())
                .zip(parts)
            {
                if part.source.occurrences.is_empty() && part.source.derived.bytes().is_some() {
                    assert_eq!(read, made, "{}", document.name());
                    compared += 1;
                } else {
                    let world = &geometry.world_positions()[occurrence.world.vertices.clone()];
                    assert_eq!(read.0, bits(world), "{}", document.name());
                    let normals = &geometry.world_normals()[occurrence.world.vertices.clone()];
                    assert_eq!(read.1, bits(normals), "{}", document.name());
                    run += 1;
                }
            }
        }
    }
    assert!(compared >= 50 && run >= 4, "{compared} {run}");
}
