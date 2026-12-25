#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! What a renderer draws of a model view, readable without iced, wgpu or a UI crate.
//!
//! A [`Scene`] is the surface of what a modeling view shows: the source meshes, where each
//! occurrence places one, a material slot per body, the planes that clip, and the view. It
//! leaves out everything drawn over that surface, which forms the overlay layer: highlights,
//! edges, the sketch and the veil that dims the model while sketching, handles, ghosts (the
//! preview volumes of a draft and the overlaps Interference found), the tints a preview puts
//! on faces, reference images, datum planes and axes, snap markers and the grid. The overlay
//! layer has its own inputs and takes of a scene only [`Scene::view`], which it is seen
//! through, and [`Scene::clip`], which cuts edges, tints and ghosts as it cuts the surface. It
//! draws against the depth of the visible surface ([`depth`]). The rasterizer in
//! `modeling-workspace` draws a scene, and the ray tracer draws the same one in its place,
//! under the same overlay layer, starting from the rasterizer's own visibility.
//!
//! # Units and conventions
//!
//! - Lengths are millimeters, angles radians. The world is right handed with +Z up.
//! - Positions are `f32`, transforms `f64`, as the kernel places in `f64`.
//! - Triangles wind counter-clockwise seen from outside their solid. A back face seen through
//!   a clipping plane is the inside of a solid, which the rasterizer draws as the cap.
//! - Each vertex has the outward shading normal of its face, so a curved wall meets its
//!   flat end at a sharp rim. Where the surface normal is undefined, as at a cone tip,
//!   the vertex carries zero. Use the triangle normal if the interpolated normal vanishes.
//!   Shading normals leave the geometric normal, picking and depth unchanged.
//!
//! # Source meshes and occurrences
//!
//! A [`SourceMesh`] holds triangles in its own frame, with a body per vertex and the triangles
//! of each face. An [`Occurrence`] draws one source mesh moved by its transform. A part placed
//! twice in an assembly, or in the assemblies it places, is one source mesh and two
//! occurrences. A hidden occurrence is not in
//! the scene, and neither is one the kernel could not place.
//!
//! A source mesh's positions are the kernel's vertices in the model's own frame, rounded once
//! from `f64` to `f32`, and its [`SourceMesh::id`] is that of the kernel's meshing. For a
//! placed part both depend only on its built model, not on where its occurrences are placed
//! or which are shown, so a renderer can key work such as an acceleration structure on the
//! id. The mesh of an assembly built in a Web Worker arrives without its source meshes: each
//! part's is read from the mesh the worker sent with that part, the first time a renderer
//! asks, on the thread that asks, which parses that whole mesh. Source meshes stay shared by
//! id while a geometry holds them, so a mesh landing with the same parts reads none of them
//! again. One body of a part arrives with no mesh of its own: on the web its source mesh is
//! the occurrence's run of the world mesh, at the identity transform, with an id that follows
//! the occurrence's key, so its instances share nothing.
//!
//! The scene also holds the world mesh: the triangles of every occurrence already moved, as
//! the kernel placed them in `f64`. Picking tests these triangles and the rasterizer draws
//! them. A source position moved by its occurrence's transform lands within a few `f32` steps
//! of the world position. A Part's source mesh is its world mesh.
//!
//! An occurrence is identified by its [`Occurrence::path`]: the ids of the instances from the
//! shown document down to it. A Part shows itself as one occurrence with an empty path and
//! the identity transform. An assembly lists one occurrence per shown part, also of the
//! assemblies it places, its path the ids of the instances on the way, which stay the same
//! through rebuilds, moves and other instances being hidden or removed. The occurrences of one
//! placed assembly follow one another, and [`Geometry::instances`] gives their run of the world
//! mesh as one, so a renderer of the world mesh needs no draw call per part inside it.
//!
//! # Bodies and materials
//!
//! Each vertex carries the index of its body among all bodies of the shown document, hidden
//! ones included, or [`NO_BODY`] for a face outside every solid. The three vertices of a
//! triangle share one body, so a renderer may look a material up per triangle.
//! [`Scene::materials`] has one slot per body: `None` draws the renderer's own default look,
//! today's blue gray in the rasterizer (`docs/specs/materials.md` section 5).
//!
//! # Revision
//!
//! [`Scene::revision`] tells a renderer that keeps work between frames, such as one that
//! accumulates samples, when to start over. Two scenes have the same revision when they hold
//! the same world mesh, materials, clipping planes, view and backdrop, and a different one, but
//! for a hash collision, when any of them differs. A revision is compared within one run of the
//! app and never stored, since the hash may change between builds of it. It changes when a
//! build lands a new mesh (also one holding the same triangles), a material, a section or the
//! camera changes, or the lens shift follows the panels. It does not change while a build
//! slower than a frame runs, since the model shown meanwhile keeps its mesh, nor with hover,
//! selection, a tool, the pointer or an overlay. [`SourceMesh::id`] and [`Occurrence::key`]
//! tell which geometry changed.
//!
//! # What a renderer implements
//!
//! To draw the scene: every occurrence's source mesh (or its run of the world mesh, also where
//! a source mesh is empty because the mesh a part arrived with does not read), each
//! body in its slot's look, clipped by every plane of [`Scene::clip`] with the inside of a cut
//! drawn as a cap, seen through [`Scene::view`] at the aspect of its own target. To carry the
//! overlay layer: a [`depth::DepthImage`] of the visible surface by the convention of
//! [`depth`], which the overlay layer draws against. The overlay layer reads nothing else of a
//! renderer.
//!
//! # Backdrop
//!
//! While a part is edited in place, [`Scene::backdrop`] holds the surface of the assembly
//! around it, in its own world and placed into the scene's by [`Backdrop::transform`], since
//! the scene's world is then the part's own frame. A renderer draws it dimmed in its own look,
//! depth tested against the scene's geometry and clipped by [`Scene::clip`]. Picking and the
//! overlay layer never read it, so the depth image the overlay layer draws against holds the
//! backdrop where it lies in front.
//!
//! A renderer reads [`Scene::clip`] and nothing else of [`clip`]: [`clip::section_clip`] and
//! [`ClipPlane::slice`] are how the view resolves a section or a sketch to a plane.

mod backdrop;
pub mod clip;
pub mod depth;
mod geometry;
pub mod material;
pub mod view;

use std::hash::{Hash, Hasher};
use std::sync::Arc;

pub use backdrop::Backdrop;
pub use clip::{Clip, ClipPlane};
pub use geometry::{Geometry, Occurrence, Run, SourceMesh};
pub use material::{Look, Material};
pub use view::{Projection, View};

/// The body of a vertex on a face outside every solid, which has no material.
pub const NO_BODY: u32 = model_mesh::rich_mesh::LOOSE_FACE;

/// The surface of a model view a renderer draws.
#[derive(Debug, Clone)]
pub struct Scene {
    pub geometry: Arc<Geometry>,
    /// The material of each body by index, `None` for the renderer's default look.
    pub materials: Arc<[Option<Material>]>,
    pub clip: Clip,
    pub view: View,
    /// The assembly around a part edited in place, `None` for a view of its own.
    pub backdrop: Option<Backdrop>,
    /// The turn from the scene's directions to the frame its light is set in: the assembly's
    /// while a part is edited in place, so the part is lit as it was there, else none.
    pub light: glam::DQuat,
}

/// Fingerprint of everything a renderer reads from a [`Scene`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Revision(u64);

impl Scene {
    /// A fingerprint of the world mesh, materials, clipping planes, view, light and backdrop.
    #[must_use]
    pub fn revision(&self) -> Revision {
        let mut hasher = std::hash::DefaultHasher::new();
        self.geometry.id().hash(&mut hasher);
        self.materials.len().hash(&mut hasher);
        for material in self.materials.iter() {
            material.as_ref().map(|m| m.id).hash(&mut hasher);
            if let Some(material) = material {
                let look = material.look;
                for value in look
                    .base_color
                    .into_iter()
                    .chain([look.base_metalness, look.specular_roughness])
                {
                    value.to_bits().hash(&mut hasher);
                }
            }
        }
        let floats = |values: &[f32], hasher: &mut std::hash::DefaultHasher| {
            for value in values {
                value.to_bits().hash(hasher);
            }
        };
        self.clip.planes().len().hash(&mut hasher);
        for plane in self.clip.planes() {
            floats(&plane.normal.extend(plane.distance).to_array(), &mut hasher);
        }
        self.clip.slice.hash(&mut hasher);
        let view = &self.view;
        floats(&view.eye.to_array(), &mut hasher);
        floats(&view.front.to_array(), &mut hasher);
        floats(&view.up.to_array(), &mut hasher);
        match view.projection {
            Projection::Perspective { fov } => floats(&[0.0, fov], &mut hasher),
            Projection::Orthographic { height } => floats(&[1.0, height], &mut hasher),
        }
        floats(&[view.near, view.far], &mut hasher);
        floats(&view.lens_shift.to_array(), &mut hasher);
        for value in self.light.to_array() {
            value.to_bits().hash(&mut hasher);
        }
        if let Some(backdrop) = &self.backdrop {
            backdrop.geometry.id().hash(&mut hasher);
            for value in backdrop.transform.to_cols_array() {
                value.to_bits().hash(&mut hasher);
            }
        }
        Revision(hasher.finish())
    }
}
