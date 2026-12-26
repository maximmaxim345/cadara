//! The source meshes of a shown model and where its occurrences place them.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use glam::{DAffine3, DQuat, DVec3, Vec3};
use model_mesh::rich_mesh::{body_count, point, MeshPart, RichMesh};
use modeling_module::occurrence::Leaf;
use modeling_module::persistent_data::BuiltModel;

use crate::NO_BODY;

/// The source meshes geometries hold by id, so a mesh landing with the same sources reads them
/// again without work.
static KEPT: Mutex<Vec<(uuid::Uuid, Weak<SourceMesh>)>> = Mutex::new(Vec::new());

/// The source meshes of a model, where its occurrences place them, and the world mesh.
#[derive(Debug)]
pub struct Geometry {
    meshes: Vec<Arc<SourceMesh>>,
    occurrences: Vec<Occurrence>,
    body_count: u32,
    world: Arc<RichMesh>,
}

/// Triangles in their own frame, with a body per vertex and the triangles of each face.
#[derive(Debug)]
pub struct SourceMesh {
    id: uuid::Uuid,
    from: From,
    positions: OnceLock<Vec<Vec3>>,
    indices: OnceLock<Vec<u32>>,
    bodies: OnceLock<Vec<u32>>,
    faces: OnceLock<Vec<Range<u32>>>,
}

/// Where a source mesh's triangles are kept.
#[derive(Debug)]
enum From {
    /// A run of the world mesh, which is in the source mesh's frame, its bodies counted from
    /// `first_body`.
    World {
        world: Arc<RichMesh>,
        run: Run,
        first_body: u32,
    },
    /// The kernel's mesh of a placed part, which the world mesh places.
    Kernel(Arc<model_mesh::rich_mesh::SourceMesh>),
    /// The bytes of the mesh a placed part arrived with from the Web Worker, read when first
    /// needed.
    Sent {
        bytes: Arc<[u8]>,
        mesh: OnceLock<Option<Box<RichMesh>>>,
    },
}

/// One source mesh where the shown document places it.
#[derive(Debug, Clone, PartialEq)]
pub struct Occurrence {
    /// The ids of the instances from the shown document down to the part, one for each assembly
    /// on the way, empty for a Part itself.
    pub path: Vec<uuid::Uuid>,
    /// Index into [`Geometry::meshes`].
    pub mesh: usize,
    /// From the source mesh's frame to the world. The identity for a source mesh that is the
    /// occurrence's own run of the world mesh.
    pub transform: DAffine3,
    /// The index of its source mesh's body 0 among the bodies of the shown document.
    pub first_body: u32,
    /// Equal keys hold equal world triangles and bodies. Changes when the occurrence moves,
    /// its source mesh changes or the bodies before it change.
    pub key: u64,
    /// Its triangles in the world mesh.
    pub world: Run,
}

/// The vertices and indices of one occurrence in the world mesh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub vertices: Range<usize>,
    pub indices: Range<usize>,
}

impl Geometry {
    /// The source meshes and occurrences of `world`, the mesh of a model the view shows.
    #[must_use]
    pub fn of(world: &Arc<RichMesh>) -> Self {
        let mut geometry = Self {
            meshes: Vec::new(),
            occurrences: Vec::new(),
            body_count: 0,
            world: Arc::clone(world),
        };
        let model = world.model.as_ref().map(|model| &*model.0);
        let parts: Vec<_> = world.pieces.iter().flat_map(|piece| &piece.parts).collect();
        let leaves = model.map_or_else(Vec::new, BuiltModel::leaves);
        if !leaves.is_empty() && leaves.iter().filter(|leaf| leaf.shown).count() == parts.len() {
            geometry.place(&leaves, &parts);
        } else {
            debug_assert!(
                model.is_some() || parts.len() <= 1,
                "a mesh without its model is a Part's"
            );
            for part in parts {
                geometry.add_run(part, part.source, 0, Vec::new());
            }
            geometry.body_count = model.map_or_else(
                || {
                    world
                        .bodies
                        .iter()
                        .filter(|body| **body != NO_BODY)
                        .max()
                        .map_or(0, |body| body + 1)
                },
                body_count,
            );
        }
        geometry
    }

    /// Adds an occurrence for each shown one of `leaves`, whose runs are `parts`.
    fn place(&mut self, leaves: &[Leaf<'_>], parts: &[&MeshPart]) {
        let mut parts = parts.iter();
        let mut first_body = 0;
        for leaf in leaves {
            if leaf.shown {
                let part = parts.next().expect("the mesh holds a run per shown part");
                if let Some(from) = source(leaf, part) {
                    let mesh = self.source_mesh(part.source, from);
                    self.occurrences.push(Occurrence {
                        path: leaf.ids(),
                        mesh,
                        transform: transform(leaf),
                        first_body,
                        key: part.key,
                        world: run_of(part),
                    });
                } else {
                    let id = uuid::Uuid::from_u64_pair(part.key, 0);
                    self.add_run(part, id, first_body, leaf.ids());
                }
            }
            first_body += body_count(&leaf.occurrence().source);
        }
        self.body_count = first_body;
    }

    /// The index of the source mesh `id`, which another geometry may hold already, else a new
    /// one of `from`.
    fn source_mesh(&mut self, id: uuid::Uuid, from: From) -> usize {
        if let Some(index) = self.meshes.iter().position(|mesh| mesh.id == id) {
            return index;
        }
        let mut kept = KEPT
            .lock()
            .expect("no code panics while holding the kept source meshes");
        kept.retain(|(_, mesh)| mesh.strong_count() > 0);
        let mesh = kept
            .iter()
            .find(|(kept, _)| *kept == id)
            .and_then(|(_, mesh)| mesh.upgrade())
            .unwrap_or_else(|| {
                let mesh = Arc::new(SourceMesh::new(id, from));
                kept.push((id, Arc::downgrade(&mesh)));
                mesh
            });
        drop(kept);
        self.meshes.push(mesh);
        self.meshes.len() - 1
    }

    /// Adds an occurrence of its own run of the world mesh, at the identity.
    fn add_run(&mut self, part: &MeshPart, id: uuid::Uuid, first_body: u32, path: Vec<uuid::Uuid>) {
        let run = run_of(part);
        self.meshes.push(Arc::new(SourceMesh::new(
            id,
            From::World {
                world: Arc::clone(&self.world),
                run: run.clone(),
                first_body,
            },
        )));
        self.occurrences.push(Occurrence {
            path,
            mesh: self.meshes.len() - 1,
            transform: DAffine3::IDENTITY,
            first_body,
            key: part.key,
            world: run,
        });
    }

    #[must_use]
    pub fn meshes(&self) -> &[Arc<SourceMesh>] {
        &self.meshes
    }

    #[must_use]
    pub fn occurrences(&self) -> &[Occurrence] {
        &self.occurrences
    }

    /// The key and the run of the world mesh of each instance of the shown document, the parts
    /// inside a placed assembly in one run, so a renderer of the world mesh draws an instance at
    /// once. Equal keys hold equal world triangles and bodies.
    pub fn instances(&self) -> impl Iterator<Item = (u64, Run)> + '_ {
        let instances = self
            .occurrences
            .chunk_by(|a, b| a.path.first() == b.path.first());
        instances.map(|parts| {
            let mut key = DefaultHasher::new();
            for part in parts {
                part.key.hash(&mut key);
            }
            let (first, last) = (&parts[0].world, &parts[parts.len() - 1].world);
            let run = Run {
                vertices: first.vertices.start..last.vertices.end,
                indices: first.indices.start..last.indices.end,
            };
            (key.finish(), run)
        })
    }

    /// How many bodies the shown document has, hidden ones included.
    #[must_use]
    pub const fn body_count(&self) -> u32 {
        self.body_count
    }

    /// The id of the world mesh, new whenever a build lands a mesh.
    #[must_use]
    pub fn id(&self) -> uuid::Uuid {
        self.world.mesh.id
    }

    /// The positions of every occurrence's vertices, in the world.
    #[must_use]
    pub fn world_positions(&self) -> &[Vec3] {
        &self.world.mesh.vertices
    }

    /// The shading normal of each of [`Self::world_positions`].
    #[must_use]
    pub fn world_normals(&self) -> &[Vec3] {
        &self.world.normals
    }

    /// The triangles of every occurrence, three indices into [`Self::world_positions`] each.
    #[must_use]
    pub fn world_indices(&self) -> &[u32] {
        &self.world.mesh.indices
    }

    /// The body of each of [`Self::world_positions`], among the bodies of the shown document.
    #[must_use]
    pub fn world_bodies(&self) -> &[u32] {
        &self.world.bodies
    }
}

fn run_of(part: &MeshPart) -> Run {
    Run {
        vertices: part.vertices.clone(),
        indices: part.indices.clone(),
    }
}

/// Where the triangles of the part `leaf` places are kept, `None` when the world mesh came
/// without them and `part` is all of them there is.
fn source(leaf: &Leaf<'_>, part: &MeshPart) -> Option<From> {
    if let Some(mesh) = &part.mesh {
        return Some(From::Kernel(Arc::clone(mesh)));
    }
    // One body of a part is a model of its own, sent without a mesh.
    let bytes = leaf.occurrence().source.derived.bytes()?;
    Some(From::Sent {
        bytes,
        mesh: OnceLock::new(),
    })
}

fn transform(leaf: &Leaf<'_>) -> DAffine3 {
    let rotation = leaf.placement.rotation.quaternion();
    let translation = leaf.placement.translation.vector;
    DAffine3::from_rotation_translation(
        DQuat::from_xyzw(rotation.i, rotation.j, rotation.k, rotation.w),
        DVec3::new(translation.x, translation.y, translation.z),
    )
}

impl SourceMesh {
    const fn new(id: uuid::Uuid, from: From) -> Self {
        Self {
            id,
            from,
            positions: OnceLock::new(),
            indices: OnceLock::new(),
            bodies: OnceLock::new(),
            faces: OnceLock::new(),
        }
    }

    /// Equal ids hold equal triangles. A placed part's source mesh keeps its id while its built
    /// model lives, wherever and however deep its occurrences are placed and whichever of them
    /// are shown, and so does one body's built natively. From the Web Worker one body is the
    /// occurrence's own run, whose id follows [`Occurrence::key`]. A Part's id stays while the
    /// mesh cache keeps its model's mesh, also while a build slower than a frame runs, and
    /// can change when its model is shown again after the cache let that mesh go.
    #[must_use]
    pub const fn id(&self) -> uuid::Uuid {
        self.id
    }

    /// The mesh a placed part arrived with, `None` when it does not read. The first call parses
    /// the whole mesh, names and edges included, on the calling thread.
    fn sent(&self) -> Option<&RichMesh> {
        match &self.from {
            From::Sent { bytes, mesh } => mesh
                .get_or_init(|| RichMesh::from_bytes(bytes).map(Box::new))
                .as_deref(),
            _ => None,
        }
    }

    /// In the mesh's own frame, the kernel's `f64` vertices rounded once to `f32`. Empty when
    /// the mesh a part arrived with does not read, and a renderer then draws the occurrence's
    /// run of the world mesh.
    #[must_use]
    pub fn positions(&self) -> &[Vec3] {
        match &self.from {
            From::World { world, run, .. } => &world.mesh.vertices[run.vertices.clone()],
            From::Kernel(mesh) => self
                .positions
                .get_or_init(|| mesh.nodes().iter().map(point).collect()),
            From::Sent { .. } => self.sent().map_or(&[], |mesh| &mesh.mesh.vertices),
        }
    }

    /// The shading normal of each of [`Self::positions`], in the mesh's own frame.
    #[must_use]
    pub fn normals(&self) -> &[Vec3] {
        match &self.from {
            From::World { world, run, .. } => &world.normals[run.vertices.clone()],
            From::Kernel(mesh) => mesh.normals(),
            From::Sent { .. } => self.sent().map_or(&[], |mesh| &mesh.normals),
        }
    }

    /// Three indices into [`Self::positions`] per triangle.
    ///
    /// # Panics
    /// Panics when the world mesh holds 2^32 vertices or more.
    #[must_use]
    pub fn indices(&self) -> &[u32] {
        match &self.from {
            From::World { world, run, .. } => {
                let world = &world.mesh.indices[run.indices.clone()];
                let first = u32::try_from(run.vertices.start)
                    .expect("a mesh holds fewer than 2^32 vertices");
                if first == 0 {
                    return world;
                }
                self.indices
                    .get_or_init(|| world.iter().map(|index| index - first).collect())
            }
            From::Kernel(mesh) => mesh.indices(),
            From::Sent { .. } => self.sent().map_or(&[], |mesh| &mesh.mesh.indices),
        }
    }

    /// The body of each vertex, counted from the occurrence's [`Occurrence::first_body`], or
    /// [`NO_BODY`]. The three vertices of a triangle share their body.
    #[must_use]
    pub fn bodies(&self) -> &[u32] {
        match &self.from {
            From::World {
                world,
                run,
                first_body,
            } => {
                let world = &world.bodies[run.vertices.clone()];
                if *first_body == 0 {
                    return world;
                }
                self.bodies.get_or_init(|| {
                    world
                        .iter()
                        .map(|&body| {
                            if body == NO_BODY {
                                NO_BODY
                            } else {
                                body - first_body
                            }
                        })
                        .collect()
                })
            }
            From::Kernel(mesh) => mesh.bodies(),
            From::Sent { .. } => self.sent().map_or(&[], |mesh| &mesh.bodies),
        }
    }

    /// The span of [`Self::indices`] each face with a name covers, in the order picking names
    /// the faces. The triangles of a face without a name lie in no span.
    ///
    /// # Panics
    /// Panics when the mesh holds 2^32 indices or more.
    #[must_use]
    pub fn faces(&self) -> &[Range<u32>] {
        self.faces.get_or_init(|| {
            let span = |start: usize, count: usize| {
                let start = u32::try_from(start).expect("a mesh holds fewer than 2^32 indices");
                let count = u32::try_from(count).expect("a mesh holds fewer than 2^32 indices");
                start..start + count
            };
            match &self.from {
                From::World { world, run, .. } => world
                    .faces
                    .iter()
                    .filter(|face| run.indices.contains(&face.start))
                    .map(|face| span(face.start - run.indices.start, face.count))
                    .collect(),
                From::Kernel(mesh) => mesh
                    .faces()
                    .map(|face| span(face.start, face.count))
                    .collect(),
                From::Sent { .. } => self.sent().map_or_else(Vec::new, |mesh| {
                    mesh.faces
                        .iter()
                        .map(|face| span(face.start, face.count))
                        .collect()
                }),
            }
        })
    }
}
