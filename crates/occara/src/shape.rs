//! Shape module for geometric shapes and topological operations.
//!
//! # Panics
//! Functions in this module may panic if the underlying C++ FFI layer returns null pointers,
//! which would indicate a bug in the C++ bindings. In normal operation, these panics should never occur.

#![allow(clippy::missing_panics_doc)]
#![allow(clippy::fallible_impl_from)]

use crate::{ffi, geom};
use std::fmt;
use std::io::Write;
use std::{fs::File, path::Path, pin::Pin};

pub struct Vertex(pub(crate) cxx::UniquePtr<ffi::Vertex>);

impl Vertex {
    #[must_use]
    pub fn from_point(point: &geom::Point) -> Self {
        Self(ffi::Vertex_create(&point.0))
    }

    #[must_use]
    pub fn point(&self) -> geom::Point {
        geom::Point(ffi::Vertex_point(&self.0))
    }

    #[must_use]
    pub fn get_coordinates(&self) -> (f64, f64, f64) {
        self.point().get_coordinates()
    }

    #[must_use]
    pub fn x(&self) -> f64 {
        self.point().x()
    }

    #[must_use]
    pub fn y(&self) -> f64 {
        self.point().y()
    }

    #[must_use]
    pub fn z(&self) -> f64 {
        self.point().z()
    }
}

impl Clone for Vertex {
    fn clone(&self) -> Self {
        Self(ffi::Vertex_clone(&self.0))
    }
}

impl fmt::Display for Vertex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (x, y, z) = self.get_coordinates();
        write!(f, "Vertex({x:.6}, {y:.6}, {z:.6})")
    }
}

impl fmt::Debug for Vertex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (x, y, z) = self.get_coordinates();
        f.debug_struct("Vertex")
            .field("x", &x)
            .field("y", &y)
            .field("z", &z)
            .finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for Vertex {}

// SAFETY: Safe because this type provides no shared mutable access, and the underlying
// C++ type is designed for thread-safe read operations.
unsafe impl Sync for Vertex {}

pub struct Shape(pub(crate) cxx::UniquePtr<ffi::Shape>);

pub use crate::ffi::ShapeType;

impl ShapeType {
    #[must_use]
    pub const fn to_str(&self) -> &'static str {
        match self {
            Self::Compound => "Compound",
            Self::CompoundSolid => "CompoundSolid",
            Self::Solid => "Solid",
            Self::Shell => "Shell",
            Self::Face => "Face",
            Self::Wire => "Wire",
            Self::Edge => "Edge",
            Self::Vertex => "Vertex",
            Self::Shape => "Shape",
        }
    }
}

impl Shape {
    #[must_use]
    pub fn fillet(&self) -> FilletBuilder {
        FilletBuilder(ffi::Shape_fillet(&self.0))
    }

    #[must_use]
    pub fn chamfer(&self) -> ChamferBuilder {
        ChamferBuilder(ffi::Shape_chamfer(&self.0))
    }

    #[must_use]
    pub fn edges(&self) -> EdgeIterator {
        EdgeIterator(ffi::EdgeIterator_create(&self.0))
    }

    #[must_use]
    pub fn faces(&self) -> FaceIterator {
        FaceIterator(ffi::FaceIterator_create(&self.0))
    }

    /// A null shape when the kernel cannot fuse them.
    #[must_use]
    pub fn fuse(&self, other: &Self) -> Self {
        Self(ffi::Shape_fuse(&self.0, &other.0))
    }

    /// A null shape when the kernel cannot subtract `other`.
    #[must_use]
    pub fn subtract(&self, other: &Self) -> Self {
        Self(ffi::Shape_subtract(&self.0, &other.0))
    }

    /// A null shape when the kernel cannot intersect them.
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Self {
        Self(ffi::Shape_intersect(&self.0, &other.0))
    }

    #[must_use]
    pub fn shell(&self) -> ShellBuilder {
        ShellBuilder(ffi::ShellBuilder_create(&self.0))
    }

    #[must_use]
    pub fn cylinder(axis: &geom::PlaneAxis, radius: f64, height: f64) -> Self {
        Self(ffi::Shape_cylinder(&axis.0, radius, height))
    }

    /// A cone frustum from `radius1` at the base to `radius2` at the top.
    #[must_use]
    pub fn cone(axis: &geom::PlaneAxis, radius1: f64, radius2: f64, height: f64) -> Self {
        Self(ffi::Shape_cone(&axis.0, radius1, radius2, height))
    }

    /// A copy with its own geometry and no triangulation, unlike `clone` which shares both.
    #[must_use]
    pub fn deep_copy(&self) -> Self {
        Self(ffi::Shape_deep_copy(&self.0))
    }

    #[must_use]
    pub fn mesh(&self) -> Mesh {
        Mesh(ffi::Shape_mesh(&self.0))
    }

    /// Mesh with per-face and per-edge mapping. Spans are index-aligned with
    /// [`Shape::faces`] and [`Shape::edges`].
    #[must_use]
    pub fn mesh_mapped(&self, deflection: f64) -> MappedMesh {
        MappedMesh(ffi::Shape_mesh_mapped(&self.0, deflection))
    }

    #[must_use]
    pub fn shape_type(&self) -> ShapeType {
        ffi::Shape_shape_type(&self.0).into()
    }

    #[must_use]
    pub fn is_null(&self) -> bool {
        ffi::Shape_is_null(&self.0)
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        ffi::Shape_is_closed(&self.0)
    }

    #[must_use]
    pub fn mass(&self) -> f64 {
        ffi::Shape_mass(&self.0)
    }

    /// Whether the kernel's topology and geometry checks pass, `false` when they cannot run.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        ffi::Shape_is_valid(&self.0)
    }

    /// Whether faces or edges of the shape cross each other, `false` when the kernel cannot tell.
    #[must_use]
    pub fn self_intersects(&self) -> bool {
        ffi::Shape_self_intersects(&self.0)
    }

    /// Minimum and maximum corner of the box around the shape, `None` for an empty shape.
    #[must_use]
    pub fn bounding_box(&self) -> Option<([f64; 3], [f64; 3])> {
        let mut out = [0.0; 6];
        ffi::Shape_bounding_box(&self.0, &mut out)
            .then(|| ([out[0], out[1], out[2]], [out[3], out[4], out[5]]))
    }

    /// A box around the shape like [`Self::bounding_box`], looser but much cheaper on curved faces.
    #[must_use]
    pub fn enclosing_box(&self) -> Option<([f64; 3], [f64; 3])> {
        let mut out = [0.0; 6];
        ffi::Shape_enclosing_box(&self.0, &mut out)
            .then(|| ([out[0], out[1], out[2]], [out[3], out[4], out[5]]))
    }

    /// The closest points between this shape and `other`, or `None` without a solution.
    #[must_use]
    pub fn distance(&self, other: &Self) -> Option<Distance> {
        let mut out = [0.0; 7];
        ffi::Shape_distance(&self.0, &other.0, &mut out).then(|| Distance {
            value: out[0],
            on_self: [out[1], out[2], out[3]],
            on_other: [out[4], out[5], out[6]],
        })
    }

    /// The solids of this shape in explorer order.
    #[must_use]
    pub fn solids(&self) -> Vec<Self> {
        to_shapes(&ffi::Shape_solids(&self.0))
    }

    /// Returns whether both shapes share the same underlying `TShape` and
    /// location, ignoring orientation.
    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        ffi::Shape_is_same(&self.0, &other.0)
    }

    /// Whether both shapes are [`Shape::is_same`] and oriented alike.
    #[must_use]
    pub fn is_equal(&self, other: &Self) -> bool {
        ffi::Shape_is_equal(&self.0, &other.0)
    }

    /// Whether the faces of this shape meeting at `edge` join tangentially, so a fillet or chamfer has no corner to cut.
    #[must_use]
    pub fn is_smooth_edge(&self, edge: &Edge) -> bool {
        ffi::Shape_is_smooth_edge(&self.0, &edge.0)
    }

    /// The edges [`Shape::is_smooth_edge`] holds smooth, judged in one pass over the shape.
    #[must_use]
    pub fn smooth_edges(&self) -> Vec<Self> {
        to_shapes(&ffi::Shape_smooth_edges(&self.0))
    }

    /// A hash that is equal for shapes [`Shape::is_same`] calls the same.
    #[must_use]
    pub fn identity_hash(&self) -> u64 {
        ffi::Shape_identity_hash(&self.0)
    }

    #[must_use]
    pub fn vertices(&self) -> VertexIterator {
        VertexIterator(ffi::VertexIterator_create(&self.0))
    }

    #[must_use]
    pub fn from_face(face: &Face) -> Self {
        Self(ffi::Shape_from_face(&face.0))
    }

    #[must_use]
    pub fn from_edge(edge: &Edge) -> Self {
        Self(ffi::Shape_from_edge(&edge.0))
    }

    #[must_use]
    pub fn from_wire(wire: &Wire) -> Self {
        Self(ffi::Shape_from_wire(&wire.0))
    }

    #[must_use]
    pub fn from_vertex(vertex: &Vertex) -> Self {
        Self(ffi::Shape_from_vertex(&vertex.0))
    }

    /// Returns `None` if [`Self::shape_type`] is not [`ShapeType::Face`].
    #[must_use]
    pub fn as_face(&self) -> Option<Face> {
        (self.shape_type() == ShapeType::Face).then(|| Face(ffi::Shape_as_face(&self.0)))
    }

    /// Returns `None` if [`Self::shape_type`] is not [`ShapeType::Edge`].
    #[must_use]
    pub fn as_edge(&self) -> Option<Edge> {
        (self.shape_type() == ShapeType::Edge).then(|| Edge(ffi::Shape_as_edge(&self.0)))
    }

    /// Returns `None` if [`Self::shape_type`] is not [`ShapeType::Vertex`].
    #[must_use]
    pub fn as_vertex(&self) -> Option<Vertex> {
        (self.shape_type() == ShapeType::Vertex).then(|| Vertex(ffi::Shape_as_vertex(&self.0)))
    }

    /// This shape with neighboring faces and edges on one surface or curve merged.
    #[must_use]
    pub fn unify_same_domain(&self) -> SameDomainUnion {
        SameDomainUnion(ffi::Shape_unify_same_domain(&self.0))
    }

    #[must_use]
    pub fn fuse_op(&self, other: &Self) -> ShapeOperation {
        ShapeOperation(ffi::Shape_fuse_op(&self.0, &other.0))
    }

    /// Transformed copy of this shape, with per-subshape history.
    #[must_use]
    pub fn transform_op(&self, transformation: &geom::Transformation) -> ShapeOperation {
        ShapeOperation(ffi::Shape_transform_op(&self.0, &transformation.0))
    }

    /// This shape moved by a rigid `transformation`, sharing its geometry and
    /// triangulation unlike [`Shape::transform_op`], with per-subshape history.
    #[must_use]
    pub fn moved_op(&self, transformation: &geom::Transformation) -> ShapeOperation {
        ShapeOperation(ffi::Shape_moved_op(&self.0, &transformation.0))
    }

    #[must_use]
    pub fn subtract_op(&self, other: &Self) -> ShapeOperation {
        ShapeOperation(ffi::Shape_subtract_op(&self.0, &other.0))
    }

    #[must_use]
    pub fn intersect_op(&self, other: &Self) -> ShapeOperation {
        ShapeOperation(ffi::Shape_intersect_op(&self.0, &other.0))
    }

    /// This shape without `other` and `other` without this shape, cut from one
    /// intersection, `None` when either cut fails.
    #[must_use]
    pub fn differences(&self, other: &Self) -> Option<(Self, Self)> {
        let mut cuts = to_shapes(&ffi::Shape_differences(&self.0, &other.0)).into_iter();
        Some((cuts.next()?, cuts.next()?))
    }
}

impl Clone for Shape {
    fn clone(&self) -> Self {
        Self(ffi::Shape_clone(&self.0))
    }
}

impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Shape({})", self.shape_type().to_str())
    }
}

impl fmt::Debug for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shape")
            .field("type", &self.shape_type().to_str())
            .field("is_null", &self.is_null())
            .field("is_closed", &self.is_closed())
            .finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for Shape {}

// SAFETY: Safe because this type provides no shared mutable access, and the underlying
// C++ type is designed for thread-safe read operations.
unsafe impl Sync for Shape {}

/// The minimum distance between two shapes and where it is reached.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Distance {
    pub value: f64,
    pub on_self: [f64; 3],
    pub on_other: [f64; 3],
}

pub struct Mesh(pub(crate) cxx::UniquePtr<ffi::Mesh>);

impl Mesh {
    #[must_use]
    pub fn indices(&self) -> Vec<usize> {
        let mesh = &*self.0;
        let mut indices = Vec::new();
        for i in 0..ffi::Mesh_indices_size(mesh) {
            indices.push(ffi::Mesh_indices_at(mesh, i));
        }
        indices
    }

    #[must_use]
    pub fn vertices(&self) -> Vec<geom::Point> {
        // FIXME: This is a temporary solution, this will be optimized soon
        let mesh = &*self.0;
        let mut vertices = Vec::new();
        for i in 0..ffi::Mesh_vertices_size(mesh) {
            vertices.push(geom::Point(ffi::Mesh_vertices_at(mesh, i)));
        }
        vertices
    }

    /// Export the mesh to an OBJ file
    ///
    /// This function will write the mesh to a file in the Wavefront OBJ format.
    ///
    /// # Arguments
    /// * `path` - The path to the file to write to
    ///
    /// # Errors
    /// This function will return an error if the file cannot be created or written to.
    pub fn export_obj(&self, path: impl AsRef<Path>) -> Result<(), std::io::Error> {
        let indices = self.indices();
        let vertices = self.vertices();

        let path = path.as_ref();
        let mut file = File::create(path)?;

        // Write vertices
        for vertex in vertices {
            writeln!(file, "v {} {} {}", vertex.x(), vertex.y(), vertex.z())?;
        }

        // Write faces (indices)
        for i in (0..indices.len()).step_by(3) {
            writeln!(
                file,
                "f {} {} {}",
                indices[i] + 1,
                indices[i + 1] + 1,
                indices[i + 2] + 1
            )?;
        }
        Ok(())
    }
}

impl fmt::Debug for Mesh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mesh = &*self.0;
        f.debug_struct("Mesh")
            .field("vertices", &ffi::Mesh_vertices_size(mesh))
            .field("indices", &ffi::Mesh_indices_size(mesh))
            .finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for Mesh {}

// SAFETY: Safe because this type provides no shared mutable access, and the underlying
// C++ type is designed for thread-safe read operations.
unsafe impl Sync for Mesh {}

pub struct EdgeIterator(pub(crate) cxx::UniquePtr<ffi::EdgeIterator>);

impl Iterator for EdgeIterator {
    type Item = Edge;

    fn next(&mut self) -> Option<Self::Item> {
        // Check if we have more elements first
        let has_more = {
            let iter_ref = self.0.as_ref()?;
            ffi::EdgeIterator_more(iter_ref)
        };

        if has_more {
            let edge_ptr = ffi::EdgeIterator_next(self.0.pin_mut());
            // Ensure the edge pointer is valid
            edge_ptr.as_ref()?;
            Some(Edge(edge_ptr))
        } else {
            None
        }
    }
}

impl Clone for EdgeIterator {
    fn clone(&self) -> Self {
        Self(ffi::EdgeIterator_clone(&self.0))
    }
}

impl fmt::Debug for EdgeIterator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // TODO: be more informative
        f.debug_struct("EdgeIterator").finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for EdgeIterator {}

// SAFETY: Safe because this type provides no shared mutable access, and the underlying
// C++ type is designed for thread-safe read operations.
unsafe impl Sync for EdgeIterator {}

pub struct FaceIterator(pub(crate) cxx::UniquePtr<ffi::FaceIterator>);

impl Iterator for FaceIterator {
    type Item = Face;

    fn next(&mut self) -> Option<Self::Item> {
        if ffi::FaceIterator_more(&self.0) {
            Some(Face(ffi::FaceIterator_next(self.0.pin_mut())))
        } else {
            None
        }
    }
}

impl Clone for FaceIterator {
    fn clone(&self) -> Self {
        Self(ffi::FaceIterator_clone(&self.0))
    }
}

impl fmt::Debug for FaceIterator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // TODO: be more informative
        f.debug_struct("FaceIterator").finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for FaceIterator {}

// SAFETY: Safe because this type provides no shared mutable access, and the underlying
// C++ type is designed for thread-safe read operations.
unsafe impl Sync for FaceIterator {}

pub struct MappedMesh(pub(crate) cxx::UniquePtr<ffi::MappedMesh>);

/// Triangle span of one face inside a [`MappedMesh`], in [`Shape::faces`] iterator order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceSpan {
    pub start: usize,
    pub count: usize,
}

impl MappedMesh {
    #[must_use]
    pub fn vertices(&self) -> &[[f64; 3]] {
        ffi::MappedMesh_vertices(&self.0).as_slice().as_chunks().0
    }

    #[must_use]
    pub fn indices(&self) -> &[usize] {
        ffi::MappedMesh_indices(&self.0).as_slice()
    }

    #[must_use]
    pub fn face_spans(&self) -> Vec<FaceSpan> {
        let starts = ffi::MappedMesh_face_starts(&self.0).as_slice();
        let counts = ffi::MappedMesh_face_counts(&self.0).as_slice();
        starts
            .iter()
            .zip(counts)
            .map(|(&start, &count)| FaceSpan { start, count })
            .collect()
    }

    /// Polylines in [`Shape::edges`] iterator order.
    #[must_use]
    pub fn edge_polylines(&self) -> Vec<&[[f64; 3]]> {
        let points: &[[f64; 3]] = ffi::MappedMesh_edge_points(&self.0)
            .as_slice()
            .as_chunks()
            .0;
        let starts = ffi::MappedMesh_edge_starts(&self.0).as_slice();
        let counts = ffi::MappedMesh_edge_counts(&self.0).as_slice();
        starts
            .iter()
            .zip(counts)
            .map(|(&start, &count)| &points[start..start + count])
            .collect()
    }
}

impl fmt::Debug for MappedMesh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MappedMesh")
            .field("vertices", &self.vertices().len())
            .field("indices", &self.indices().len())
            .field("faces", &ffi::MappedMesh_face_starts(&self.0).len())
            .field("edges", &ffi::MappedMesh_edge_starts(&self.0).len())
            .finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for MappedMesh {}

// SAFETY: Safe because this type provides no shared mutable access, and the underlying
// C++ type is designed for thread-safe read operations.
unsafe impl Sync for MappedMesh {}

fn to_shapes(list: &ffi::ShapeList) -> Vec<Shape> {
    ffi::ShapeList_shapes(list)
        .iter()
        .map(|shape| Shape(ffi::Shape_clone(shape)))
        .collect()
}

/// Error returned when a modeling operation fails to produce a result.
#[derive(Debug, thiserror::Error)]
#[error("The kernel operation did not produce a valid result.")]
pub struct OperationError;

/// What a modeling operation did to each input subshape, nothing until it succeeded.
pub trait ShapeHistory {
    /// Result subshapes modified from `sub`.
    fn modified(&self, sub: &Shape) -> Vec<Shape>;
    /// Result subshapes generated by `sub`.
    fn generated(&self, sub: &Shape) -> Vec<Shape>;
    /// Whether `sub` was removed by the operation.
    fn is_deleted(&self, sub: &Shape) -> bool;
}

impl ShapeHistory for ShapeOperation {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::ShapeOperation_modified(&self.0, &sub.0))
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::ShapeOperation_generated(&self.0, &sub.0))
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        ffi::ShapeOperation_is_deleted(&self.0, &sub.0)
    }
}

impl ShapeHistory for FilletBuilder {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::FilletBuilder_modified(&self.0, &sub.0))
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::FilletBuilder_generated(&self.0, &sub.0))
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        ffi::FilletBuilder_is_deleted(&self.0, &sub.0)
    }
}

/// A modeling operation with its [`ShapeHistory`].
pub struct ShapeOperation(pub(crate) cxx::UniquePtr<ffi::ShapeOperation>);

impl ShapeOperation {
    /// # Errors
    /// Returns [`OperationError`] when the underlying algorithm reports failure.
    pub fn shape(&self) -> Result<Shape, OperationError> {
        if ffi::ShapeOperation_is_done(&self.0) {
            Ok(Shape(ffi::ShapeOperation_shape(&self.0)))
        } else {
            Err(OperationError)
        }
    }

    /// Faces swept from `profile_sub` along `spine_sub`. Empty for
    /// non-pipe operations.
    #[must_use]
    pub fn generated_pipe(&self, spine_sub: &Shape, profile_sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::ShapeOperation_generated_pipe(
            &self.0,
            &spine_sub.0,
            &profile_sub.0,
        ))
    }

    /// Start cap of an extrude, revolve or sweep. `None` when the operation has none.
    #[must_use]
    pub fn first_shape(&self) -> Option<Shape> {
        let shape = Shape(ffi::ShapeOperation_first_shape(&self.0));
        (!shape.is_null()).then_some(shape)
    }

    /// End cap of an extrude, revolve or sweep. `None` when the operation has none.
    #[must_use]
    pub fn last_shape(&self) -> Option<Shape> {
        let shape = Shape(ffi::ShapeOperation_last_shape(&self.0));
        (!shape.is_null()).then_some(shape)
    }
}

impl fmt::Debug for ShapeOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShapeOperation")
            .field("is_done", &ffi::ShapeOperation_is_done(&self.0))
            .finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
// Not `Sync`: the `&self` history queries mutate the OCCT algorithm's result lists.
unsafe impl Send for ShapeOperation {}

/// A shape with same-domain faces and edges merged, with its [`ShapeHistory`].
pub struct SameDomainUnion(cxx::UniquePtr<ffi::SameDomainUnion>);

impl SameDomainUnion {
    /// # Errors
    /// Returns [`OperationError`] when the merge failed.
    pub fn shape(&self) -> Result<Shape, OperationError> {
        let shape = ffi::SameDomainUnion_shape(&self.0);
        if shape.is_null() {
            Err(OperationError)
        } else {
            Ok(Shape(shape))
        }
    }
}

impl ShapeHistory for SameDomainUnion {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::SameDomainUnion_modified(&self.0, &sub.0))
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::SameDomainUnion_generated(&self.0, &sub.0))
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        ffi::SameDomainUnion_is_deleted(&self.0, &sub.0)
    }
}

impl fmt::Debug for SameDomainUnion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SameDomainUnion").finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for SameDomainUnion {}

pub struct VertexIterator(pub(crate) cxx::UniquePtr<ffi::VertexIterator>);

impl Iterator for VertexIterator {
    type Item = Vertex;

    fn next(&mut self) -> Option<Self::Item> {
        if ffi::VertexIterator_more(&self.0) {
            Some(Vertex(ffi::VertexIterator_next(self.0.pin_mut())))
        } else {
            None
        }
    }
}

impl Clone for VertexIterator {
    fn clone(&self) -> Self {
        Self(ffi::VertexIterator_clone(&self.0))
    }
}

impl fmt::Debug for VertexIterator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VertexIterator").finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for VertexIterator {}

// SAFETY: Safe because this type provides no shared mutable access, and the underlying
// C++ type is designed for thread-safe read operations.
unsafe impl Sync for VertexIterator {}

pub struct FilletBuilder(pub(crate) cxx::UniquePtr<ffi::FilletBuilder>);

/// Error returned when OCCT cannot build a fillet, `OpenCASCADE`s fillet algorithm is highly complex
/// and doesn't handle all cases. Usually the radius is too large for the geometry.
#[derive(Debug, thiserror::Error)]
#[error("Failed to build fillet.")]
pub struct FilletError;

impl FilletBuilder {
    pub fn add(&mut self, radius: f64, edge: &Edge) {
        ffi::FilletBuilder_add_edge(self.0.pin_mut(), radius, &edge.0);
    }
    /// # Errors
    /// Returns [`FilletError`] when OCCT cannot build the fillet, usually because the radius is too large for the geometry.
    pub fn build(&mut self) -> Result<Shape, FilletError> {
        let shape = ffi::FilletBuilder_build(self.0.pin_mut());
        (!shape.is_null()).then(|| Shape(shape)).ok_or(FilletError)
    }

    /// The vertices where the last build could not end a fillet.
    #[must_use]
    pub fn faulty_vertices(&self) -> Vec<Shape> {
        to_shapes(&ffi::FilletBuilder_faulty_vertices(&self.0))
    }

    /// The edges of each contour: every picked edge with the edges tangent to it the kernel adds.
    #[must_use]
    pub fn contours(&self) -> Vec<Vec<Shape>> {
        (1..=ffi::FilletBuilder_contour_count(&self.0))
            .map(|ic| to_shapes(&ffi::FilletBuilder_contour(&self.0, ic)))
            .collect()
    }
}

impl Clone for FilletBuilder {
    fn clone(&self) -> Self {
        Self(ffi::FilletBuilder_clone(&self.0))
    }
}

impl fmt::Debug for FilletBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // TODO: be more informative
        f.debug_struct("FilletBuilder").finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
// Not `Sync`: the `&self` history queries mutate the OCCT algorithm's result lists.
unsafe impl Send for FilletBuilder {}

pub struct ChamferBuilder(pub(crate) cxx::UniquePtr<ffi::ChamferBuilder>);

/// Error returned when OCCT cannot build a chamfer, usually because the
/// distance is too large for the geometry.
#[derive(Debug, thiserror::Error)]
#[error("Failed to build chamfer.")]
pub struct ChamferError;

impl ChamferBuilder {
    pub fn add(&mut self, distance: f64, edge: &Edge) {
        ffi::ChamferBuilder_add_edge(self.0.pin_mut(), distance, &edge.0);
    }

    /// # Errors
    /// Returns [`ChamferError`] when OCCT cannot build the chamfer.
    pub fn build(&mut self) -> Result<Shape, ChamferError> {
        let shape = ffi::ChamferBuilder_build(self.0.pin_mut());
        (!shape.is_null()).then(|| Shape(shape)).ok_or(ChamferError)
    }

    /// The edges of each contour: every picked edge with the edges tangent to it the kernel adds.
    #[must_use]
    pub fn contours(&self) -> Vec<Vec<Shape>> {
        (1..=ffi::ChamferBuilder_contour_count(&self.0))
            .map(|ic| to_shapes(&ffi::ChamferBuilder_contour(&self.0, ic)))
            .collect()
    }
}

impl Clone for ChamferBuilder {
    fn clone(&self) -> Self {
        Self(ffi::ChamferBuilder_clone(&self.0))
    }
}

impl fmt::Debug for ChamferBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChamferBuilder").finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
// Not `Sync`: the `&self` history queries mutate the OCCT algorithm's result lists.
unsafe impl Send for ChamferBuilder {}

impl ShapeHistory for ChamferBuilder {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::ChamferBuilder_modified(&self.0, &sub.0))
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::ChamferBuilder_generated(&self.0, &sub.0))
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        ffi::ChamferBuilder_is_deleted(&self.0, &sub.0)
    }
}

pub struct ShellBuilder(pub(crate) cxx::UniquePtr<ffi::ShellBuilder>);

impl ShellBuilder {
    pub fn faces_to_remove(&mut self, faces: &[&Face]) -> &mut Self {
        for face in faces {
            ffi::ShellBuilder_add_face_to_remove(self.0.pin_mut(), &face.0);
        }
        self
    }

    pub fn tolerance(&mut self, tolerance: f64) -> &mut Self {
        ffi::ShellBuilder_set_tolerance(self.0.pin_mut(), tolerance);
        self
    }

    pub fn offset(&mut self, offset: f64) -> &mut Self {
        ffi::ShellBuilder_set_offset(self.0.pin_mut(), offset);
        self
    }

    /// # Errors
    /// Returns [`ShellError`] when OCCT cannot hollow the solid.
    pub fn build(&mut self) -> Result<Shape, ShellError> {
        let shape = ffi::ShellBuilder_build(self.0.pin_mut());
        (!shape.is_null()).then(|| Shape(shape)).ok_or(ShellError)
    }
}

/// Error returned when OCCT cannot hollow a solid.
#[derive(Debug, thiserror::Error)]
#[error("Failed to shell the solid.")]
pub struct ShellError;

impl ShapeHistory for ShellBuilder {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::ShellBuilder_modified(&self.0, &sub.0))
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::ShellBuilder_generated(&self.0, &sub.0))
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        ffi::ShellBuilder_is_deleted(&self.0, &sub.0)
    }
}

impl Clone for ShellBuilder {
    fn clone(&self) -> Self {
        Self(ffi::ShellBuilder_clone(&self.0))
    }
}

impl fmt::Debug for ShellBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // TODO: be more informative
        f.debug_struct("ShellBuilder").finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
// Not `Sync`: the `&self` history queries mutate the OCCT algorithm's result lists.
unsafe impl Send for ShellBuilder {}

pub struct Edge(pub(crate) cxx::UniquePtr<ffi::Edge>);

impl Edge {
    #[must_use]
    pub fn arc_of_circle(p1: &geom::Point, p2: &geom::Point, p3: &geom::Point) -> Self {
        geom::TrimmedCurve::arc_of_circle(p1, p2, p3).into()
    }

    #[must_use]
    pub fn circle(center: &geom::Point, normal: &geom::Direction, radius: f64) -> Self {
        Self(ffi::Edge_circle(&center.0, &normal.0, radius))
    }

    /// A full circle counterclockwise around `normal` whose edge starts and ends at `start`,
    /// `None` when `start` lies on the axis.
    #[must_use]
    pub fn circle_from(
        center: &geom::Point,
        normal: &geom::Direction,
        start: &geom::Point,
    ) -> Option<Self> {
        let edge = ffi::Edge_circle_from(&center.0, &normal.0, &start.0);
        (!edge.is_null()).then(|| Self(edge))
    }

    #[must_use]
    pub fn line(p1: &geom::Point, p2: &geom::Point) -> Self {
        geom::TrimmedCurve::line(p1, p2).into()
    }

    #[must_use]
    pub fn new_with_surface(curve: &geom::Curve2D, surface: &geom::Surface) -> Self {
        Self(ffi::Edge_from_2d_curve(&curve.0, &surface.0))
    }

    /// The center of mass, `None` when the kernel can't compute it (a degenerate edge).
    #[must_use]
    pub fn centroid(&self) -> Option<geom::Point> {
        let point = ffi::Edge_centroid(&self.0);
        (!point.is_null()).then(|| geom::Point(point))
    }

    /// `None` when the kernel can't compute it.
    #[must_use]
    pub fn length(&self) -> Option<f64> {
        let mut length = 0.0;
        ffi::Edge_length(&self.0, &mut length).then_some(length)
    }

    /// [`Self::centroid`] and [`Self::length`] from one integration.
    #[must_use]
    pub fn centroid_and_length(&self) -> Option<([f64; 3], f64)> {
        let mut out = [0.0; 4];
        ffi::Edge_centroid_and_length(&self.0, &mut out).then(|| ([out[0], out[1], out[2]], out[3]))
    }

    #[must_use]
    pub fn is_line(&self) -> bool {
        ffi::Edge_is_line(&self.0)
    }

    /// The circle's center and normal, `None` when the edge is not a circle or arc.
    #[must_use]
    pub fn circle_axis(&self) -> Option<geom::Axis> {
        let axis = ffi::Edge_circle_axis(&self.0);
        (!axis.is_null()).then(|| geom::Axis(axis))
    }

    /// The radius of a circle or arc, `None` for other curves.
    #[must_use]
    pub fn circle_radius(&self) -> Option<f64> {
        let mut radius = 0.0;
        ffi::Edge_circle_radius(&self.0, &mut radius).then_some(radius)
    }

    /// The kind of curve the edge lies on, `None` when the kernel can't tell.
    #[must_use]
    pub fn curve_type(&self) -> Option<CurveType> {
        let mut out = [0.0; 4];
        let direction = |o: &[f64; 4]| [o[0], o[1], o[2]];
        match ffi::Edge_curve_type(&self.0, &mut out) {
            0 => Some(CurveType::Other),
            1 => Some(CurveType::Line {
                direction: direction(&out),
            }),
            2 => Some(CurveType::Circle {
                axis: direction(&out),
                radius: out[3],
            }),
            _ => None,
        }
    }

    /// `count` points evenly spaced in the curve's parameter from its first to its last, `None`
    /// when the kernel can't sample it.
    #[must_use]
    pub fn sample(&self, count: usize) -> Option<Vec<geom::Point>> {
        let mut out = vec![0.0; 3 * count];
        ffi::Edge_sample(&self.0, &mut out).then(|| {
            out.as_chunks::<3>()
                .0
                .iter()
                .map(|&[x, y, z]| geom::Point::new(x, y, z))
                .collect()
        })
    }

    #[must_use]
    pub fn endpoints(&self) -> (Vertex, Vertex) {
        (
            Vertex(ffi::Edge_first_vertex(&self.0)),
            Vertex(ffi::Edge_last_vertex(&self.0)),
        )
    }
}

impl Clone for Edge {
    fn clone(&self) -> Self {
        Self(ffi::Edge_clone(&self.0))
    }
}

impl From<geom::TrimmedCurve> for Edge {
    fn from(curve: geom::TrimmedCurve) -> Self {
        Self(ffi::Edge_from_curve(&curve.0))
    }
}

impl fmt::Debug for Edge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // TODO: be more informative
        f.debug_struct("Edge").finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for Edge {}

// SAFETY: Safe because this type provides no shared mutable access, and the underlying
// C++ type is designed for thread-safe read operations.
unsafe impl Sync for Edge {}

pub struct Face(pub(crate) cxx::UniquePtr<ffi::Face>);

impl Face {
    #[must_use]
    pub fn extrude(&self, vec: &geom::Vector) -> Shape {
        Shape(ffi::Face_extrude(&self.0, &vec.0))
    }

    #[must_use]
    pub fn edges(&self) -> EdgeIterator {
        EdgeIterator(ffi::EdgeIterator_create_from_face(&self.0))
    }

    #[must_use]
    pub fn surface(&self) -> geom::Surface {
        geom::Surface(ffi::Face_surface(&self.0))
    }

    /// The center of mass, `None` when the kernel can't compute it (a degenerate face).
    #[must_use]
    pub fn centroid(&self) -> Option<geom::Point> {
        let point = ffi::Face_centroid(&self.0);
        (!point.is_null()).then(|| geom::Point(point))
    }

    /// `None` when the kernel can't compute it.
    #[must_use]
    pub fn area(&self) -> Option<f64> {
        let mut area = 0.0;
        ffi::Face_area(&self.0, &mut area).then_some(area)
    }

    /// [`Self::centroid`] and [`Self::area`] from one integration.
    #[must_use]
    pub fn centroid_and_area(&self) -> Option<([f64; 3], f64)> {
        let mut out = [0.0; 4];
        ffi::Face_centroid_and_area(&self.0, &mut out).then(|| ([out[0], out[1], out[2]], out[3]))
    }

    #[must_use]
    pub fn extrude_op(&self, vec: &geom::Vector) -> ShapeOperation {
        ShapeOperation(ffi::Face_extrude_op(&self.0, &vec.0))
    }

    /// Revolution of this face around `axis` by `angle` radians, with history.
    #[must_use]
    pub fn revolve_op(&self, axis: &geom::Axis, angle: f64) -> ShapeOperation {
        ShapeOperation(ffi::Face_revolve_op(&self.0, &axis.0, angle))
    }

    /// Sweep of this face along `spine`, with history.
    #[must_use]
    pub fn pipe_op(&self, spine: &Wire) -> ShapeOperation {
        ShapeOperation(ffi::Face_pipe_op(&self.0, &spine.0))
    }

    /// Planar face from one outer loop wire and its hole wires, each hole in either direction.
    ///
    /// # Errors
    /// Returns [`FromWiresError`] when the loops do not bound a valid planar face.
    pub fn from_wires(outer: &Wire, holes: &[&Wire]) -> Result<Self, FromWiresError> {
        let mut list = ffi::ShapeList_new();
        for hole in holes {
            ffi::ShapeList_push_wire(list.pin_mut(), &hole.0);
        }
        let face = ffi::Face_from_wires(&outer.0, &list);
        (!face.is_null()).then(|| Self(face)).ok_or(FromWiresError)
    }

    /// True when the point lies inside or on the boundary of the face.
    #[must_use]
    pub fn contains_point(&self, point: &geom::Point) -> bool {
        ffi::Face_contains_point(&self.0, &point.0)
    }

    /// Whether the face's outward side is opposite to its surface's normal.
    #[must_use]
    pub fn is_reversed(&self) -> bool {
        ffi::Face_is_reversed(&self.0)
    }

    /// The radius of a cylindrical face, `None` for other surfaces.
    #[must_use]
    pub fn cylinder_radius(&self) -> Option<f64> {
        let mut radius = 0.0;
        ffi::Face_cylinder_radius(&self.0, &mut radius).then_some(radius)
    }

    /// The axis of a cylindrical face through the middle of the face's extent along it, `None` for other surfaces.
    #[must_use]
    pub fn cylinder_axis(&self) -> Option<geom::Axis> {
        let axis = ffi::Face_cylinder_axis(&self.0);
        (!axis.is_null()).then(|| geom::Axis(axis))
    }

    /// The axis of a cylindrical or conical face through the middle of the face's extent along it, `None` for other surfaces.
    #[must_use]
    pub fn revolution_axis(&self) -> Option<geom::Axis> {
        let axis = ffi::Face_revolution_axis(&self.0);
        (!axis.is_null()).then(|| geom::Axis(axis))
    }

    /// The loop bounding the face from outside, `None` for a face without wires.
    #[must_use]
    pub fn outer_wire(&self) -> Option<Wire> {
        let wire = ffi::Face_outer_wire(&self.0);
        (!wire.is_null()).then(|| Wire(wire))
    }

    /// Whether the face has loops inside its outer one, like a face a hole was cut into.
    #[must_use]
    pub fn has_holes(&self) -> bool {
        let Some(outer) = self.outer_wire() else {
            return false;
        };
        let outer: Vec<Shape> = Shape::from_wire(&outer)
            .edges()
            .map(|e| Shape::from_edge(&e))
            .collect();
        self.edges().any(|edge| {
            let edge = Shape::from_edge(&edge);
            outer.iter().all(|o| !o.is_same(&edge))
        })
    }

    /// The outward normal at the point of the face closest to `point`, `None` where it is undefined.
    #[must_use]
    pub fn normal_at(&self, point: &geom::Point) -> Option<geom::Direction> {
        let normal = ffi::Face_normal_at(&self.0, &point.0);
        (!normal.is_null()).then(|| geom::Direction(normal))
    }

    /// The ends of `edge` in the order the face's boundary runs through it,
    /// `None` when the edge does not bound the face. Looking at the face
    /// from outside, its inside lies to the left of that direction.
    #[must_use]
    pub fn edge_ends(&self, edge: &Edge) -> Option<([f64; 3], [f64; 3])> {
        let mut out = [0.0; 6];
        ffi::Face_edge_ends(&self.0, &edge.0, &mut out)
            .then(|| ([out[0], out[1], out[2]], [out[3], out[4], out[5]]))
    }

    /// Whether the face lies on both sides of `edge`, like a cylinder along its seam.
    #[must_use]
    pub fn is_seam(&self, edge: &Edge) -> bool {
        ffi::Face_is_seam(&self.0, &edge.0)
    }

    /// The kind of surface the face lies on, `None` when the kernel can't tell.
    #[must_use]
    pub fn surface_type(&self) -> Option<SurfaceType> {
        let mut out = [0.0; 5];
        let code = ffi::Face_surface_type(&self.0, &mut out);
        let axis = [out[0], out[1], out[2]];
        match code {
            0 => Some(SurfaceType::Other),
            1 => Some(SurfaceType::Plane { normal: axis }),
            2 => Some(SurfaceType::Cylinder {
                axis,
                radius: out[3],
            }),
            3 => Some(SurfaceType::Cone {
                axis,
                half_angle: out[3],
            }),
            4 => Some(SurfaceType::Sphere { radius: out[3] }),
            5 => Some(SurfaceType::Torus {
                axis,
                major: out[3],
                minor: out[4],
            }),
            _ => None,
        }
    }
}

/// The kind of curve an edge lies on, with its direction or axis as unit vectors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CurveType {
    Line { direction: [f64; 3] },
    Circle { axis: [f64; 3], radius: f64 },
    Other,
}

/// The kind of surface a face lies on. A plane's normal points out of the
/// face's material side, axes have no meaningful sign.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SurfaceType {
    Plane {
        normal: [f64; 3],
    },
    Cylinder {
        axis: [f64; 3],
        radius: f64,
    },
    Cone {
        axis: [f64; 3],
        half_angle: f64,
    },
    Sphere {
        radius: f64,
    },
    Torus {
        axis: [f64; 3],
        major: f64,
        minor: f64,
    },
    Other,
}

/// Error returned when loops cannot be turned into a planar face.
#[derive(Debug, thiserror::Error)]
#[error("Failed to build face from wires.")]
pub struct FromWiresError;

impl Clone for Face {
    fn clone(&self) -> Self {
        Self(ffi::Face_clone(&self.0))
    }
}

impl fmt::Debug for Face {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // TODO: be more informative
        f.debug_struct("Face").finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for Face {}

// SAFETY: Safe because this type provides no shared mutable access, and the underlying
// C++ type is designed for thread-safe read operations.
unsafe impl Sync for Face {}

pub struct Wire(pub(crate) cxx::UniquePtr<ffi::Wire>);

/// Error returned when edges cannot be assembled into a wire, usually because
/// they do not connect end to end.
#[derive(Debug, thiserror::Error)]
#[error("Failed to build wire.")]
pub struct WireError;

impl Wire {
    /// # Errors
    /// Returns [`WireError`] when the edges do not connect into a single wire.
    pub fn new(edges: &[&dyn AddableToWire]) -> Result<Self, WireError> {
        let mut w = ffi::WireBuilder_new();
        for edge in edges {
            edge.add_to_wire(w.pin_mut());
        }
        let wire = ffi::Wire_create(w.pin_mut());
        (!wire.is_null()).then(|| Self(wire)).ok_or(WireError)
    }

    /// # Errors
    /// Returns [`FromWiresError`] when the wire does not bound a valid planar face.
    pub fn face(&self) -> Result<Face, FromWiresError> {
        Face::from_wires(self, &[])
    }

    #[must_use]
    pub fn build_curves_3d(mut self) -> Self {
        ffi::Wire_build_curves_3d(self.0.pin_mut());
        self
    }
}

impl Clone for Wire {
    fn clone(&self) -> Self {
        Self(ffi::Wire_clone(&self.0))
    }
}

impl fmt::Debug for Wire {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // TODO: be more informative
        f.debug_struct("Wire").finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for Wire {}

// SAFETY: Safe because this type provides no shared mutable access, and the underlying
// C++ type is designed for thread-safe read operations.
unsafe impl Sync for Wire {}

impl geom::Transformable for Wire {
    fn transform(&self, transformation: &geom::Transformation) -> Self {
        Self(ffi::Wire_transform(&self.0, &transformation.0))
    }
}

pub trait AddableToWire {
    fn add_to_wire(&self, maker: Pin<&mut ffi::WireBuilder>);
}

impl AddableToWire for Edge {
    fn add_to_wire(&self, mut maker: Pin<&mut ffi::WireBuilder>) {
        ffi::WireBuilder_add_edge(maker.as_mut(), &self.0);
    }
}

impl AddableToWire for Wire {
    fn add_to_wire(&self, mut maker: Pin<&mut ffi::WireBuilder>) {
        ffi::WireBuilder_add_wire(maker.as_mut(), &self.0);
    }
}

pub struct Loft(pub(crate) cxx::UniquePtr<ffi::Loft>);

impl Loft {
    #[must_use]
    pub fn new_solid() -> Self {
        Self(ffi::Loft_create_solid())
    }

    pub fn add_wires(&mut self, wire: &[&Wire]) -> &mut Self {
        for w in wire {
            ffi::Loft_add_wire(self.0.pin_mut(), &w.0);
        }
        self
    }

    pub fn ensure_wire_compatibility(&mut self, check: bool) -> &mut Self {
        ffi::Loft_ensure_wire_compatibility(self.0.pin_mut(), check);
        self
    }

    /// # Errors
    /// Returns [`LoftError`] when OCCT cannot loft through the sections.
    pub fn build(&mut self) -> Result<Shape, LoftError> {
        let shape = ffi::Loft_build(self.0.pin_mut());
        (!shape.is_null()).then(|| Shape(shape)).ok_or(LoftError)
    }

    /// Cap face on the first section. `None` for open or unbuilt lofts.
    #[must_use]
    pub fn first_shape(&self) -> Option<Shape> {
        let shape = Shape(ffi::Loft_first_shape(&self.0));
        (!shape.is_null()).then_some(shape)
    }

    /// Cap face on the last section. `None` for open or unbuilt lofts.
    #[must_use]
    pub fn last_shape(&self) -> Option<Shape> {
        let shape = Shape(ffi::Loft_last_shape(&self.0));
        (!shape.is_null()).then_some(shape)
    }
}

/// Error returned when OCCT cannot loft through the sections.
#[derive(Debug, thiserror::Error)]
#[error("Failed to loft through the sections.")]
pub struct LoftError;

impl ShapeHistory for Loft {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::Loft_modified(&self.0, &sub.0))
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::Loft_generated(&self.0, &sub.0))
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        ffi::Loft_is_deleted(&self.0, &sub.0)
    }
}

impl Clone for Loft {
    fn clone(&self) -> Self {
        Self(ffi::Loft_clone(&self.0))
    }
}

impl fmt::Debug for Loft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // TODO: be more informative
        f.debug_struct("Loft").finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
// Not `Sync`: the `&self` history queries mutate the OCCT algorithm's result lists.
unsafe impl Send for Loft {}

pub struct Compound(pub(crate) cxx::UniquePtr<ffi::Compound>);

impl Default for Compound {
    fn default() -> Self {
        Self::builder()
    }
}

impl Compound {
    #[must_use]
    pub fn builder() -> Self {
        let mut a = ffi::Compound_new();
        ffi::Compound_init(a.pin_mut());
        Self(a)
    }

    pub fn add(&mut self, shape: &Shape) -> &mut Self {
        ffi::Compound_add_shape(self.0.pin_mut(), &shape.0);
        self
    }

    pub fn build(&mut self) -> Shape {
        Shape(ffi::Compound_build(self.0.pin_mut()))
    }
}

impl fmt::Debug for Compound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // TODO: be more informative
        f.debug_struct("Loft").finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for Compound {}

// SAFETY: Safe because this type provides no shared mutable access, and the underlying
// C++ type is designed for thread-safe read operations.
unsafe impl Sync for Compound {}
