#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! What a renderer draws of a model view, readable without iced, wgpu or a UI crate.
//!
//! A [`Scene`] is the surface of what a modeling view shows: the source meshes, where each
//! occurrence places one, a material slot per body, the planes that clip, and the view. It
//! leaves out everything drawn over that surface. Highlights, edges, the sketch, handles,
//! ghosts (the preview volumes of a draft and the overlaps Interference found) and the grid
//! form the overlay layer, which has its own inputs and draws against the depth of the visible
//! surface ([`depth`]). The rasterizer in `modeling-workspace` draws a scene, and a second
//! renderer draws the same one.
//!
//! # Units and conventions
//!
//! - Lengths are millimeters, angles radians. The world is right handed with +Z up.
//! - Positions are `f32`, transforms `f64`, as the kernel places in `f64`.
//! - Triangles wind counter-clockwise seen from outside their solid. A back face seen through
//!   a clipping plane is the inside of a solid, which the rasterizer draws as the cap.
//!
//! # Source meshes and occurrences
//!
//! A [`SourceMesh`] holds triangles in its own frame, with a body per vertex and the triangles
//! of each face. An [`Occurrence`] draws one source mesh moved by its transform. A part placed
//! twice in an assembly is one source mesh and two occurrences. A hidden occurrence is not in
//! the scene, and neither is one the kernel could not place.
//!
//! The scene also holds the world mesh: the triangles of every occurrence already moved, as
//! the kernel placed them in `f64`. Picking tests these triangles and the rasterizer draws
//! them. A source position moved by its occurrence's transform lands within a few `f32` steps
//! of the world position.
//!
//! An occurrence is identified by its [`Occurrence::path`]: the ids of the instances from the
//! shown document down to it. A Part shows itself as one occurrence with an empty path and
//! the identity transform. An assembly lists one occurrence per shown instance, its path the
//! instance's id, which stays the same through rebuilds, moves and other instances being
//! hidden or removed. An assembly placed inside another is one occurrence today, whose source
//! mesh holds its parts placed in its own frame.
//!
//! # Bodies and materials
//!
//! Each vertex carries the index of its body among all bodies of the shown document, hidden
//! ones included, or [`NO_BODY`] for a face outside every solid. [`Scene::materials`] has one
//! slot per body: `None` draws the renderer's own default look, today's blue gray in the
//! rasterizer. No material is assigned yet, so every slot is `None` (`docs/specs/materials.md`
//! section 5).
//!
//! # Revision
//!
//! [`Scene::revision`] tells a renderer that keeps work between frames, such as one that
//! accumulates samples, when to start over. Two scenes have the same revision when they hold
//! the same world mesh, materials, clipping planes and view, and a different one, but for a
//! hash collision, when any of them differs. It changes when a build lands a new mesh (also
//! one holding the same triangles), a material, a section or the camera changes, or the lens
//! shift follows the panels. It does not change with hover, selection, a tool, the pointer, an
//! overlay or a build that only started: while a build runs the scene keeps the mesh it
//! showed. [`SourceMesh::id`] and [`Occurrence::key`] tell which geometry changed.
//!
//! # What a renderer implements
//!
//! To draw the scene: every occurrence's source mesh (or its run of the world mesh), each
//! body in its slot's look, clipped by every plane of [`Scene::clip`] with the inside of a cut
//! drawn as a cap, seen through [`Scene::view`] at the aspect of its own target. To carry the
//! overlay layer: a [`depth::DepthImage`] of the visible surface by the convention of
//! [`depth`], which the overlay layer draws against.

pub mod clip;
pub mod depth;
pub mod material;
pub mod view;

use std::ops::Range;
use std::sync::{Arc, OnceLock};

use model_mesh::rich_mesh::RichMesh;

pub use clip::{Clip, ClipPlane};
pub use material::{Look, Material};
pub use view::{Projection, View};

/// The body of a vertex on a face outside every solid, which has no material.
pub const NO_BODY: u32 = u32::MAX;

/// The surface of a model view a renderer draws.
#[derive(Debug, Clone)]
pub struct Scene {
    pub geometry: Arc<Geometry>,
    /// The material of each body by index, `None` for the renderer's default look.
    pub materials: Arc<[Option<Material>]>,
    pub clip: Clip,
    pub view: View,
}

/// Fingerprint of everything a renderer reads from a [`Scene`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Revision(u64);

/// The source meshes of a model, where its occurrences place them, and the world mesh.
#[derive(Debug)]
pub struct Geometry {
    meshes: Vec<SourceMesh>,
    occurrences: Vec<Occurrence>,
    body_count: u32,
    world: Arc<RichMesh>,
}

/// Triangles in their own frame, with a body per vertex and the triangles of each face.
#[derive(Debug)]
pub struct SourceMesh {
    id: u64,
    /// The world mesh holding the run it is made from.
    world: Arc<RichMesh>,
    /// The run of the first occurrence placing it.
    run: Run,
    /// From the world back to its own frame, `None` where they are one.
    from_world: Option<glam::DAffine3>,
    first_body: u32,
    local: OnceLock<Local>,
}

#[derive(Debug)]
struct Local {
    positions: Vec<glam::Vec3>,
    indices: Vec<u32>,
    bodies: Vec<u32>,
    faces: Vec<Range<u32>>,
}

/// One source mesh where the shown document places it.
#[derive(Debug, Clone, PartialEq)]
pub struct Occurrence {
    /// The ids of the instances from the shown document down to it, empty for a Part itself.
    pub path: Vec<uuid::Uuid>,
    /// Index into [`Geometry::meshes`].
    pub mesh: usize,
    /// From the source mesh's frame to the world.
    pub transform: glam::DAffine3,
    /// The index of its source mesh's body 0 among the bodies of the shown document.
    pub first_body: u32,
    /// The same while its world triangles and their bodies stay the same.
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

impl Scene {
    /// A fingerprint of the world mesh, materials, clipping planes and view.
    #[must_use]
    pub fn revision(&self) -> Revision {
        todo!()
    }
}

impl Geometry {
    /// The source meshes and occurrences of `world`, the mesh of a model the view shows.
    #[must_use]
    pub fn of(world: &Arc<RichMesh>) -> Self {
        let _ = world;
        todo!()
    }

    #[must_use]
    pub fn meshes(&self) -> &[SourceMesh] {
        &self.meshes
    }

    #[must_use]
    pub fn occurrences(&self) -> &[Occurrence] {
        &self.occurrences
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
    pub fn world_positions(&self) -> &[glam::Vec3] {
        &self.world.mesh.vertices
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

impl SourceMesh {
    /// The same for two source meshes holding the same triangles.
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// In the mesh's own frame.
    #[must_use]
    pub fn positions(&self) -> &[glam::Vec3] {
        todo!()
    }

    /// Three indices into [`Self::positions`] per triangle.
    #[must_use]
    pub fn indices(&self) -> &[u32] {
        todo!()
    }

    /// The body of each vertex, counted from the occurrence's [`Occurrence::first_body`], or [`NO_BODY`].
    #[must_use]
    pub fn bodies(&self) -> &[u32] {
        todo!()
    }

    /// The span of [`Self::indices`] each face covers, in the order picking names the faces.
    #[must_use]
    pub fn faces(&self) -> &[Range<u32>] {
        todo!()
    }
}
