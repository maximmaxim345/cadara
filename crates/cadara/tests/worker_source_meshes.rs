//! The source meshes a renderer reads of an assembly built in the Web Worker are the ones the
//! worker made, bit for bit, also for the parts inside placed assemblies, and so is the world
//! mesh the page places them in.

use model_cache::{ModelCache, Remote, Replica};
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use model_mesh::rich_mesh::PickableFace;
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

/// The bits of each, a zero without the sign a surface read back can lose.
fn bits(vectors: &[glam::Vec3]) -> Vec<[u32; 3]> {
    vectors
        .iter()
        .map(|v| v.to_array().map(|x| (x + 0.0).to_bits()))
        .collect()
}

/// Asserts that the faces are the same, their snaps within 1e-5 mm: the page takes a face's center
/// from the shape it read, and one lying between two floats can round to either.
fn assert_same_faces(read: &[PickableFace], made: &[PickableFace]) {
    let unsnapped = |faces: &[PickableFace]| -> Vec<PickableFace> {
        let faces = faces.iter().cloned();
        faces
            .map(|face| PickableFace { snap: None, ..face })
            .collect()
    };
    assert_eq!(unsnapped(read), unsnapped(made));
    for (read, made) in read.iter().zip(made) {
        let near = match (&read.snap, &made.snap) {
            (Some(read), Some(made)) => {
                read.kind == made.kind && read.at.abs_diff_eq(made.at, 1e-5)
            }
            (read, made) => read == made,
        };
        assert!(near, "{:?} is not at {:?}", read.snap, made.snap);
    }
}

#[test]
fn the_desk_lamp_built_in_the_worker_reads_the_source_meshes_the_worker_made() {
    let view = open("example-desk-lamp.cadara");
    let reg = modules::registry();
    let wire = Arc::new(Wire::default());
    let page = Arc::new(ModelCache::remote(modules::kinds(), wire.clone()));
    let here = ModelCache::new(modules::kinds());
    let mut replica = Replica::new(modules::kinds());
    let mut compared = 0;
    for document in view.documents() {
        for data in document.data() {
            let Some(shown) = here.shown(&view, *data) else {
                continue;
            };
            if shown.model().occurrences.is_empty() {
                continue;
            }
            let made = here
                .attached::<MeshCache>()
                .mesh(&SharedModel(Arc::clone(shown.model()), true));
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

            assert_eq!(mesh.pieces.len(), made.pieces.len(), "{}", document.name());
            assert_eq!(
                read(&Geometry::of(&mesh)),
                read(&Geometry::of(&made)),
                "{}",
                document.name()
            );
            assert_eq!(bits(&mesh.mesh.vertices), bits(&made.mesh.vertices));
            assert_eq!(bits(&mesh.normals), bits(&made.normals));
            assert_eq!(mesh.mesh.indices, made.mesh.indices);
            assert_eq!(mesh.bodies, made.bodies);
            assert_same_faces(&mesh.faces, &made.faces);
            assert_eq!(mesh.edges, made.edges);
            compared += mesh
                .pieces
                .iter()
                .map(|piece| piece.parts.len())
                .sum::<usize>();
        }
    }
    assert!(compared >= 100, "{compared}");
}
