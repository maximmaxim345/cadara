//! Shape module for geometric shapes and topological operations.
//!
//! # Panics
//! Functions in this module may panic if the underlying C++ FFI layer returns null pointers,
//! which would indicate a bug in the C++ bindings. In normal operation, these panics should never occur.
//!
//! Kernel failures come back as errors carrying the OCCT exception, and queries that answer
//! `None` or `false` for shapes they don't apply to answer the same when the kernel fails.

#![allow(clippy::missing_panics_doc)]
#![allow(clippy::fallible_impl_from)]

use crate::error::logged;
use crate::{ffi, geom, KernelError};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::pin::Pin;

pub use crate::ffi::ffi::Growth;

/// Asked by the kernel whether to give up.
pub(crate) struct StopCheck<'a>(&'a dyn Fn() -> bool);

impl StopCheck<'_> {
    pub(crate) fn stops(&self) -> bool {
        self.0()
    }
}

pub struct Vertex(pub(crate) cxx::UniquePtr<ffi::Vertex>);

impl Vertex {
    #[must_use]
    pub fn from_point(point: &geom::Point) -> Self {
        Self(ffi::Vertex_create(&point.0))
    }

    /// # Panics
    ///
    /// Never for a vertex from occara, since none of them is null.
    #[must_use]
    pub fn point(&self) -> geom::Point {
        geom::Point(ffi::Vertex_point(&self.0).expect("occara hands out no null vertex"))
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
    /// # Errors
    /// Returns [`FilletError`] when the kernel can't start a fillet on this shape.
    pub fn fillet(&self) -> Result<FilletBuilder, FilletError> {
        Ok(FilletBuilder(
            ffi::Shape_fillet(&self.0).map_err(KernelError::from)?,
        ))
    }

    /// # Errors
    /// Returns [`ChamferError`] when the kernel can't start a chamfer on this shape.
    pub fn chamfer(&self) -> Result<ChamferBuilder, ChamferError> {
        Ok(ChamferBuilder(
            ffi::Shape_chamfer(&self.0).map_err(KernelError::from)?,
        ))
    }

    #[must_use]
    pub fn edges(&self) -> EdgeIterator {
        EdgeIterator(ffi::EdgeIterator_create(&self.0))
    }

    #[must_use]
    pub fn faces(&self) -> FaceIterator {
        FaceIterator(ffi::FaceIterator_create(&self.0))
    }

    /// # Errors
    /// Returns [`OperationError`] when the kernel can't fuse them.
    pub fn fuse(&self, other: &Self) -> Result<Self, OperationError> {
        Ok(Self(
            ffi::Shape_fuse(&self.0, &other.0).map_err(KernelError::from)?,
        ))
    }

    /// # Errors
    /// Returns [`OperationError`] when the kernel can't subtract `other`.
    pub fn subtract(&self, other: &Self) -> Result<Self, OperationError> {
        Ok(Self(
            ffi::Shape_subtract(&self.0, &other.0).map_err(KernelError::from)?,
        ))
    }

    /// # Errors
    /// Returns [`OperationError`] when the kernel can't intersect them.
    pub fn intersect(&self, other: &Self) -> Result<Self, OperationError> {
        Ok(Self(
            ffi::Shape_intersect(&self.0, &other.0).map_err(KernelError::from)?,
        ))
    }

    /// What the solids of both shapes share, counting space that solids within one shape share once,
    /// which [`Shape::intersect`] counts for each solid.
    /// Like every boolean it may write into both shapes, so copy shapes other threads read.
    ///
    /// # Errors
    /// Returns [`OperationError`] when the kernel can't intersect them.
    pub fn common(&self, other: &Self) -> Result<Self, OperationError> {
        Ok(Self(
            ffi::Shape_common(&self.0, &other.0).map_err(KernelError::from)?,
        ))
    }

    #[must_use]
    pub fn shell(&self) -> ShellBuilder {
        ShellBuilder(ffi::ShellBuilder_create(&self.0))
    }

    /// # Errors
    /// Returns [`OperationError`] when the radius or height is not positive.
    pub fn cylinder(
        axis: &geom::PlaneAxis,
        radius: f64,
        height: f64,
    ) -> Result<Self, OperationError> {
        Ok(Self(
            ffi::Shape_cylinder(&axis.0, radius, height).map_err(KernelError::from)?,
        ))
    }

    /// A cone frustum from `radius1` at the base to `radius2` at the top.
    ///
    /// # Errors
    /// Returns [`OperationError`] when the sizes make no cone, like a height of zero.
    pub fn cone(
        axis: &geom::PlaneAxis,
        radius1: f64,
        radius2: f64,
        height: f64,
    ) -> Result<Self, OperationError> {
        Ok(Self(
            ffi::Shape_cone(&axis.0, radius1, radius2, height).map_err(KernelError::from)?,
        ))
    }

    /// A copy with its own geometry and no triangulation, unlike `clone` which shares both.
    ///
    /// # Errors
    /// Returns [`OperationError`] when the kernel can't copy the shape.
    pub fn deep_copy(&self) -> Result<Self, OperationError> {
        Ok(Self(
            ffi::Shape_deep_copy(&self.0).map_err(KernelError::from)?,
        ))
    }

    /// What a kernel call that fails may still write into the shape, to put back with [`ShapeState::restore`].
    #[must_use]
    pub fn state(&self) -> ShapeState {
        ShapeState(ffi::Shape_state(&self.0))
    }

    /// The shape in OCCT's binary format, then its triangulation with the deflection that was made
    /// at, which [`Self::read_binary`] of this build reads back with every shared subshape shared.
    ///
    /// # Errors
    /// Returns [`OperationError`] when the kernel can't write the shape.
    pub fn write_binary(&self) -> Result<Vec<u8>, OperationError> {
        self.written(true)
    }

    /// [`Self::write_binary`] without the triangulation, for a reader that meshes anew.
    ///
    /// # Errors
    /// Returns [`OperationError`] when the kernel can't write the shape.
    pub fn write_binary_untriangulated(&self) -> Result<Vec<u8>, OperationError> {
        self.written(false)
    }

    fn written(&self, triangles: bool) -> Result<Vec<u8>, OperationError> {
        let bytes = ffi::Shape_write_binary(&self.0, triangles).map_err(KernelError::from)?;
        Ok(bytes.as_bytes().to_vec())
    }

    /// Reads what [`Self::write_binary`] of the same build wrote.
    ///
    /// # Errors
    /// Returns [`OperationError`] when the kernel can't read `bytes`.
    pub fn read_binary(bytes: &[u8]) -> Result<Self, OperationError> {
        Ok(Self(
            ffi::Shape_read_binary(bytes).map_err(KernelError::from)?,
        ))
    }

    /// The solid bounded by `shells` of flat faces, the outer one first and one per cavity after it.
    /// The faces share `corners`, each with how far it may lie from the planes that meet there.
    ///
    /// # Errors
    /// Returns [`OperationError`] when a face names a corner there is not or has none around it, or
    /// an edge has no length.
    pub fn planar_solid(
        corners: &[([f64; 3], f64)],
        shells: &[Vec<PlanarFace>],
    ) -> Result<Self, OperationError> {
        let count = |n: usize| u32::try_from(n).map_err(|_| OperationError::Invalid);
        let points: Vec<f64> = corners.iter().flat_map(|(at, _)| *at).collect();
        let tolerances: Vec<f64> = corners.iter().map(|(_, tolerance)| *tolerance).collect();
        let faces = || shells.iter().flatten();
        // The plane of a face without a loop has no end.
        let bounded =
            |face: &PlanarFace| !face.loops.is_empty() && face.loops.iter().all(|l| l.len() > 2);
        if !faces().all(bounded) {
            return Err(OperationError::Invalid);
        }
        let planes = faces().flat_map(|face| face.point.into_iter().chain(face.normal));
        let mut loops = Vec::new();
        for face in faces() {
            loops.push(count(face.loops.len())?);
            for around in &face.loops {
                loops.push(count(around.len())?);
                loops.extend(around);
            }
        }
        let shells = shells.iter().map(|shell| count(shell.len()));
        let shells = shells.collect::<Result<Vec<u32>, _>>()?;
        let planes: Vec<f64> = planes.collect();
        let solid = ffi::Shape_planar_solid(&points, &tolerances, &planes, &loops, &shells);
        Ok(Self(solid.map_err(KernelError::from)?))
    }

    /// The triangles of [`Shape::triangulate`] at 0.01.
    ///
    /// # Errors
    /// Returns [`MeshError`] when the kernel can't triangulate the shape.
    pub fn mesh(&self) -> Result<Mesh, MeshError> {
        Ok(Mesh(ffi::Shape_mesh(&self.0).map_err(KernelError::from)?))
    }

    /// Mesh with per-face and per-edge mapping. Spans are index-aligned with
    /// [`Shape::faces`] and [`Shape::edges`]. Reads the triangulation [`Shape::triangulate`]
    /// stores, meshing only when a face holds none made at `deflection` or finer.
    ///
    /// # Errors
    /// Returns [`MeshError`] when the kernel can't triangulate the shape.
    pub fn mesh_mapped(&self, deflection: f64) -> Result<MappedMesh, MeshError> {
        Ok(MappedMesh(
            ffi::Shape_mesh_mapped(&self.0, deflection, false).map_err(KernelError::from)?,
        ))
    }

    /// [`Self::mesh_mapped`] with a surface normal at each vertex for shading.
    ///
    /// # Errors
    /// Returns [`MeshError`] when the kernel can't triangulate the shape.
    pub fn mesh_mapped_with_normals(&self, deflection: f64) -> Result<MappedMesh, MeshError> {
        Ok(MappedMesh(
            ffi::Shape_mesh_mapped(&self.0, deflection, true).map_err(KernelError::from)?,
        ))
    }

    /// Stores in the shape the triangulation [`Shape::mesh_mapped`] reads, one without triangles
    /// on each face the mesher leaves out, which no later run at `deflection` or a coarser one
    /// meshes again.
    ///
    /// # Errors
    /// Returns [`MeshError`] when the kernel can't triangulate the shape.
    pub fn triangulate(&self, deflection: f64) -> Result<(), MeshError> {
        ffi::Shape_triangulate(&self.0, deflection).map_err(KernelError::from)?;
        Ok(())
    }

    /// [`Self::triangulate`] for showing the shape, whose faces and edges stay within `deflection`
    /// until a very large one takes too many triangles. Such a face or edge is meshed coarser, however
    /// the shape then counts as meshed at `deflection`. A shape that stays below the bounds gets the
    /// triangles of [`Self::triangulate`].
    ///
    /// Returns whether the shape holds other triangles than those, also from an earlier call or on
    /// a face it shares with another shape.
    ///
    /// # Errors
    /// Returns [`MeshError`] when the kernel can't triangulate the shape.
    pub fn triangulate_bounded(&self, deflection: f64) -> Result<bool, MeshError> {
        Ok(ffi::Shape_triangulate_bounded(&self.0, deflection).map_err(KernelError::from)?)
    }

    /// [`Self::triangulate`] for a file, which stays within `deflection` whatever that takes. Returns
    /// about how many triangles it takes, and makes none when they are more than `most`. Large round
    /// faces get fewer, further apart where the surface curves less, once the kernel would take more
    /// than a gigabyte for them. `None` stands for more than any number, when the
    /// outline of a flat face alone takes gigabytes, and none are made then whatever `most` is.
    ///
    /// # Errors
    /// Returns [`MeshError`] when the kernel can't triangulate the shape.
    pub fn triangulate_exact(
        &self,
        deflection: f64,
        most: f64,
    ) -> Result<Option<PlannedTriangles>, MeshError> {
        let (mut all, mut gigabytes) = (0.0, 0.0);
        let guessed =
            ffi::Shape_triangulate_exact(&self.0, deflection, most, &mut all, &mut gigabytes)
                .map_err(KernelError::from)?;
        Ok((all < f64::MAX).then_some(PlannedTriangles {
            all,
            gigabytes,
            guessed,
        }))
    }

    /// Whether [`Shape::mesh_mapped`] at `deflection` only reads the shape.
    #[must_use]
    pub fn triangulated(&self, deflection: f64) -> bool {
        ffi::Shape_triangulated(&self.0, deflection)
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

    /// The volume of the shape, 0 when the kernel can't compute it.
    #[must_use]
    pub fn volume(&self) -> f64 {
        logged(ffi::Shape_volume(&self.0)).unwrap_or(0.0)
    }

    /// The area, the volume and its center, right to about eight digits, `None` when the kernel can't
    /// compute them.
    ///
    /// [`Self::volume`] and [`Self::area`] take a fixed number of points per face, which misses a coil cut
    /// across its wire by up to a tenth.
    #[must_use]
    pub fn measures(&self) -> Option<Measures> {
        let mut out = [0.0; 5];
        logged(ffi::Shape_measures(&self.0, &mut out))?;
        let [area, volume, x, y, z] = out;
        Some(Measures {
            area,
            volume,
            center: [x, y, z],
        })
    }

    /// The summed area of the shape's faces, `None` when the kernel can't compute it.
    #[must_use]
    pub fn area(&self) -> Option<f64> {
        logged(ffi::Shape_area(&self.0))
    }

    /// Whether the kernel's topology and geometry checks pass, `false` when they cannot run.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        logged(ffi::Shape_is_valid(&self.0)).unwrap_or(false)
    }

    /// Where each of `points` lies against the shape's solids, `None` when the kernel cannot classify them.
    #[must_use]
    pub fn classify_points(&self, points: &[[f64; 3]], tolerance: f64) -> Option<Vec<PointState>> {
        let flat: Vec<f64> = points.iter().flatten().copied().collect();
        let mut out = vec![0u8; points.len()];
        logged(ffi::Shape_classify_points(
            &self.0, &flat, tolerance, &mut out,
        ))?;
        Some(
            out.into_iter()
                .map(|state| match state {
                    0 => PointState::Inside,
                    1 => PointState::On,
                    2 => PointState::Outside,
                    _ => PointState::Unknown,
                })
                .collect(),
        )
    }

    /// The parts of every one of `lines` that lie in a solid of the shape, in order, measured from the
    /// line's point along its direction, `None` when the kernel can't tell. Many lines at once cost
    /// little more than one.
    #[must_use]
    pub fn spans_along(&self, lines: &[Line], tolerance: f64) -> Option<Vec<Vec<[f64; 2]>>> {
        let flat: Vec<f64> = lines
            .iter()
            .flat_map(|line| [line.point, line.direction])
            .flatten()
            .collect();
        let mut spans = vec![Vec::new(); lines.len()];
        for solid in self.solids() {
            let (mut out, mut ends, mut clean) = (Vec::new(), Vec::new(), Vec::new());
            logged(ffi::Shape_line_crossings(
                &solid.0, &flat, tolerance, &mut out, &mut ends, &mut clean,
            ))?
            .then_some(())?;
            let mut from = 0;
            for (((line, spans), end), clean) in lines.iter().zip(&mut spans).zip(ends).zip(clean) {
                let end = end as usize;
                let mut crossings = out[from..end].to_vec();
                from = end;
                crossings.sort_by(f64::total_cmp);
                spans.extend(if clean == 1 && crossings.len() % 2 == 0 {
                    crossings.as_chunks::<2>().0.to_vec()
                } else {
                    solid.spans_between(line, &crossings, tolerance)?
                });
            }
        }
        for spans in &mut spans {
            spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
            spans.dedup_by(|next, last| {
                let joins = next[0] <= last[1] + tolerance;
                if joins {
                    last[1] = last[1].max(next[1]);
                }
                joins
            });
        }
        Some(spans)
    }

    /// The parts of `line` between neighboring `crossings` whose middle lies in the shape, for a line
    /// that runs through an edge, which counts twice, or along a face.
    fn spans_between(
        &self,
        line: &Line,
        crossings: &[f64],
        tolerance: f64,
    ) -> Option<Vec<[f64; 2]>> {
        let parts: Vec<[f64; 2]> = crossings
            .windows(2)
            .map(|ends| [ends[0], ends[1]])
            .filter(|[from, to]| to - from > 2.0 * tolerance)
            .collect();
        let middles: Vec<[f64; 3]> = parts
            .iter()
            .map(|[from, to]| line.at(f64::midpoint(*from, *to)))
            .collect();
        let states = self.classify_points(&middles, tolerance)?;
        let inside = parts.into_iter().zip(states);
        Some(
            inside
                .filter(|(_, state)| *state == PointState::Inside)
                .map(|(part, _)| part)
                .collect(),
        )
    }

    /// Whether a face of the shape has empty space on both sides, or the shape on both sides,
    /// found from the other faces a line along its normal crosses within `step` of it.
    #[must_use]
    pub fn has_two_sided_face(&self, step: f64) -> bool {
        logged(ffi::Shape_has_two_sided_face(&self.0, step)).unwrap_or(false)
    }

    /// Whether a face of the shape has the same side on both sides where `before` had its
    /// surface with a different side on each, found as [`Self::has_two_sided_face`] finds them.
    #[must_use]
    pub fn has_new_two_sided_face(&self, before: &Self, step: f64) -> bool {
        logged(ffi::Shape_has_new_two_sided_face(&self.0, &before.0, step)).unwrap_or(false)
    }

    /// Whether each of `faces` draws whole at `deflection`: its triangles neither leave part of it out
    /// nor reach past it. A face large for its boundary is meshed coarsely first, as a fine mesh of it
    /// can take seconds, and at `deflection` only when it fails that. Meshes copies, so the faces get
    /// no triangulation.
    #[must_use]
    pub fn draw_whole(faces: &[Self], deflection: f64) -> Vec<bool> {
        let sizes: Vec<FaceSize> = faces.iter().map(FaceSize::of).collect();
        let mut whole = vec![false; faces.len()];
        let mut groups: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (i, size) in sizes.iter().enumerate() {
            groups
                .entry(size.coarseness(deflection))
                .or_default()
                .push(i);
        }
        let mut finest = groups.remove(&0).unwrap_or_default();
        for (coarseness, group) in groups {
            let coarse = deflection * f64::from(1 << coarseness);
            for (&i, meshed) in group.iter().zip(Self::meshed_areas(faces, &group, coarse)) {
                whole[i] = meshed.is_some_and(|meshed| sizes[i].fits(meshed, deflection));
            }
            finest.extend(group.into_iter().filter(|&i| !whole[i]));
        }
        for (&i, meshed) in finest
            .iter()
            .zip(Self::meshed_areas(faces, &finest, deflection))
        {
            whole[i] = meshed.is_some_and(|meshed| sizes[i].fits(meshed, deflection));
        }
        whole
    }

    /// Whether [`Self::draw_whole`] finds every face of the shape whole.
    #[must_use]
    pub fn meshes_whole(&self, deflection: f64) -> bool {
        let faces: Vec<Self> = self.faces().map(|face| Self::from_face(&face)).collect();
        Self::draw_whole(&faces, deflection)
            .into_iter()
            .all(|whole| whole)
    }

    /// The summed area of the triangles of each face of `faces` in `group`, meshed at `deflection`, `None`
    /// for one the kernel can't mesh.
    fn meshed_areas(faces: &[Self], group: &[usize], deflection: f64) -> Vec<Option<f64>> {
        if group.is_empty() {
            return Vec::new();
        }
        let mut compound = Compound::builder();
        for &i in group {
            compound.add(&faces[i]);
        }
        let copy = compound.build().deep_copy().ok();
        let Some(mesh) = copy.and_then(|copy| copy.mesh_mapped(deflection).ok()) else {
            if group.len() == 1 {
                return vec![None];
            }
            // One face the kernel fails on fails the whole group.
            let alone = |i: &usize| Self::meshed_areas(faces, &[*i], deflection);
            return group.iter().flat_map(alone).collect();
        };
        let spans = mesh.face_spans().into_iter();
        spans.map(|span| Some(mesh.area(span))).collect()
    }

    /// Whether every shell of the shape is closed, without free edges, `false` when the kernel cannot tell.
    #[must_use]
    pub fn shells_are_closed(&self) -> bool {
        logged(ffi::Shape_shells_are_closed(&self.0)).unwrap_or(false)
    }

    /// Whether the triangles of every face, made at `deflection`, end at the edges of the face and nowhere else, `false`
    /// when the kernel cannot mesh it. The mesh of a solid whose shells are closed and whose faces all pass is closed.
    /// The kernel's checks pass a round face whose outline lacks an end, which fails here. Meshes a copy, so the faces
    /// get no triangulation.
    #[must_use]
    pub fn meshes_to_edges(&self, deflection: f64) -> bool {
        logged(ffi::Shape_meshes_to_edges(&self.0, deflection)).unwrap_or(false)
    }

    /// How many hollows its solids enclose without an opening, 0 when the kernel cannot tell.
    #[must_use]
    pub fn hollows(&self) -> usize {
        logged(ffi::Shape_hollows(&self.0)).unwrap_or(0)
    }

    /// Whether the shape has a solid and every face lies in a solid whose shells are closed, `false` when the kernel cannot tell.
    #[must_use]
    pub fn is_closed_solid(&self) -> bool {
        logged(ffi::Shape_is_closed_solid(&self.0)).unwrap_or(false)
    }

    /// Whether faces or edges of the shape cross each other, `None` when the kernel cannot tell.
    #[must_use]
    pub fn self_intersects(&self) -> bool {
        self.crosses_itself().unwrap_or(false)
    }

    /// Whether faces or edges of the shape cross each other, `None` when the kernel cannot tell.
    #[must_use]
    pub fn crosses_itself(&self) -> Option<bool> {
        logged(ffi::Shape_self_intersects(&self.0))
    }

    /// Whether the shape and `other` meet in a point or a curve, `false` when the kernel cannot tell.
    #[must_use]
    pub fn meets(&self, other: &Self) -> bool {
        logged(ffi::Shape_meets(&self.0, &other.0)).unwrap_or(false)
    }

    /// Minimum and maximum corner of the box around the shape, `None` for an empty shape.
    #[must_use]
    pub fn bounding_box(&self) -> Option<([f64; 3], [f64; 3])> {
        let mut out = [0.0; 6];
        logged(ffi::Shape_bounding_box(&self.0, &mut out))?
            .then(|| ([out[0], out[1], out[2]], [out[3], out[4], out[5]]))
    }

    /// The smallest box around the shape, which unlike [`Self::bounding_box`] no triangulation the
    /// shape holds shifts. It can take a tenth of a second on many curved faces.
    #[must_use]
    pub fn exact_box(&self) -> Option<([f64; 3], [f64; 3])> {
        let mut out = [0.0; 6];
        logged(ffi::Shape_exact_box(&self.0, &mut out))?
            .then(|| ([out[0], out[1], out[2]], [out[3], out[4], out[5]]))
    }

    /// A box around the shape like [`Self::bounding_box`], looser but much cheaper on curved faces.
    #[must_use]
    pub fn enclosing_box(&self) -> Option<([f64; 3], [f64; 3])> {
        let mut out = [0.0; 6];
        logged(ffi::Shape_enclosing_box(&self.0, &mut out))?
            .then(|| ([out[0], out[1], out[2]], [out[3], out[4], out[5]]))
    }

    /// The closest points between this shape and `other`, or `None` without a solution.
    #[must_use]
    pub fn distance(&self, other: &Self) -> Option<Distance> {
        let mut out = [0.0; 7];
        logged(ffi::Shape_distance(&self.0, &other.0, &mut out))?.then(|| Distance::read(out))
    }

    /// The closest points of shapes at most `reach`, a small distance, apart. The value is infinite
    /// when they are farther apart, which between spline edges is told a hundred times sooner than
    /// by [`Self::distance`]. The value always is the distance between the two points, which may lie
    /// up to 1e-7 farther apart than the nearest ones.
    ///
    /// Both find the same shapes near each other, except that the kernel now and then takes one of
    /// two solids far apart for inside the other or misses where nearly parallel lines cross, and
    /// this doesn't. Where shapes meet in several places or a solid reaches into another, the points
    /// may be those of another place. Which one [`Self::distance`] gives depends on the number of
    /// processors.
    #[must_use]
    pub fn distance_within(&self, other: &Self, reach: f64) -> Option<Distance> {
        let mut out = [0.0; 7];
        logged(ffi::Shape_distance_within(
            &self.0, &other.0, reach, &mut out,
        ))?
        .then(|| Distance::read(out))
    }

    /// Like [`Self::distance`], which takes minutes between large shapes with many places equally
    /// near, `None` also when `stop` ended it.
    #[must_use]
    pub fn distance_until(&self, other: &Self, stop: &Stop) -> Option<Distance> {
        let mut out = [0.0; 7];
        logged(ffi::Shape_distance_until(
            &self.0, &other.0, &stop.0, &mut out,
        ))?
        .then(|| Distance::read(out))
    }

    /// Whether a face is anything but a plane, cylinder, cone or sphere.
    #[must_use]
    pub fn has_freeform_face(&self) -> bool {
        logged(ffi::Shape_has_freeform_face(&self.0)).unwrap_or(true)
    }

    /// The closest points between this shape and `other` like [`Self::distance`], which can
    /// take another spot of two freeform faces for their closest one. This starts from their
    /// triangles as well, so it takes longer and triangulates both shapes.
    #[must_use]
    pub fn closest(&self, other: &Self) -> Option<Closest> {
        let mut out = [0.0; 8];
        logged(ffi::Shape_closest(&self.0, &other.0, &mut out))?.then(|| Closest {
            distance: Distance {
                value: out[0],
                on_self: [out[1], out[2], out[3]],
                on_other: [out[4], out[5], out[6]],
            },
            least: out[7],
        })
    }

    /// The solids of this shape in explorer order.
    #[must_use]
    pub fn solids(&self) -> Vec<Self> {
        to_shapes(&ffi::Shape_solids(&self.0))
    }

    /// The shapes this one directly holds, such as the shapes added to a compound, in order.
    #[must_use]
    pub fn children(&self) -> Vec<Self> {
        to_shapes(&ffi::Shape_children(&self.0))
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
        logged(ffi::Shape_is_smooth_edge(&self.0, &edge.0)).unwrap_or(false)
    }

    /// The edges [`Shape::is_smooth_edge`] holds smooth, judged in one pass over the shape.
    #[must_use]
    pub fn smooth_edges(&self) -> Vec<Self> {
        logged(ffi::Shape_smooth_edges(&self.0)).map_or_else(Vec::new, |list| to_shapes(&list))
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

    /// The solid `faces` close around, in any orientation. Faces that meet share their edges.
    ///
    /// # Errors
    /// Returns [`OperationError`] when the faces leave an opening or close around several solids.
    pub fn solid_of_faces(faces: &[Self]) -> Result<Self, OperationError> {
        Ok(Self(
            ffi::Shape_solid_of_faces(&shape_list(faces)).map_err(KernelError::from)?,
        ))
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
        if self.shape_type() == ShapeType::Face {
            logged(ffi::Shape_as_face(&self.0)).map(Face)
        } else {
            None
        }
    }

    /// Returns `None` if [`Self::shape_type`] is not [`ShapeType::Edge`].
    #[must_use]
    pub fn as_edge(&self) -> Option<Edge> {
        if self.shape_type() == ShapeType::Edge {
            logged(ffi::Shape_as_edge(&self.0)).map(Edge)
        } else {
            None
        }
    }

    /// Returns `None` if [`Self::shape_type`] is not [`ShapeType::Wire`].
    #[must_use]
    pub fn as_wire(&self) -> Option<Wire> {
        if self.shape_type() == ShapeType::Wire {
            logged(ffi::Shape_as_wire(&self.0)).map(Wire)
        } else {
            None
        }
    }

    /// Returns `None` if [`Self::shape_type`] is not [`ShapeType::Vertex`].
    #[must_use]
    pub fn as_vertex(&self) -> Option<Vertex> {
        if self.shape_type() == ShapeType::Vertex {
            logged(ffi::Shape_as_vertex(&self.0)).map(Vertex)
        } else {
            None
        }
    }

    /// This shape with neighboring faces and edges on one surface or curve merged.
    #[must_use]
    pub fn unify_same_domain(&self) -> SameDomainUnion {
        SameDomainUnion(ffi::Shape_unify_same_domain(&self.0).map_err(KernelError::from))
    }

    /// A copy with its own geometry and no triangulation, which finds the copy of each subshape.
    #[must_use]
    pub fn copy_op(&self) -> ShapeCopy {
        ShapeCopy(ShapeOperation::from(ffi::Shape_copy_op(&self.0)))
    }

    #[must_use]
    pub fn fuse_op(&self, other: &Self) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_fuse_op(&self.0, &other.0))
    }

    /// Transformed copy of this shape, with per-subshape history.
    #[must_use]
    pub fn transform_op(&self, transformation: &geom::Transformation) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_transform_op(&self.0, &transformation.0))
    }

    /// This shape moved by a rigid `transformation`, sharing its geometry and
    /// triangulation unlike [`Shape::transform_op`], with per-subshape history.
    #[must_use]
    pub fn moved_op(&self, transformation: &geom::Transformation) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_moved_op(&self.0, &transformation.0))
    }

    /// This solid with `ridges` on its walls that run straight `down`, without a boolean, so also
    /// quick on spline walls. Six faces are generated from the edge of each ridge: the slope
    /// next to the edge, the crest, the other slope, the two ends, and the piece of the wall it
    /// stands on, which is not part of the result but closes the others to a solid. Where one
    /// edge has several ridges they come ridge after ridge. Check that the result is valid,
    /// since ridges may cross each other.
    ///
    /// Fails when a wall leans or is not large enough around a ridge, or a ridge leaves its edge.
    #[must_use]
    pub fn ridges_op(&self, down: &geom::Vector, ridges: &[Ridge]) -> ShapeOperation {
        let edges: Vec<Self> = ridges.iter().map(|r| Self::from_edge(&r.edge)).collect();
        let numbers: Vec<f64> = ridges
            .iter()
            .flat_map(|ridge| {
                let points = ridge.along.iter().flat_map(|p| [p.x(), p.y(), p.z()]);
                points.chain([ridge.margin, ridge.from, ridge.to, ridge.height])
            })
            .collect();
        ShapeOperation::from(ffi::Shape_ridges_op(
            &self.0,
            &shape_list(&edges),
            &down.0,
            &numbers,
        ))
    }

    #[must_use]
    pub fn subtract_op(&self, other: &Self) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_subtract_op(&self.0, &other.0))
    }

    #[must_use]
    pub fn intersect_op(&self, other: &Self) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_intersect_op(&self.0, &other.0))
    }

    /// This shape fused with every one of `tools`, which may overlap each other, in one boolean.
    #[must_use]
    pub fn fuse_all_op(&self, tools: &[Self]) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_fuse_all_op(&self.0, &shape_list(tools)))
    }

    /// This shape without every one of `tools`, which may overlap each other, in one boolean.
    #[must_use]
    pub fn subtract_all_op(&self, tools: &[Self]) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_subtract_all_op(&self.0, &shape_list(tools)))
    }

    /// [`Shape::fuse_all_op`] that treats gaps and overlaps up to `fuzzy` as touching.
    #[must_use]
    pub fn fuse_all_fuzzy_op(&self, tools: &[Self], fuzzy: f64) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_fuse_all_fuzzy_op(
            &self.0,
            &shape_list(tools),
            fuzzy,
        ))
    }

    /// [`Shape::fuse_all_op`] that leaves this shape and `tools` as they are, where the other booleans may
    /// raise tolerances in them. Treats gaps and overlaps up to `fuzzy` as touching.
    #[must_use]
    pub fn fuse_all_intact_op(&self, tools: &[Self], fuzzy: f64) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_fuse_all_intact_op(
            &self.0,
            &shape_list(tools),
            fuzzy,
        ))
    }

    /// [`Shape::subtract_all_op`] that treats gaps and overlaps up to `fuzzy` as touching.
    #[must_use]
    pub fn subtract_all_fuzzy_op(&self, tools: &[Self], fuzzy: f64) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_subtract_all_fuzzy_op(
            &self.0,
            &shape_list(tools),
            fuzzy,
        ))
    }

    /// What this shape shares with any of `tools`, which may overlap each other, in one boolean.
    #[must_use]
    pub fn intersect_all_op(&self, tools: &[Self]) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_intersect_all_op(&self.0, &shape_list(tools)))
    }

    /// [`Shape::intersect_all_op`] that treats gaps and overlaps up to `fuzzy` as touching.
    #[must_use]
    pub fn intersect_all_fuzzy_op(&self, tools: &[Self], fuzzy: f64) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_intersect_all_fuzzy_op(
            &self.0,
            &shape_list(tools),
            fuzzy,
        ))
    }

    /// This shape cut into pieces by `tools`, which stay out of the result.
    #[must_use]
    pub fn split_op(&self, tools: &[Self]) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_split_op(&self.0, &shape_list(tools)))
    }

    /// This solid with all its faces moved out by `distance`, sharp edges staying sharp.
    /// Every face, edge and corner counts as modified into the one it became.
    ///
    /// It fails once `stop` says so, which the kernel asks now and then.
    /// The kernel hands out some broken solids as sound ones, so check what comes back.
    #[must_use]
    pub fn grow_op(&self, distance: f64, how: Growth, stop: &dyn Fn() -> bool) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_grow_op(
            &self.0,
            distance,
            &how,
            &StopCheck(stop),
        ))
    }

    /// The distance between the shells of this solid and `other`, also when one lies inside the other,
    /// `None` when the kernel can't tell.
    #[must_use]
    pub fn shell_distance(&self, other: &Self) -> Option<f64> {
        logged(ffi::Shape_shell_distance(&self.0, &other.0))
    }

    /// Whether growing by `distance` closes round holes or inner roundings of this solid, `None` when the kernel fails.
    /// The kernel then needs [`Growth::without_closing`].
    #[must_use]
    pub fn closes_by(&self, distance: f64) -> Option<bool> {
        logged(ffi::Shape_closes_by(&self.0, distance))
    }

    /// This solid with its closed hollows filled, any other shape as it is.
    /// It shares the outer faces, `None` when the kernel fails.
    #[must_use]
    pub fn without_hollows(&self) -> Option<Self> {
        logged(ffi::Shape_without_hollows(&self.0)).map(Self)
    }

    /// This solid without `faces`, the faces around them grown until they close the gap.
    #[must_use]
    pub fn remove_faces_op(&self, faces: &[Self]) -> FaceRemoval {
        FaceRemoval(ShapeOperation::from(ffi::Shape_remove_faces_op(
            &self.0,
            &shape_list(faces),
        )))
    }

    /// This solid with `faces` moved by `distance` along their outward normals, the faces around them grown or cut to follow.
    /// Every face, edge and corner counts as modified into the one it became.
    #[must_use]
    pub fn offset_faces_op(&self, faces: &[Self], distance: f64) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_offset_faces_op(
            &self.0,
            &shape_list(faces),
            distance,
        ))
    }

    /// Like [`offset_faces_op`](Self::offset_faces_op), but the kernel only sees `faces` and the ones that touch them.
    /// The rest of the solid can't make it fail and keeps its faces, edges and corners themselves.
    #[must_use]
    pub fn offset_patch_op(&self, faces: &[Self], distance: f64) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_offset_patch_op(
            &self.0,
            &shape_list(faces),
            distance,
        ))
    }

    /// Like [`offset_faces_op`](Self::offset_faces_op), but with every face that spans more than half a turn in pieces
    /// until the faces moved. The kernel fails on such a face where another one, like the side of a rib, meets it twice.
    /// Fails when the solid has no such face.
    #[must_use]
    pub fn offset_split_op(&self, faces: &[Self], distance: f64) -> ShapeOperation {
        ShapeOperation::from(ffi::Shape_offset_split_op(
            &self.0,
            &shape_list(faces),
            distance,
        ))
    }

    /// The solid between `faces`, which share edges, and the same faces moved by `thickness` along their outward normals.
    /// It holds copies of `faces` turned around. Its history modifies each face and edge of `faces` into its copy,
    /// and each face generates the moved one.
    #[must_use]
    pub fn thicken_op(faces: &[Self], thickness: f64) -> ShapeOperation {
        ShapeOperation::from(ffi::thicken_op(&shape_list(faces), thickness))
    }

    /// This solid with `faces` moved by `motion`, the others cut or grown on the surface they have until all meet again.
    /// Every face, edge and corner counts as modified into the one it became.
    #[must_use]
    pub fn move_faces_op(&self, faces: &[Self], motion: &FaceMotion) -> ShapeOperation {
        let (axis, amount, turns) = motion.parts();
        ShapeOperation::from(ffi::Shape_move_faces_op(
            &self.0,
            &shape_list(faces),
            axis,
            amount,
            turns,
        ))
    }

    /// This shape without `other` and `other` without this shape, cut from one
    /// intersection, `None` when either cut fails.
    ///
    /// On freeform bodies the kernel can keep the whole body in a cut. Solids holding material
    /// both shapes have are left out, told by the faces both have on the same surface.
    #[must_use]
    pub fn differences(&self, other: &Self) -> Option<(Self, Self)> {
        let cuts = logged(ffi::Shape_differences(&self.0, &other.0))?;
        let mut cuts = to_shapes(&cuts).into_iter();
        Some((cuts.next()?, cuts.next()?))
    }

    /// Whether `cuts`, the [`Shape::differences`] to `before`, hold every face of this shape
    /// that lies on no surface of `before`, each area within the share `tolerance`.
    /// `false` when no face is new.
    #[must_use]
    pub fn new_faces_bound(&self, before: &Self, cuts: &[Self], tolerance: f64) -> bool {
        logged(ffi::Shape_new_faces_bound(
            &self.0,
            &before.0,
            &shape_list(cuts),
            tolerance,
        ))
        .unwrap_or(false)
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

// SAFETY: Reading a shape from several threads is safe. Clones share faces and edges, and some
// operations write into them (`docs/architecture.md`, "Thread safety"), so a shape other threads
// hold must be triangulated before they get it, and copied with `deep_copy` before such an operation.
unsafe impl Sync for Shape {}

/// A line through a point along a direction of length 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    pub point: [f64; 3],
    pub direction: [f64; 3],
}

impl Line {
    /// The point `along` the line.
    #[must_use]
    pub fn at(&self, along: f64) -> [f64; 3] {
        std::array::from_fn(|i| self.direction[i].mul_add(along, self.point[i]))
    }
}

/// The tolerances, flags, points and curves the vertices, edges and faces of a shape had when
/// [`Shape::state`] took them, without the surfaces.
///
/// Two states of one shape write into the same faces and edges, so none goes to another thread. A
/// clone of the shape can, which must not be used while a state is put back:
///
/// ```compile_fail,E0277
/// fn needs_send<T: Send>() {}
/// needs_send::<occara::shape::ShapeState>();
/// ```
pub struct ShapeState(cxx::UniquePtr<ffi::ShapeState>);

impl ShapeState {
    /// Puts the state back into the shape and every clone of it, for as often as needed.
    ///
    /// What a successful operation made shares faces and edges with the shape, so it must be gone.
    pub fn restore(&self) {
        ffi::ShapeState_restore(&self.0);
    }
}

impl fmt::Debug for ShapeState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShapeState").finish_non_exhaustive()
    }
}

/// Where a point lies against a solid, `Unknown` when the kernel cannot tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointState {
    Inside,
    On,
    Outside,
    Unknown,
}

/// What [`Shape::measures`] finds. A shape without a solid has a volume of 0 and its center at the origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measures {
    pub area: f64,
    pub volume: f64,
    pub center: [f64; 3],
}

/// About how many triangles [`Shape::triangulate_exact`] takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlannedTriangles {
    pub all: f64,
    /// The memory the largest faces take, which are meshed at the same time.
    pub gigabytes: f64,
    /// Whether most of them lie on faces that are narrow strips of their surface, so that `all`
    /// can be far off.
    pub guessed: bool,
}

/// The minimum distance between two shapes and where it is reached.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Distance {
    pub value: f64,
    pub on_self: [f64; 3],
    pub on_other: [f64; 3],
}

impl Distance {
    const fn read(out: [f64; 7]) -> Self {
        Self {
            value: out[0],
            on_self: [out[1], out[2], out[3]],
            on_other: [out[4], out[5], out[6]],
        }
    }
}

/// Ends kernel work another thread does, from when on it gives no result.
pub struct Stop(cxx::UniquePtr<ffi::StopSignal>);

impl Stop {
    pub fn stop(&self) {
        ffi::StopSignal_stop(&self.0);
    }
}

impl Default for Stop {
    fn default() -> Self {
        Self(ffi::StopSignal_create())
    }
}

impl fmt::Debug for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stop").finish_non_exhaustive()
    }
}

// SAFETY: The C++ type holds only an atomic flag.
unsafe impl Send for Stop {}

// SAFETY: The C++ type holds only an atomic flag.
unsafe impl Sync for Stop {}

/// What [`Shape::closest`] finds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Closest {
    pub distance: Distance,
    /// No points of the two shapes are closer than this. Below the distance only when the search
    /// gave up before it was sure of it.
    pub least: f64,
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

/// The size of a face, which [`Shape::draw_whole`] holds its mesh against.
struct FaceSize {
    area: Option<f64>,
    boundary: f64,
}

impl FaceSize {
    fn of(face: &Shape) -> Self {
        Self {
            area: face.area(),
            boundary: face.edges().filter_map(|edge| edge.length()).sum(),
        }
    }

    /// How often `finest` doubles to a deflection that takes the same small share of every face.
    fn coarseness(&self, finest: f64) -> u32 {
        // A coarser mesh misses broken faces that a fine one finds.
        const SHARE: f64 = 0.02;
        const MOST: u32 = 20;
        let wanted = self.area.unwrap_or(0.0).abs() / self.boundary * SHARE;
        (1..=MOST)
            .take_while(|&doubled| wanted.is_finite() && finest * f64::from(1 << doubled) <= wanted)
            .last()
            .unwrap_or(0)
    }

    /// Whether triangles of the summed area `meshed` cover the face as those made at `deflection` should.
    fn fits(&self, meshed: f64, deflection: f64) -> bool {
        // How much of a curved face its flat triangles may leave out.
        const SHARE: f64 = 0.1;
        // The chords along the boundary lie up to the deflection beside it.
        self.area.is_some_and(|area| {
            (meshed - area).abs() <= area.abs().mul_add(SHARE, self.boundary * deflection)
        })
    }
}

impl MappedMesh {
    #[must_use]
    pub fn vertices(&self) -> &[[f64; 3]] {
        ffi::MappedMesh_vertices(&self.0).as_slice().as_chunks().0
    }

    /// Outward unit normals per vertex, zero where undefined. Empty unless requested with
    /// [`Shape::mesh_mapped_with_normals`].
    #[must_use]
    pub fn normals(&self) -> &[[f32; 3]] {
        ffi::MappedMesh_normals(&self.0).as_slice().as_chunks().0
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

    /// The summed area of the triangles in `span`.
    fn area(&self, span: FaceSpan) -> f64 {
        let vertices = self.vertices();
        let triangles = self.indices()[span.start..span.start + span.count]
            .as_chunks::<3>()
            .0;
        triangles
            .iter()
            .map(|&[a, b, c]| {
                let from_a = |i: usize| -> [f64; 3] {
                    std::array::from_fn(|axis| vertices[i][axis] - vertices[a][axis])
                };
                let (u, v) = (from_a(b), from_a(c));
                let cross = [
                    u[1].mul_add(v[2], -(u[2] * v[1])),
                    u[2].mul_add(v[0], -(u[0] * v[2])),
                    u[0].mul_add(v[1], -(u[1] * v[0])),
                ];
                cross.iter().map(|x| x * x).sum::<f64>().sqrt() / 2.0
            })
            .sum()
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

pub(crate) fn shape_list(shapes: &[Shape]) -> cxx::UniquePtr<ffi::ShapeList> {
    let mut list = ffi::ShapeList_new();
    for shape in shapes {
        ffi::ShapeList_push_shape(list.pin_mut(), &shape.0);
    }
    list
}

pub(crate) fn to_shapes(list: &ffi::ShapeList) -> Vec<Shape> {
    ffi::ShapeList_shapes(list)
        .iter()
        .map(|shape| Shape(ffi::Shape_clone(shape)))
        .collect()
}

/// A flat face of [`Shape::planar_solid`].
#[derive(Debug, Clone, PartialEq)]
pub struct PlanarFace {
    /// A point of its plane.
    pub point: [f64; 3],
    /// The normal of its plane out of the solid, of any length but 0.
    pub normal: [f64; 3],
    /// The corners around it, counterclockwise seen from outside, and those around each hole
    /// clockwise, as indices.
    pub loops: Vec<Vec<u32>>,
}

/// Error returned when a modeling operation fails to produce a result.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OperationError {
    #[error("The kernel operation failed: {0}")]
    Kernel(#[from] KernelError),
    #[error("The kernel operation did not produce a valid result.")]
    Invalid,
}

/// Error returned when the kernel can't triangulate a shape.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("The kernel can't triangulate the shape: {0}")]
pub struct MeshError(#[from] KernelError);

/// The shapes `list` holds, none when the kernel failed to list them.
pub(crate) fn listed(list: Result<cxx::UniquePtr<ffi::ShapeList>, cxx::Exception>) -> Vec<Shape> {
    logged(list).map_or_else(Vec::new, |list| to_shapes(&list))
}

/// A ridge on a wall that runs straight down from an edge, or a groove in it, for
/// [`Shape::ridges_op`]. Its slopes stand at 45 degrees.
#[derive(Debug, Clone)]
pub struct Ridge {
    /// The edge of the solid at the top of the wall.
    pub edge: Edge,
    /// Where the ridge starts, its middle and its end, which may lie beside the edge.
    pub along: [geom::Point; 3],
    /// How much longer the ridge is at both ends.
    pub margin: f64,
    /// How far below the edge the ridge starts and ends, more than twice its height apart.
    pub from: f64,
    pub to: f64,
    /// How far the ridge rises out of the solid, negative for a groove into it.
    pub height: f64,
}

/// What a modeling operation did to each input subshape, nothing until it succeeded.
///
/// These questions fill lists inside the kernel's algorithm. A clone would share the algorithm, also
/// with another thread, so a builder can't be cloned:
///
/// ```compile_fail,E0277
/// fn needs_clone<T: Clone>() {}
/// needs_clone::<occara::shape::ShellBuilder>();
/// ```
/// ```compile_fail,E0277
/// fn needs_clone<T: Clone>() {}
/// needs_clone::<occara::shape::FilletBuilder>();
/// ```
/// ```compile_fail,E0277
/// fn needs_clone<T: Clone>() {}
/// needs_clone::<occara::shape::ChamferBuilder>();
/// ```
/// ```compile_fail,E0277
/// fn needs_clone<T: Clone>() {}
/// needs_clone::<occara::shape::Loft>();
/// ```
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
        self.0.as_ref().map_or_else(
            |_| Vec::new(),
            |operation| listed(ffi::ShapeOperation_modified(operation, &sub.0)),
        )
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        self.0.as_ref().map_or_else(
            |_| Vec::new(),
            |operation| listed(ffi::ShapeOperation_generated(operation, &sub.0)),
        )
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        self.0.as_ref().is_ok_and(|operation| {
            logged(ffi::ShapeOperation_is_deleted(operation, &sub.0)).unwrap_or(false)
        })
    }
}

impl ShapeHistory for FilletBuilder {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        listed(ffi::FilletBuilder_modified(&self.0, &sub.0))
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        listed(ffi::FilletBuilder_generated(&self.0, &sub.0))
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        logged(ffi::FilletBuilder_is_deleted(&self.0, &sub.0)).unwrap_or(false)
    }
}

/// How [`Shape::move_faces_op`] moves faces.
#[derive(Debug, Clone)]
pub enum FaceMotion {
    Along {
        axis: geom::Axis,
        distance: f64,
    },
    /// Turned by `angle` in radians.
    About {
        axis: geom::Axis,
        angle: f64,
    },
}

impl FaceMotion {
    fn parts(&self) -> (&ffi::Axis, f64, bool) {
        match self {
            Self::Along { axis, distance } => (&axis.0, *distance, false),
            Self::About { axis, angle } => (&axis.0, *angle, true),
        }
    }

    /// Whether `edge`, where the face `moved` by this meets the face `still`, keeps its curve: it slides along the still
    /// face, or the moved face slides along it. Faces that run smoothly into each other only meet again when it does.
    #[must_use]
    pub fn keeps_edge(&self, edge: &Edge, moved: &Face, still: &Face) -> bool {
        let (axis, amount, turns) = self.parts();
        logged(ffi::edge_follows(
            &edge.0, &moved.0, &still.0, axis, amount, turns,
        ))
        .unwrap_or(false)
    }

    /// Whether this only slides `face` along its own surface, as a hole moved along its axis.
    #[must_use]
    pub fn slides(&self, face: &Face) -> bool {
        let (axis, amount, turns) = self.parts();
        logged(ffi::face_slides(&face.0, axis, amount, turns)).unwrap_or(false)
    }
}

/// A modeling operation with its [`ShapeHistory`], or why the kernel could not start it.
pub struct ShapeOperation(Result<cxx::UniquePtr<ffi::ShapeOperation>, KernelError>);

impl From<Result<cxx::UniquePtr<ffi::ShapeOperation>, cxx::Exception>> for ShapeOperation {
    fn from(operation: Result<cxx::UniquePtr<ffi::ShapeOperation>, cxx::Exception>) -> Self {
        Self(operation.map_err(KernelError::from))
    }
}

impl ShapeOperation {
    /// # Errors
    /// Returns [`OperationError`] when the underlying algorithm reports failure or gives no shape.
    pub fn shape(&self) -> Result<Shape, OperationError> {
        let operation = self.0.as_ref().map_err(Clone::clone)?;
        let shape = Shape(ffi::ShapeOperation_shape(operation).map_err(KernelError::from)?);
        if shape.is_null() {
            return Err(OperationError::Invalid);
        }
        Ok(shape)
    }

    /// Faces swept from `profile_sub` along `spine_sub`. Empty for
    /// non-pipe operations.
    #[must_use]
    pub fn generated_pipe(&self, spine_sub: &Shape, profile_sub: &Shape) -> Vec<Shape> {
        let Ok(operation) = &self.0 else {
            return Vec::new();
        };
        listed(ffi::ShapeOperation_generated_pipe(
            operation,
            &spine_sub.0,
            &profile_sub.0,
        ))
    }

    /// Start cap of an extrude, revolve or sweep. `None` when the operation has none.
    #[must_use]
    pub fn first_shape(&self) -> Option<Shape> {
        let shape = Shape(logged(ffi::ShapeOperation_first_shape(
            self.0.as_ref().ok()?,
        ))?);
        (!shape.is_null()).then_some(shape)
    }

    /// End cap of an extrude, revolve or sweep. `None` when the operation has none.
    #[must_use]
    pub fn last_shape(&self) -> Option<Shape> {
        let shape = Shape(logged(ffi::ShapeOperation_last_shape(
            self.0.as_ref().ok()?,
        ))?);
        (!shape.is_null()).then_some(shape)
    }
}

impl fmt::Debug for ShapeOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let is_done = self
            .0
            .as_ref()
            .is_ok_and(|operation| ffi::ShapeOperation_is_done(operation));
        f.debug_struct("ShapeOperation")
            .field("is_done", &is_done)
            .finish()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
// Not `Sync`: the `&self` history queries mutate the OCCT algorithm's result lists.
unsafe impl Send for ShapeOperation {}

/// A copy of a shape, whose history modifies each subshape into its copy.
#[derive(Debug)]
pub struct ShapeCopy(ShapeOperation);

impl ShapeCopy {
    /// # Errors
    /// Returns [`OperationError`] when the copy failed.
    pub fn shape(&self) -> Result<Shape, OperationError> {
        self.0.shape()
    }

    /// The copy of `sub`, oriented like it. `None` when `sub` is no subshape of the copied shape.
    #[must_use]
    pub fn image(&self, sub: &Shape) -> Option<Shape> {
        let operation = self.0 .0.as_ref().ok()?;
        let image = Shape(logged(ffi::ShapeOperation_copied(operation, &sub.0))?);
        (!image.is_null()).then_some(image)
    }
}

impl ShapeHistory for ShapeCopy {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        self.image(sub).into_iter().collect()
    }

    fn generated(&self, _sub: &Shape) -> Vec<Shape> {
        Vec::new()
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        self.image(sub).is_none()
    }
}

/// A solid with some of its faces removed, with its [`ShapeHistory`].
#[derive(Debug)]
pub struct FaceRemoval(ShapeOperation);

impl FaceRemoval {
    /// The solid without the faces the kernel could remove, which leaves the [`Self::kept`] ones in it.
    ///
    /// # Errors
    /// Returns [`OperationError`] when the kernel could not run the removal.
    pub fn shape(&self) -> Result<Shape, OperationError> {
        self.0.shape()
    }

    /// The faces the kernel could not remove, since the faces around them do not close the gap.
    #[must_use]
    pub fn kept(&self) -> Vec<Shape> {
        let Ok(operation) = &self.0 .0 else {
            return Vec::new();
        };
        listed(ffi::ShapeOperation_unremoved_faces(operation))
    }
}

impl ShapeHistory for FaceRemoval {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        self.0.modified(sub)
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        self.0.generated(sub)
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        self.0.is_deleted(sub)
    }
}

/// A shape with same-domain faces and edges merged, with its [`ShapeHistory`], or why the
/// merge failed.
pub struct SameDomainUnion(Result<cxx::UniquePtr<ffi::SameDomainUnion>, KernelError>);

impl SameDomainUnion {
    /// # Errors
    /// Returns [`OperationError`] when the merge failed.
    pub fn shape(&self) -> Result<Shape, OperationError> {
        let unified = self.0.as_ref().map_err(Clone::clone)?;
        Ok(Shape(ffi::SameDomainUnion_shape(unified)))
    }

    /// Whether the kernel's checks pass the shape and refuse the merged one. They refuse some merged
    /// shapes that are fine, and also `true` when they cannot run.
    #[must_use]
    pub fn is_refused(&self, volumes: &FaceVolumes) -> bool {
        self.0.as_ref().is_ok_and(|unified| {
            let mut volumes = volumes.0.borrow_mut();
            logged(ffi::SameDomainUnion_is_refused(unified, volumes.pin_mut())).unwrap_or(true)
        })
    }

    /// Takes back the tolerances and curves the merged faces need of the edges and vertices they share
    /// with the shape. The merged shape is only sound again after [`Self::redo`].
    pub fn undo(&self) {
        self.put(false);
    }

    /// Gives the shared edges and vertices again what [`Self::undo`] took back.
    pub fn redo(&self) {
        self.put(true);
    }

    fn put(&self, merged: bool) {
        if let Ok(unified) = &self.0 {
            logged(ffi::SameDomainUnion_put(unified, merged));
        }
    }
}

impl ShapeHistory for SameDomainUnion {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        self.0.as_ref().map_or_else(
            |_| Vec::new(),
            |unified| listed(ffi::SameDomainUnion_modified(unified, &sub.0)),
        )
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        self.0.as_ref().map_or_else(
            |_| Vec::new(),
            |unified| listed(ffi::SameDomainUnion_generated(unified, &sub.0)),
        )
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        self.0.as_ref().is_ok_and(|unified| {
            logged(ffi::SameDomainUnion_is_deleted(unified, &sub.0)).unwrap_or(false)
        })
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

/// Volumes of shapes that share faces, each face measured once. A volume is summed anew from the
/// shares of its faces, so its rounding doesn't grow with the shapes measured before.
pub struct FaceVolumes(RefCell<cxx::UniquePtr<ffi::FaceVolumes>>);

impl FaceVolumes {
    /// The volume [`Shape::measures`] gives, or [`Shape::volume`] when a face can't be measured alone.
    #[must_use]
    pub fn volume(&self, shape: &Shape) -> f64 {
        let mut volumes = self.0.borrow_mut();
        logged(ffi::FaceVolumes_volume(volumes.pin_mut(), &shape.0)).unwrap_or(0.0)
    }
}

impl Default for FaceVolumes {
    fn default() -> Self {
        Self(RefCell::new(ffi::FaceVolumes_create()))
    }
}

impl fmt::Debug for FaceVolumes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FaceVolumes").finish_non_exhaustive()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for FaceVolumes {}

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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Failed to build fillet: {0}")]
pub struct FilletError(#[from] KernelError);

impl FilletBuilder {
    /// # Errors
    /// Returns [`FilletError`] when the edge does not bound the shape.
    pub fn add(&mut self, radius: f64, edge: &Edge) -> Result<(), FilletError> {
        ffi::FilletBuilder_add_edge(self.0.pin_mut(), radius, &edge.0)
            .map_err(KernelError::from)?;
        Ok(())
    }

    /// Adds `edge` with the edges tangent to it as one contour whose radius goes smoothly from `first` at its first vertex to `last` at its last one.
    ///
    /// # Errors
    /// Returns [`FilletError`] when the edge does not bound the shape or its contour is closed, so it has no ends.
    pub fn add_changing(&mut self, first: f64, last: f64, edge: &Edge) -> Result<(), FilletError> {
        ffi::FilletBuilder_add_changing(self.0.pin_mut(), first, last, &edge.0)
            .map_err(KernelError::from)?;
        Ok(())
    }

    /// # Errors
    /// Returns [`FilletError`] when OCCT cannot build the fillet, usually because the radius is too large for the geometry.
    pub fn build(&mut self) -> Result<Shape, FilletError> {
        Ok(Shape(
            ffi::FilletBuilder_build(self.0.pin_mut()).map_err(KernelError::from)?,
        ))
    }

    /// The vertices where the last build could not end a fillet.
    #[must_use]
    pub fn faulty_vertices(&self) -> Vec<Shape> {
        listed(ffi::FilletBuilder_faulty_vertices(&self.0))
    }

    /// The edges of each contour: every picked edge with the edges tangent to it the kernel adds.
    #[must_use]
    pub fn contours(&self) -> Vec<Vec<Shape>> {
        (1..=logged(ffi::FilletBuilder_contour_count(&self.0)).unwrap_or(0))
            .map(|ic| listed(ffi::FilletBuilder_contour(&self.0, ic)))
            .collect()
    }

    /// The first and last vertex of each contour in the order of [`Self::contours`], `None` for a closed one.
    #[must_use]
    pub fn contour_ends(&self) -> Vec<Option<[Shape; 2]>> {
        (1..=logged(ffi::FilletBuilder_contour_count(&self.0)).unwrap_or(0))
            .map(|ic| {
                listed(ffi::FilletBuilder_contour_ends(&self.0, ic))
                    .try_into()
                    .ok()
            })
            .collect()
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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Failed to build chamfer: {0}")]
pub struct ChamferError(#[from] KernelError);

impl ChamferBuilder {
    /// # Errors
    /// Returns [`ChamferError`] when the edge does not bound the shape.
    pub fn add(&mut self, distance: f64, edge: &Edge) -> Result<(), ChamferError> {
        ffi::ChamferBuilder_add_edge(self.0.pin_mut(), distance, &edge.0)
            .map_err(KernelError::from)?;
        Ok(())
    }

    /// Adds `edge` with the edges tangent to it, cut back by `on_face` along `face`, one of the two faces beside `edge`,
    /// and by `other` along the other one. The distances keep their side along the tangent edges.
    ///
    /// # Errors
    /// Returns [`ChamferError`] when the edge does not bound the shape.
    pub fn add_two_distances(
        &mut self,
        on_face: f64,
        other: f64,
        edge: &Edge,
        face: &Face,
    ) -> Result<(), ChamferError> {
        ffi::ChamferBuilder_add_two_distances(self.0.pin_mut(), on_face, other, &edge.0, &face.0)
            .map_err(KernelError::from)?;
        Ok(())
    }

    /// Adds `edge` with the edges tangent to it, cut back by `on_face` along `face`, one of the two faces beside `edge`,
    /// and from there at `angle` radians to that face.
    ///
    /// # Errors
    /// Returns [`ChamferError`] when the edge does not bound the shape.
    pub fn add_angle(
        &mut self,
        on_face: f64,
        angle: f64,
        edge: &Edge,
        face: &Face,
    ) -> Result<(), ChamferError> {
        ffi::ChamferBuilder_add_angle(self.0.pin_mut(), on_face, angle, &edge.0, &face.0)
            .map_err(KernelError::from)?;
        Ok(())
    }

    /// # Errors
    /// Returns [`ChamferError`] when OCCT cannot build the chamfer.
    pub fn build(&mut self) -> Result<Shape, ChamferError> {
        Ok(Shape(
            ffi::ChamferBuilder_build(self.0.pin_mut()).map_err(KernelError::from)?,
        ))
    }

    /// The edges of each contour: every picked edge with the edges tangent to it the kernel adds.
    #[must_use]
    pub fn contours(&self) -> Vec<Vec<Shape>> {
        (1..=logged(ffi::ChamferBuilder_contour_count(&self.0)).unwrap_or(0))
            .map(|ic| listed(ffi::ChamferBuilder_contour(&self.0, ic)))
            .collect()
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
        listed(ffi::ChamferBuilder_modified(&self.0, &sub.0))
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        listed(ffi::ChamferBuilder_generated(&self.0, &sub.0))
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        logged(ffi::ChamferBuilder_is_deleted(&self.0, &sub.0)).unwrap_or(false)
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

    /// Intersects every offset face with every other, not only with its neighbors.
    pub fn intersect_all(&mut self, intersect_all: bool) -> &mut Self {
        ffi::ShellBuilder_set_intersect_all(self.0.pin_mut(), intersect_all);
        self
    }

    /// Joins offset faces where they part by extending them to a sharp edge instead of by an arc.
    pub fn sharp_joins(&mut self, sharp_joins: bool) -> &mut Self {
        ffi::ShellBuilder_set_sharp_joins(self.0.pin_mut(), sharp_joins);
        self
    }

    /// The order in which the kernel crosses the offset faces, 0 that of the solid, 1 its reverse and any other number a
    /// shuffled one. Each gives the same result every time, but on some solids the kernel finds the walls in one and not
    /// in another.
    pub fn order(&mut self, order: u32) -> &mut Self {
        ffi::ShellBuilder_set_order(self.0.pin_mut(), order);
        self
    }

    /// How many addresses in memory the kernel's copy of the solid may be tried at, so a test can reach the end of
    /// them. Without enough the order is no longer the same every time.
    #[doc(hidden)]
    pub fn most_probes(&mut self, most_probes: usize) -> &mut Self {
        ffi::ShellBuilder_set_most_probes(self.0.pin_mut(), most_probes);
        self
    }

    /// # Errors
    /// Returns [`ShellError`] when OCCT cannot hollow the solid.
    pub fn build(&mut self) -> Result<Shape, ShellError> {
        Ok(Shape(
            ffi::ShellBuilder_build(self.0.pin_mut()).map_err(KernelError::from)?,
        ))
    }

    /// The faces of the built shell that are none of the solid, its inner walls and rims.
    #[must_use]
    pub fn made_faces(&self) -> Vec<Shape> {
        listed(ffi::ShellBuilder_made_faces(&self.0))
    }
}

/// Error returned when OCCT cannot hollow a solid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Failed to shell the solid: {0}")]
pub struct ShellError(#[from] KernelError);

impl ShapeHistory for ShellBuilder {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        listed(ffi::ShellBuilder_modified(&self.0, &sub.0))
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        listed(ffi::ShellBuilder_generated(&self.0, &sub.0))
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        logged(ffi::ShellBuilder_is_deleted(&self.0, &sub.0)).unwrap_or(false)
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

/// Error returned when the kernel can't build an edge from these points or values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("The kernel can't build this edge: {0}")]
pub struct EdgeError(#[from] KernelError);

impl From<geom::CurveError> for EdgeError {
    fn from(error: geom::CurveError) -> Self {
        Self(error.0)
    }
}

impl Edge {
    /// # Errors
    /// Returns [`EdgeError`] when the points lie on one line or coincide.
    pub fn arc_of_circle(
        p1: &geom::Point,
        p2: &geom::Point,
        p3: &geom::Point,
    ) -> Result<Self, EdgeError> {
        Self::try_from(geom::TrimmedCurve::arc_of_circle(p1, p2, p3)?)
    }

    /// # Errors
    /// Returns [`EdgeError`] when the radius is not positive.
    pub fn circle(
        center: &geom::Point,
        normal: &geom::Direction,
        radius: f64,
    ) -> Result<Self, EdgeError> {
        Ok(Self(
            ffi::Edge_circle(&center.0, &normal.0, radius).map_err(KernelError::from)?,
        ))
    }

    /// A full circle counterclockwise around `normal` whose edge starts and ends at `start`,
    /// `None` when `start` lies on the axis.
    #[must_use]
    pub fn circle_from(
        center: &geom::Point,
        normal: &geom::Direction,
        start: &geom::Point,
    ) -> Option<Self> {
        let edge = logged(ffi::Edge_circle_from(&center.0, &normal.0, &start.0))?;
        (!edge.is_null()).then(|| Self(edge))
    }

    /// One edge along cubic Bezier `pieces` joined end to end, each its four control points and how much of the edge's parameter it takes.
    ///
    /// The edge is as smooth as the pieces run on into each other over that parameter.
    ///
    /// # Errors
    /// Returns [`EdgeError`] when there are no pieces, a piece takes no parameter or the edge has no length.
    pub fn spline(pieces: &[([geom::Point; 4], f64)]) -> Result<Self, EdgeError> {
        let first = pieces.iter().take(1).map(|(control, _)| &control[0]);
        let controls: Vec<f64> = first
            .chain(pieces.iter().flat_map(|(control, _)| &control[1..]))
            .flat_map(|p| [p.x(), p.y(), p.z()])
            .collect();
        let spans: Vec<f64> = pieces.iter().map(|(_, span)| *span).collect();
        Ok(Self(
            ffi::Edge_from_cubics(&controls, &spans).map_err(KernelError::from)?,
        ))
    }

    /// An arc counterclockwise around `normal` from `start` to `end`, `None` when `start` lies on the axis or
    /// `end` isn't on the circle. The whole circle when both are the same point.
    ///
    /// Extruded along `normal` it always makes a cylinder. The axis of [`Self::arc_of_circle`] is read from its
    /// points, so a small arc far from the origin can make an extrusion surface instead.
    #[must_use]
    pub fn arc_around(
        center: &geom::Point,
        normal: &geom::Direction,
        start: &geom::Point,
        end: &geom::Point,
    ) -> Option<Self> {
        let edge = logged(ffi::Edge_arc_around(&center.0, &normal.0, &start.0, &end.0))?;
        (!edge.is_null()).then(|| Self(edge))
    }

    /// The part of an ellipse between two angles, whose axes end at `first` and `second` at a right angle, either the longer.
    ///
    /// The angles are those of the circle it is squeezed from, 0 at `first` and a quarter turn at `second`. A full turn makes one closed edge.
    ///
    /// # Errors
    /// Returns [`EdgeError`] when an axis has no length or the second angle does not lie past the first.
    pub fn ellipse(
        center: &geom::Point,
        first: &geom::Point,
        second: &geom::Point,
        [from, to]: [f64; 2],
    ) -> Result<Self, EdgeError> {
        let places: Vec<f64> = [center, first, second]
            .iter()
            .flat_map(|p| [p.x(), p.y(), p.z()])
            .collect();
        Ok(Self(
            ffi::Edge_from_ellipse(&places, from, to).map_err(KernelError::from)?,
        ))
    }

    /// The center of the circle or ellipse the edge lies on and the ends of two axes at a right angle, `None` for another curve.
    #[must_use]
    pub fn ellipse_axes(&self) -> Option<[geom::Point; 3]> {
        let places = logged(ffi::Edge_ellipse_axes(&self.0))?;
        let [a, b, c] = places.as_chunks::<3>().0 else {
            return None;
        };
        Some([a, b, c].map(|&[x, y, z]| geom::Point::new(x, y, z)))
    }

    /// # Errors
    /// Returns [`EdgeError`] when the points coincide.
    pub fn line(p1: &geom::Point, p2: &geom::Point) -> Result<Self, EdgeError> {
        Self::try_from(geom::TrimmedCurve::line(p1, p2)?)
    }

    /// # Errors
    /// Returns [`EdgeError`] when the kernel can't put the curve on the surface.
    pub fn new_with_surface(
        curve: &geom::Curve2D,
        surface: &geom::Surface,
    ) -> Result<Self, EdgeError> {
        Ok(Self(
            ffi::Edge_from_2d_curve(&curve.0, &surface.0).map_err(KernelError::from)?,
        ))
    }

    /// The center of mass, `None` when the kernel can't compute it (a degenerate edge).
    #[must_use]
    pub fn centroid(&self) -> Option<geom::Point> {
        let point = logged(ffi::Edge_centroid(&self.0))?;
        (!point.is_null()).then(|| geom::Point(point))
    }

    /// The kernel's own sum, `None` when it can't compute it.
    ///
    /// It takes too few points along a flat ellipse or a sharp bend, a whole ellipse of 50 by 10 mm
    /// comes out 1% too long. Saved names hold it, so it stays as it is.
    /// [`Self::settled_length`] is the true one.
    #[must_use]
    pub fn length(&self) -> Option<f64> {
        let mut length = 0.0;
        logged(ffi::Edge_length(&self.0, &mut length))?;
        Some(length)
    }

    /// The length to show, summed in ever shorter stretches until it settles. `None` when the
    /// kernel can't compute it.
    #[must_use]
    pub fn settled_length(&self) -> Option<f64> {
        logged(ffi::Edge_settled_length(&self.0))
    }

    /// How far in mm this edge or a corner at its end may lie beside the faces it belongs to,
    /// `None` when the kernel can't tell.
    #[must_use]
    pub fn looseness(&self) -> Option<f64> {
        logged(ffi::Edge_looseness(&self.0))
    }

    /// [`Self::centroid`] and [`Self::length`] from one integration.
    #[must_use]
    pub fn centroid_and_length(&self) -> Option<([f64; 3], f64)> {
        let mut out = [0.0; 4];
        logged(ffi::Edge_centroid_and_length(&self.0, &mut out))?;
        Some(([out[0], out[1], out[2]], out[3]))
    }

    #[must_use]
    pub fn is_line(&self) -> bool {
        logged(ffi::Edge_is_line(&self.0)).unwrap_or(false)
    }

    /// The circle's center and normal, `None` when the edge is not a circle or arc.
    #[must_use]
    pub fn circle_axis(&self) -> Option<geom::Axis> {
        let axis = logged(ffi::Edge_circle_axis(&self.0))?;
        (!axis.is_null()).then(|| geom::Axis(axis))
    }

    /// The radius of a circle or arc, `None` for other curves.
    #[must_use]
    pub fn circle_radius(&self) -> Option<f64> {
        let mut radius = 0.0;
        logged(ffi::Edge_circle_radius(&self.0, &mut radius))?.then_some(radius)
    }

    /// The kind of curve the edge lies on, `None` when the kernel can't tell.
    #[must_use]
    pub fn curve_type(&self) -> Option<CurveType> {
        let mut out = [0.0; 4];
        let direction = |o: &[f64; 4]| [o[0], o[1], o[2]];
        match logged(ffi::Edge_curve_type(&self.0, &mut out))? {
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
        logged(ffi::Edge_sample(&self.0, &mut out))?.then(|| {
            out.as_chunks::<3>()
                .0
                .iter()
                .map(|&[x, y, z]| geom::Point::new(x, y, z))
                .collect()
        })
    }

    /// Chord endpoints in parameter order, empty for an edge other than a spline or Bezier and for one
    /// that can't be split at its knots.
    /// The control polygon of each piece lies within `gap` of its chord.
    ///
    /// # Errors
    /// Returns [`EdgeError`] if the bound cannot be met within 8192 chords.
    pub fn spline_chords(&self, gap: f64) -> Result<Vec<[f64; 3]>, EdgeError> {
        let points = ffi::Edge_spline_chords(&self.0, gap).map_err(KernelError::from)?;
        Ok(points.as_chunks::<3>().0.to_vec())
    }

    /// Cubic Bezier pieces within `gap` of the edge, joined end to end from its curve's first parameter to its last, as [`Edge::spline`] takes them.
    ///
    /// A curve of cubic pieces comes back as it is. Empty when the edge has no curve of finite length.
    #[must_use]
    pub fn cubics(&self, gap: f64) -> Vec<([geom::Point; 4], f64)> {
        logged(ffi::Edge_cubics(&self.0, gap))
            .unwrap_or_default()
            .as_chunks::<13>()
            .0
            .iter()
            .map(|piece| {
                let point = |i: usize| geom::Point::new(piece[i], piece[i + 1], piece[i + 2]);
                ([point(0), point(3), point(6), point(9)], piece[12])
            })
            .collect()
    }

    /// `None` when the edge has no vertex at an end, like an unbounded edge.
    #[must_use]
    pub fn endpoints(&self) -> Option<(Vertex, Vertex)> {
        Some((
            Vertex(logged(ffi::Edge_first_vertex(&self.0))?),
            Vertex(logged(ffi::Edge_last_vertex(&self.0))?),
        ))
    }

    /// Start and end the way this edge is oriented, `None` when it has no vertex at an end. An
    /// edge out of [`Face::edges`] runs as [`Face::edge_ends`] says, without searching the face.
    #[must_use]
    pub fn ends(&self) -> Option<([f64; 3], [f64; 3])> {
        let mut out = [0.0; 6];
        logged(ffi::Edge_ends(&self.0, &mut out))?
            .then(|| ([out[0], out[1], out[2]], [out[3], out[4], out[5]]))
    }

    /// The first and the last end of the edge's curve, `None` when it has no vertex or no
    /// direction there.
    #[must_use]
    pub fn curve_ends(&self) -> Option<[EdgeEnd; 2]> {
        let mut out = [0.0; 14];
        logged(ffi::Edge_curve_ends(&self.0, &mut out))?.then(|| {
            [0, 7].map(|i| EdgeEnd {
                point: [out[i], out[i + 1], out[i + 2]],
                direction: [out[i + 3], out[i + 4], out[i + 5]],
                tolerance: out[i + 6],
            })
        })
    }

    /// The stretch of the edge between two lengths from its curve's first end, `None` where the
    /// curve has none. On a full circle a stretch may run past either end.
    #[must_use]
    pub fn part(&self, from: f64, to: f64) -> Option<Self> {
        let edge = logged(ffi::Edge_part(&self.0, from, to))?;
        (!edge.is_null()).then(|| Self(edge))
    }

    /// The lengths from the curve's first end at which it crosses the plane through `origin`,
    /// shortest first.
    #[must_use]
    pub fn crossings(&self, origin: &geom::Point, normal: &geom::Direction) -> Vec<f64> {
        logged(ffi::Edge_crossings(&self.0, &origin.0, &normal.0)).unwrap_or_default()
    }
}

/// Where an edge's curve starts or ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeEnd {
    pub point: [f64; 3],
    /// Unit direction the curve runs in there, from its first end to its last.
    pub direction: [f64; 3],
    /// How far the kernel lets the curve's end lie from `point`.
    pub tolerance: f64,
}

impl Clone for Edge {
    fn clone(&self) -> Self {
        Self(ffi::Edge_clone(&self.0))
    }
}

impl TryFrom<geom::TrimmedCurve> for Edge {
    type Error = EdgeError;

    fn try_from(curve: geom::TrimmedCurve) -> Result<Self, EdgeError> {
        Ok(Self(
            ffi::Edge_from_curve(&curve.0).map_err(KernelError::from)?,
        ))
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

/// Where a cylindrical face lies along its axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CylinderSpan {
    /// The axis point at the start of the face's extent, in the surface's direction.
    pub start: [f64; 3],
    /// The axis point at the end of the face's extent.
    pub end: [f64; 3],
    /// Whether the material lies inside the cylinder, like a pin and unlike a hole.
    pub boss: bool,
}

/// The center of a spherical face and the axes of its surface, which move and turn with it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SphereAxes {
    pub center: [f64; 3],
    /// The axis through the sphere's poles, of unit length.
    pub z: [f64; 3],
    /// Across `z`, of unit length.
    pub x: [f64; 3],
    /// Whether the material lies inside the sphere, like a ball and unlike a socket.
    pub boss: bool,
}

pub struct Face(pub(crate) cxx::UniquePtr<ffi::Face>);

impl Face {
    /// # Errors
    /// Returns [`OperationError`] when the kernel can't sweep the face along `vec`.
    pub fn extrude(&self, vec: &geom::Vector) -> Result<Shape, OperationError> {
        Ok(Shape(
            ffi::Face_extrude(&self.0, &vec.0).map_err(KernelError::from)?,
        ))
    }

    #[must_use]
    pub fn edges(&self) -> EdgeIterator {
        EdgeIterator(ffi::EdgeIterator_create_from_face(&self.0))
    }

    #[must_use]
    pub fn surface(&self) -> geom::Surface {
        geom::Surface(ffi::Face_surface(&self.0))
    }

    /// How many triangles its triangulation has, 0 without one.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        ffi::Face_triangle_count(&self.0)
    }

    /// The center of mass, `None` when the kernel can't compute it (a degenerate face).
    #[must_use]
    pub fn centroid(&self) -> Option<geom::Point> {
        let point = logged(ffi::Face_centroid(&self.0))?;
        (!point.is_null()).then(|| geom::Point(point))
    }

    /// `None` when the kernel can't compute it.
    #[must_use]
    pub fn area(&self) -> Option<f64> {
        let mut area = 0.0;
        logged(ffi::Face_area(&self.0, &mut area))?;
        Some(area)
    }

    /// [`Self::centroid`] and [`Self::area`] from one integration.
    #[must_use]
    pub fn centroid_and_area(&self) -> Option<([f64; 3], f64)> {
        let mut out = [0.0; 4];
        logged(ffi::Face_centroid_and_area(&self.0, &mut out))?;
        Some(([out[0], out[1], out[2]], out[3]))
    }

    #[must_use]
    pub fn extrude_op(&self, vec: &geom::Vector) -> ShapeOperation {
        ShapeOperation::from(ffi::Face_extrude_op(&self.0, &vec.0))
    }

    /// This flat face, which has no holes, with its outline moved by `distance` in its plane,
    /// outward or for a negative distance inward, as a compound of the faces it leaves. They
    /// look the way this face does, and each moved edge is generated from its edge. Corners
    /// stay sharp. An outline moved in past its middle may come out wrong, so check that it
    /// lies `distance` away.
    #[must_use]
    pub fn offset_outline_op(&self, distance: f64) -> ShapeOperation {
        ShapeOperation::from(ffi::Face_offset_outline_op(&self.0, distance))
    }

    /// Revolution of this face around `axis` by `angle` radians, with history.
    #[must_use]
    pub fn revolve_op(&self, axis: &geom::Axis, angle: f64) -> ShapeOperation {
        ShapeOperation::from(ffi::Face_revolve_op(&self.0, &axis.0, angle))
    }

    /// Sweep of this face along `spine`, with history.
    #[must_use]
    pub fn pipe_op(&self, spine: &Wire) -> ShapeOperation {
        ShapeOperation::from(ffi::Face_pipe_op(&self.0, &spine.0))
    }

    /// Planar face from one outer loop wire and its hole wires, each hole in either direction.
    /// It rewrites the flags and tolerances of the wires' edges, so wires of a shared shape
    /// need a deep copy first.
    ///
    /// # Errors
    /// Returns [`FromWiresError`] when the loops do not bound a valid planar face.
    pub fn from_wires(outer: &Wire, holes: &[&Wire]) -> Result<Self, FromWiresError> {
        let mut list = ffi::ShapeList_new();
        for hole in holes {
            ffi::ShapeList_push_wire(list.pin_mut(), &hole.0);
        }
        Ok(Self(
            ffi::Face_from_wires(&outer.0, &list).map_err(KernelError::from)?,
        ))
    }

    /// True when the point lies inside or on the boundary of the face.
    #[must_use]
    pub fn contains_point(&self, point: &geom::Point) -> bool {
        logged(ffi::Face_contains_point(&self.0, &point.0)).unwrap_or(false)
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
        logged(ffi::Face_cylinder_radius(&self.0, &mut radius))?.then_some(radius)
    }

    /// The axis of a cylindrical or conical face through the middle of the face's extent along it, `None` for other surfaces.
    #[must_use]
    pub fn revolution_axis(&self) -> Option<geom::Axis> {
        let axis = logged(ffi::Face_revolution_axis(&self.0))?;
        (!axis.is_null()).then(|| geom::Axis(axis))
    }

    /// The axis points at both ends of a cylindrical face's extent along the axis, `None` for
    /// other surfaces or when the kernel can't tell.
    #[must_use]
    pub fn cylinder_span(&self) -> Option<CylinderSpan> {
        let mut out = [0.0; 7];
        logged(ffi::Face_cylinder_span(&self.0, &mut out))?.then(|| CylinderSpan {
            start: [out[0], out[1], out[2]],
            end: [out[3], out[4], out[5]],
            boss: out[6] > 0.5,
        })
    }

    /// The surface of this face as far as it can pass through `around`, facing the same way: a
    /// plane or cylinder past it, a cone up to its apex and a full sphere or torus. A face on
    /// another surface keeps its own bounds. `None` for an empty `around` or when the kernel fails.
    #[must_use]
    pub fn whole_surface(&self, around: &Shape) -> Option<Self> {
        let face = logged(ffi::Face_whole_surface(&self.0, &around.0))?;
        (!face.is_null()).then(|| Self(face))
    }

    /// The center and own axes of a spherical face, `None` for other surfaces or when the kernel
    /// can't tell.
    #[must_use]
    pub fn sphere_axes(&self) -> Option<SphereAxes> {
        let mut out = [0.0; 10];
        logged(ffi::Face_sphere_axes(&self.0, &mut out))?.then(|| SphereAxes {
            center: [out[0], out[1], out[2]],
            z: [out[3], out[4], out[5]],
            x: [out[6], out[7], out[8]],
            boss: out[9] > 0.5,
        })
    }

    /// The loop bounding the face from outside, `None` for a face without wires.
    #[must_use]
    pub fn outer_wire(&self) -> Option<Wire> {
        let wire = logged(ffi::Face_outer_wire(&self.0))?;
        (!wire.is_null()).then(|| Wire(wire))
    }

    /// The centroid of the area inside the outer loop, so holes never move it, read from the
    /// face's own surface and pcurves without writing into the face, its wires or its edges.
    /// `None` for a face without wires or an outer loop without edges.
    #[must_use]
    pub fn outer_centroid(&self) -> Option<geom::Point> {
        let point = logged(ffi::Face_outer_centroid(&self.0))?;
        (!point.is_null()).then(|| geom::Point(point))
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

    /// The radius of the tightest bend of the face around a center on its outer or inner side, `None` when it bends
    /// around none there. Measured at a grid of points and along the edges, so exact where the bend is even.
    #[must_use]
    pub fn tightest_radius(&self, outward: bool) -> Option<f64> {
        logged(ffi::Face_tightest_radius(&self.0, outward)).filter(|radius| *radius > 0.0)
    }

    /// The outward normal at the point of the face closest to `point`, `None` where it is undefined.
    #[must_use]
    pub fn normal_at(&self, point: &geom::Point) -> Option<geom::Direction> {
        let normal = logged(ffi::Face_normal_at(&self.0, &point.0))?;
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

    /// The direction the face's boundary runs along `edge` at its vertex `vertex`, `None` when
    /// the edge does not bound the face, `vertex` is not one of its ends or the kernel can't tell.
    #[must_use]
    pub fn edge_tangent(&self, edge: &Edge, vertex: &Vertex) -> Option<[f64; 3]> {
        let mut out = [0.0; 3];
        logged(ffi::Face_edge_tangent(
            &self.0, &edge.0, &vertex.0, &mut out,
        ))?
        .then_some(out)
    }

    /// Points on the curve of `edge` along its polyline on the face: `per` for each segment,
    /// starting with the segment's first point, then the last point. Empty when the face isn't
    /// triangulated or `edge` doesn't bound it.
    #[must_use]
    pub fn edge_curve_points(&self, edge: &Edge, per: usize) -> Vec<[f64; 3]> {
        logged(ffi::Face_edge_curve_points(&self.0, &edge.0, per))
            .map_or_default(|points| points.as_slice().as_chunks().0.to_vec())
    }

    /// Whether the face lies on both sides of `edge`, like a cylinder along its seam.
    #[must_use]
    pub fn is_seam(&self, edge: &Edge) -> bool {
        ffi::Face_is_seam(&self.0, &edge.0)
    }

    /// Whether the face lies on a B-spline or Bezier surface, `false` when the kernel can't tell.
    #[must_use]
    pub fn is_spline(&self) -> bool {
        logged(ffi::Face_is_spline(&self.0)).unwrap_or(false)
    }

    /// The kind of surface the face lies on, `None` when the kernel can't tell.
    #[must_use]
    pub fn surface_type(&self) -> Option<SurfaceType> {
        let mut out = [0.0; 5];
        let code = logged(ffi::Face_surface_type(&self.0, &mut out))?;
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

/// The kind of surface a face lies on. A plane's normal is its axis turned by
/// the face's orientation, out of the material on a right-handed plane, axes
/// have no meaningful sign.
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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Failed to build face from wires: {0}")]
pub struct FromWiresError(#[from] KernelError);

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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Failed to build wire: {0}")]
pub struct WireError(#[from] KernelError);

/// How the end of a [`Wire`] lies to a point.
#[derive(Debug, Clone)]
pub struct WireEnd {
    /// How far the wire runs on past the place nearest to the point, 0 where it ends there or stops
    /// short of it.
    pub past: f64,
    /// The point moved along the wire's direction, level with the end.
    pub level: geom::Point,
}

impl Wire {
    /// The end of the wire that is nearest to `point` along the wire. `None` when the kernel can't
    /// follow it.
    #[must_use]
    pub fn end_by(&self, point: &geom::Point) -> Option<WireEnd> {
        let mut out = [0.0; 4];
        logged(ffi::Wire_end_by(&self.0, &point.0, &mut out))?;
        let [past, x, y, z] = out;
        let level = geom::Point::new(x, y, z);
        Some(WireEnd { past, level })
    }

    /// # Errors
    /// Returns [`WireError`] when the edges do not connect into a single wire.
    pub fn new(edges: &[&dyn AddableToWire]) -> Result<Self, WireError> {
        let mut w = ffi::WireBuilder_new();
        for edge in edges {
            edge.add_to_wire(w.pin_mut())?;
        }
        Ok(Self(
            ffi::Wire_create(w.pin_mut()).map_err(KernelError::from)?,
        ))
    }

    /// # Errors
    /// Returns [`FromWiresError`] when the wire does not bound a valid planar face.
    pub fn face(&self) -> Result<Face, FromWiresError> {
        Face::from_wires(self, &[])
    }

    /// # Errors
    /// Returns [`WireError`] when the kernel can't compute the 3D curves of the edges.
    pub fn build_curves_3d(mut self) -> Result<Self, WireError> {
        ffi::Wire_build_curves_3d(self.0.pin_mut()).map_err(KernelError::from)?;
        Ok(self)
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
    fn transform(
        &self,
        transformation: &geom::Transformation,
    ) -> Result<Self, geom::TransformError> {
        Ok(Self(
            ffi::Wire_transform(&self.0, &transformation.0).map_err(KernelError::from)?,
        ))
    }
}

pub trait AddableToWire {
    /// # Errors
    /// Returns [`WireError`] when the kernel can't add this to the wire.
    fn add_to_wire(&self, maker: Pin<&mut ffi::WireBuilder>) -> Result<(), WireError>;
}

impl AddableToWire for Edge {
    fn add_to_wire(&self, mut maker: Pin<&mut ffi::WireBuilder>) -> Result<(), WireError> {
        ffi::WireBuilder_add_edge(maker.as_mut(), &self.0).map_err(KernelError::from)?;
        Ok(())
    }
}

impl AddableToWire for Wire {
    fn add_to_wire(&self, mut maker: Pin<&mut ffi::WireBuilder>) -> Result<(), WireError> {
        ffi::WireBuilder_add_wire(maker.as_mut(), &self.0).map_err(KernelError::from)?;
        Ok(())
    }
}

/// One section of a loft. A point is only allowed as the first or the last one.
#[derive(Clone, Copy)]
pub enum LoftSection<'a> {
    Wire(&'a Wire),
    Point(&'a Vertex),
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

    pub fn add_sections(&mut self, sections: &[LoftSection<'_>]) -> &mut Self {
        for section in sections {
            match section {
                LoftSection::Wire(wire) => ffi::Loft_add_wire(self.0.pin_mut(), &wire.0),
                LoftSection::Point(vertex) => ffi::Loft_add_vertex(self.0.pin_mut(), &vertex.0),
            }
        }
        self
    }

    pub fn ensure_wire_compatibility(&mut self, check: bool) -> &mut Self {
        ffi::Loft_ensure_wire_compatibility(self.0.pin_mut(), check);
        self
    }

    /// Joins the right corners also where the sections face 80 degrees or more apart. Without it
    /// the kernel may join the inside of one to the outside of another there.
    pub fn follow_turns(&mut self, follow: bool) -> &mut Self {
        ffi::Loft_follow_turns(self.0.pin_mut(), follow);
        self
    }

    /// # Errors
    /// Returns [`LoftError`] when OCCT cannot loft through the sections.
    pub fn build(&mut self) -> Result<Shape, LoftError> {
        Ok(Shape(
            ffi::Loft_build(self.0.pin_mut()).map_err(KernelError::from)?,
        ))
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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Failed to loft through the sections: {0}")]
pub struct LoftError(#[from] KernelError);

impl ShapeHistory for Loft {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        listed(ffi::Loft_modified(&self.0, &sub.0))
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        listed(ffi::Loft_generated(&self.0, &sub.0))
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        logged(ffi::Loft_is_deleted(&self.0, &sub.0)).unwrap_or(false)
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

    /// Adds `shape`, leaving a null one out.
    pub fn add(&mut self, shape: &Shape) -> &mut Self {
        if let Err(exception) = ffi::Compound_add_shape(self.0.pin_mut(), &shape.0) {
            log::warn!("A shape could not join a compound: {}", exception.what());
        }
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
