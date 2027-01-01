// This file contains cxx bridge definitions for OpenCASCADE bindings
#![allow(clippy::nursery)]
#![allow(clippy::pedantic)]
#![allow(unused_imports)]
#![allow(dead_code)]
#![allow(clippy::module_inception)]
#![allow(clippy::needless_lifetimes)]

use crate::shape::StopCheck;

#[cxx::bridge]
pub mod ffi {
    /// How [`Shape::grow_op`](crate::shape::Shape::grow_op) goes about a solid. The default suits most.
    #[namespace = "occara::shape"]
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct Growth {
        /// Cuts every new face with every other instead of only with its neighbors, so a slot that closes
        /// disappears. The kernel does that right for solids of flat faces only.
        pub cross_all: bool,
        /// Fills the round holes and inner roundings that close first. Fails when there are none.
        pub without_closing: bool,
        /// Grows round faces that span more than half a turn in two halves, joined again after.
        pub split_round: bool,
    }

    #[namespace = "occara::shape"]
    extern "Rust" {
        type StopCheck<'a>;
        unsafe fn stops<'a>(self: &StopCheck<'a>) -> bool;
    }

    // Opaque C++ types from geom namespace
    unsafe extern "C++" {
        include!("cxx_wrapper.hpp");

        #[namespace = "occara::geom"]
        type Point;
        #[namespace = "occara::geom"]
        type Point2D;
        #[namespace = "occara::geom"]
        type Vector;
        #[namespace = "occara::geom"]
        type Direction;
        #[namespace = "occara::geom"]
        type Direction2D;
        #[namespace = "occara::geom"]
        type Axis;
        #[namespace = "occara::geom"]
        type Axis2D;
        #[namespace = "occara::geom"]
        type PlaneAxis;
        #[namespace = "occara::geom"]
        type SpaceAxis;
        #[namespace = "occara::geom"]
        type TrimmedCurve;
        #[namespace = "occara::geom"]
        type TrimmedCurve2D;
        #[namespace = "occara::geom"]
        type Curve2D;
        #[namespace = "occara::geom"]
        type Ellipse2D;
        #[namespace = "occara::geom"]
        type Plane;
        #[namespace = "occara::geom"]
        type Surface;
        #[namespace = "occara::geom"]
        type Transformation;
        #[namespace = "occara::geom"]
        type CylindricalSurface;

        // Point functions
        #[namespace = "occara::geom"]
        fn Point_create(x: f64, y: f64, z: f64) -> UniquePtr<Point>;
        #[namespace = "occara::geom"]
        fn Point_clone(point: &Point) -> UniquePtr<Point>;
        #[namespace = "occara::geom"]
        fn Point_get_coordinates(point: &Point, x: &mut f64, y: &mut f64, z: &mut f64);
        #[namespace = "occara::geom"]
        fn Point_x(point: &Point) -> f64;
        #[namespace = "occara::geom"]
        fn Point_y(point: &Point) -> f64;
        #[namespace = "occara::geom"]
        fn Point_z(point: &Point) -> f64;

        // Point2D functions
        #[namespace = "occara::geom"]
        fn Point2D_create(x: f64, y: f64) -> UniquePtr<Point2D>;
        #[namespace = "occara::geom"]
        fn Point2D_clone(point2d: &Point2D) -> UniquePtr<Point2D>;
        #[namespace = "occara::geom"]
        fn Point2D_get_coordinates(point2d: &Point2D, x: &mut f64, y: &mut f64);
        #[namespace = "occara::geom"]
        fn Point2D_x(point2d: &Point2D) -> f64;
        #[namespace = "occara::geom"]
        fn Point2D_y(point2d: &Point2D) -> f64;

        // Vector functions
        #[namespace = "occara::geom"]
        fn Vector_create(x: f64, y: f64, z: f64) -> UniquePtr<Vector>;
        #[namespace = "occara::geom"]
        fn Vector_clone(vector: &Vector) -> UniquePtr<Vector>;

        // Direction functions
        #[namespace = "occara::geom"]
        fn Direction_create(x: f64, y: f64, z: f64) -> Result<UniquePtr<Direction>>;
        #[namespace = "occara::geom"]
        fn Direction_clone(direction: &Direction) -> UniquePtr<Direction>;
        #[namespace = "occara::geom"]
        fn Direction_get_components(direction: &Direction, x: &mut f64, y: &mut f64, z: &mut f64);

        // Direction2D functions
        #[namespace = "occara::geom"]
        fn Direction2D_create(x: f64, y: f64) -> Result<UniquePtr<Direction2D>>;
        #[namespace = "occara::geom"]
        fn Direction2D_clone(direction2d: &Direction2D) -> UniquePtr<Direction2D>;
        #[namespace = "occara::geom"]
        fn Direction2D_get_components(direction2d: &Direction2D, x: &mut f64, y: &mut f64);

        // Axis functions
        #[namespace = "occara::geom"]
        fn Axis_create(origin: &Point, direction: &Direction) -> UniquePtr<Axis>;
        #[namespace = "occara::geom"]
        fn Axis_clone(axis: &Axis) -> UniquePtr<Axis>;
        #[namespace = "occara::geom"]
        fn Axis_location(axis: &Axis) -> UniquePtr<Point>;
        #[namespace = "occara::geom"]
        fn Axis_direction(axis: &Axis) -> UniquePtr<Direction>;

        // Axis2D functions
        #[namespace = "occara::geom"]
        fn Axis2D_create(origin: &Point2D, direction: &Direction2D) -> UniquePtr<Axis2D>;
        #[namespace = "occara::geom"]
        fn Axis2D_clone(axis2d: &Axis2D) -> UniquePtr<Axis2D>;
        #[namespace = "occara::geom"]
        fn Axis2D_location(axis2d: &Axis2D) -> UniquePtr<Point2D>;
        #[namespace = "occara::geom"]
        fn Axis2D_direction(axis2d: &Axis2D) -> UniquePtr<Direction2D>;

        // PlaneAxis functions
        #[namespace = "occara::geom"]
        fn PlaneAxis_create(origin: &Point, direction: &Direction) -> UniquePtr<PlaneAxis>;
        #[namespace = "occara::geom"]
        fn PlaneAxis_create_with_x(
            origin: &Point,
            direction: &Direction,
            x: &Direction,
        ) -> Result<UniquePtr<PlaneAxis>>;
        #[namespace = "occara::geom"]
        fn PlaneAxis_clone(plane_axis: &PlaneAxis) -> UniquePtr<PlaneAxis>;
        #[namespace = "occara::geom"]
        fn PlaneAxis_location(plane_axis: &PlaneAxis) -> UniquePtr<Point>;
        #[namespace = "occara::geom"]
        fn PlaneAxis_direction(plane_axis: &PlaneAxis) -> UniquePtr<Direction>;

        // SpaceAxis functions
        #[namespace = "occara::geom"]
        fn SpaceAxis_create(origin: &Point, direction: &Direction) -> UniquePtr<SpaceAxis>;
        #[namespace = "occara::geom"]
        fn SpaceAxis_clone(space_axis: &SpaceAxis) -> UniquePtr<SpaceAxis>;
        #[namespace = "occara::geom"]
        fn SpaceAxis_location(space_axis: &SpaceAxis) -> UniquePtr<Point>;
        #[namespace = "occara::geom"]
        fn SpaceAxis_direction(space_axis: &SpaceAxis) -> UniquePtr<Direction>;

        // TrimmedCurve functions
        #[namespace = "occara::geom"]
        fn TrimmedCurve_arc_of_circle(
            p1: &Point,
            p2: &Point,
            p3: &Point,
        ) -> Result<UniquePtr<TrimmedCurve>>;
        #[namespace = "occara::geom"]
        fn TrimmedCurve_line(p1: &Point, p2: &Point) -> Result<UniquePtr<TrimmedCurve>>;
        #[namespace = "occara::geom"]
        fn TrimmedCurve_clone(curve: &TrimmedCurve) -> UniquePtr<TrimmedCurve>;

        // TrimmedCurve2D functions
        #[namespace = "occara::geom"]
        fn TrimmedCurve2D_line(p1: &Point2D, p2: &Point2D) -> Result<UniquePtr<TrimmedCurve2D>>;
        #[namespace = "occara::geom"]
        fn TrimmedCurve2D_clone(curve2d: &TrimmedCurve2D) -> UniquePtr<TrimmedCurve2D>;

        // Curve2D functions
        #[namespace = "occara::geom"]
        fn Curve2D_from_trimmed_curve2d(curve: &TrimmedCurve2D) -> UniquePtr<Curve2D>;
        #[namespace = "occara::geom"]
        fn Curve2D_clone(curve2d: &Curve2D) -> UniquePtr<Curve2D>;
        #[namespace = "occara::geom"]
        fn Curve2D_trim(curve2d: &Curve2D, u1: f64, u2: f64) -> Result<UniquePtr<TrimmedCurve2D>>;

        // Ellipse2D functions
        #[namespace = "occara::geom"]
        fn Ellipse2D_create(
            axis: &Axis2D,
            major_radius: f64,
            minor_radius: f64,
        ) -> Result<UniquePtr<Ellipse2D>>;
        #[namespace = "occara::geom"]
        fn Ellipse2D_clone(ellipse2d: &Ellipse2D) -> UniquePtr<Ellipse2D>;
        #[namespace = "occara::geom"]
        fn Ellipse2D_value(ellipse2d: &Ellipse2D, u: f64) -> UniquePtr<Point2D>;
        #[namespace = "occara::geom"]
        fn Ellipse2D_curve(ellipse2d: &Ellipse2D) -> UniquePtr<Curve2D>;

        // Plane functions
        #[namespace = "occara::geom"]
        fn Plane_clone(plane: &Plane) -> UniquePtr<Plane>;
        #[namespace = "occara::geom"]
        fn Plane_location(plane: &Plane) -> UniquePtr<Point>;
        #[namespace = "occara::geom"]
        fn Plane_axis(plane: &Plane) -> UniquePtr<Direction>;
        #[namespace = "occara::geom"]
        fn Plane_surface_normal(plane: &Plane) -> UniquePtr<Direction>;

        // Surface functions
        #[namespace = "occara::geom"]
        fn Surface_from_cylindrical_surface(surface: &CylindricalSurface) -> UniquePtr<Surface>;
        #[namespace = "occara::geom"]
        fn Surface_clone(surface: &Surface) -> UniquePtr<Surface>;
        #[namespace = "occara::geom"]
        fn Surface_is_plane(surface: &Surface) -> bool;
        #[namespace = "occara::geom"]
        fn Surface_as_plane(surface: &Surface) -> Result<UniquePtr<Plane>>;

        // Transformation functions
        #[namespace = "occara::geom"]
        fn Transformation_new() -> UniquePtr<Transformation>;
        #[namespace = "occara::geom"]
        fn Transformation_clone(transformation: &Transformation) -> UniquePtr<Transformation>;
        #[namespace = "occara::geom"]
        fn Transformation_mirror(transformation: Pin<&mut Transformation>, axis: &Axis);
        #[namespace = "occara::geom"]
        fn Transformation_mirror_plane(transformation: Pin<&mut Transformation>, plane: &PlaneAxis);
        #[namespace = "occara::geom"]
        fn Transformation_translate(transformation: Pin<&mut Transformation>, vector: &Vector);
        #[namespace = "occara::geom"]
        fn Transformation_rotate(transformation: Pin<&mut Transformation>, axis: &Axis, angle: f64);
        #[namespace = "occara::geom"]
        fn Transformation_scale(
            transformation: Pin<&mut Transformation>,
            center: &Point,
            factor: f64,
        );

        // CylindricalSurface functions
        #[namespace = "occara::geom"]
        fn CylindricalSurface_create(
            axis: &PlaneAxis,
            radius: f64,
        ) -> Result<UniquePtr<CylindricalSurface>>;
        #[namespace = "occara::geom"]
        fn CylindricalSurface_clone(
            cylindrical_surface: &CylindricalSurface,
        ) -> UniquePtr<CylindricalSurface>;
    }

    // Opaque C++ types from shape namespace
    // Note: cxx_wrapper.hpp already included above, no need to include shape.hpp again
    unsafe extern "C++" {

        #[namespace = "occara::shape"]
        type Vertex;
        #[namespace = "occara::shape"]
        type FilletBuilder;
        #[namespace = "occara::shape"]
        type ChamferBuilder;
        #[namespace = "occara::shape"]
        type ShellBuilder;
        #[namespace = "occara::shape"]
        type Shape;
        #[namespace = "occara::shape"]
        type Edge;
        #[namespace = "occara::shape"]
        type EdgeIterator;
        #[namespace = "occara::shape"]
        type Face;
        #[namespace = "occara::shape"]
        type FaceIterator;
        #[namespace = "occara::shape"]
        type VertexIterator;
        #[namespace = "occara::shape"]
        type Wire;
        #[namespace = "occara::shape"]
        type WireBuilder;
        #[namespace = "occara::shape"]
        type Loft;
        #[namespace = "occara::shape"]
        type Compound;
        #[namespace = "occara::shape"]
        type Mesh;
        #[namespace = "occara::shape"]
        type ShapeList;
        #[namespace = "occara::shape"]
        type StopSignal;
        #[namespace = "occara::shape"]
        type ShapeOperation;
        #[namespace = "occara::shape"]
        type Matches;
        #[namespace = "occara::shape"]
        type PipeShell;
        #[namespace = "occara::shape"]
        type FaceDraft;
        #[namespace = "occara::shape"]
        type ClosedLoft;
        #[namespace = "occara::shape"]
        type FlatSides;
        #[namespace = "occara::shape"]
        type TangentLoft;
        #[namespace = "occara::shape"]
        type SameDomainUnion;
        #[namespace = "occara::shape"]
        type FaceVolumes;
        #[namespace = "occara::shape"]
        type ShapeState;
        #[namespace = "occara::shape"]
        type MappedMesh;
        #[namespace = "occara::shape"]
        type HiddenLines;

        // Vertex functions
        #[namespace = "occara::shape"]
        fn Vertex_create(point: &Point) -> UniquePtr<Vertex>;
        #[namespace = "occara::shape"]
        fn Vertex_clone(vertex: &Vertex) -> UniquePtr<Vertex>;
        #[namespace = "occara::shape"]
        fn Vertex_point(vertex: &Vertex) -> Result<UniquePtr<Point>>;

        // FilletBuilder functions
        #[namespace = "occara::shape"]
        fn FilletBuilder_clone(fillet_builder: &FilletBuilder) -> UniquePtr<FilletBuilder>;
        #[namespace = "occara::shape"]
        fn FilletBuilder_add_edge(
            fillet_builder: Pin<&mut FilletBuilder>,
            radius: f64,
            edge: &Edge,
        ) -> Result<()>;
        #[namespace = "occara::shape"]
        fn FilletBuilder_add_changing(
            fillet_builder: Pin<&mut FilletBuilder>,
            first: f64,
            last: f64,
            edge: &Edge,
        ) -> Result<()>;
        #[namespace = "occara::shape"]
        fn FilletBuilder_build(fillet_builder: Pin<&mut FilletBuilder>)
            -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn FilletBuilder_modified(
            fillet_builder: &FilletBuilder,
            sub: &Shape,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn FilletBuilder_generated(
            fillet_builder: &FilletBuilder,
            sub: &Shape,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn FilletBuilder_is_deleted(fillet_builder: &FilletBuilder, sub: &Shape) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn FilletBuilder_faulty_vertices(
            fillet_builder: &FilletBuilder,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn FilletBuilder_contour_count(fillet_builder: &FilletBuilder) -> Result<i32>;
        #[namespace = "occara::shape"]
        fn FilletBuilder_contour(
            fillet_builder: &FilletBuilder,
            contour: i32,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn FilletBuilder_contour_ends(
            fillet_builder: &FilletBuilder,
            contour: i32,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn ChamferBuilder_contour_count(chamfer_builder: &ChamferBuilder) -> Result<i32>;
        #[namespace = "occara::shape"]
        fn ChamferBuilder_contour(
            chamfer_builder: &ChamferBuilder,
            contour: i32,
        ) -> Result<UniquePtr<ShapeList>>;

        // ShapeList functions
        #[namespace = "occara::shape"]
        fn ShapeList_new() -> UniquePtr<ShapeList>;
        #[namespace = "occara::shape"]
        fn ShapeList_push_wire(shape_list: Pin<&mut ShapeList>, wire: &Wire);
        #[namespace = "occara::shape"]
        fn ShapeList_push_shape(shape_list: Pin<&mut ShapeList>, shape: &Shape);
        #[namespace = "occara::shape"]
        fn ShapeList_shapes(shape_list: &ShapeList) -> &CxxVector<Shape>;

        // ShapeOperation functions
        #[namespace = "occara::shape"]
        fn Shape_copy_op(shape: &Shape) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn ShapeOperation_copied(
            operation: &ShapeOperation,
            sub: &Shape,
        ) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Shape_fuse_op(a: &Shape, b: &Shape) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_subtract_op(a: &Shape, b: &Shape) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_intersect_op(a: &Shape, b: &Shape) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_fuse_all_op(a: &Shape, tools: &ShapeList) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_subtract_all_op(a: &Shape, tools: &ShapeList)
            -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_fuse_all_intact_op(
            a: &Shape,
            tools: &ShapeList,
            fuzzy: f64,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_fuse_all_fuzzy_op(
            a: &Shape,
            tools: &ShapeList,
            fuzzy: f64,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_subtract_all_fuzzy_op(
            a: &Shape,
            tools: &ShapeList,
            fuzzy: f64,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_intersect_all_op(
            a: &Shape,
            tools: &ShapeList,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_intersect_all_fuzzy_op(
            a: &Shape,
            tools: &ShapeList,
            fuzzy: f64,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_split_op(a: &Shape, tools: &ShapeList) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_grow_op(
            solid: &Shape,
            distance: f64,
            how: &Growth,
            stop: &StopCheck,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_remove_faces_op(
            solid: &Shape,
            faces: &ShapeList,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn ShapeOperation_unremoved_faces(op: &ShapeOperation) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn Shape_offset_faces_op(
            solid: &Shape,
            faces: &ShapeList,
            distance: f64,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_offset_patch_op(
            solid: &Shape,
            faces: &ShapeList,
            distance: f64,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_offset_split_op(
            solid: &Shape,
            faces: &ShapeList,
            distance: f64,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn thicken_op(faces: &ShapeList, thickness: f64) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Face_offset_outline_op(face: &Face, distance: f64) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_ridges_op(
            solid: &Shape,
            edges: &ShapeList,
            down: &Vector,
            numbers: &[f64],
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_move_faces_op(
            solid: &Shape,
            faces: &ShapeList,
            axis: &Axis,
            amount: f64,
            turns: bool,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn edge_follows(
            edge: &Edge,
            moved: &Face,
            still: &Face,
            axis: &Axis,
            amount: f64,
            turns: bool,
        ) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn face_slides(face: &Face, axis: &Axis, amount: f64, turns: bool) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Face_extrude_op(face: &Face, vector: &Vector) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Face_revolve_op(
            face: &Face,
            axis: &Axis,
            angle: f64,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Face_pipe_op(face: &Face, spine: &Wire) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_transform_op(
            shape: &Shape,
            transformation: &Transformation,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Shape_moved_op(
            shape: &Shape,
            transformation: &Transformation,
        ) -> Result<UniquePtr<ShapeOperation>>;
        #[namespace = "occara::shape"]
        fn Face_pipe_shell(
            face: &Face,
            spine: &Wire,
            parallel: bool,
            twist: f64,
            taper: f64,
        ) -> Result<UniquePtr<PipeShell>>;
        #[namespace = "occara::shape"]
        fn Face_guided_pipe_shell(
            face: &Face,
            spine: &Wire,
            guide: &Wire,
            scale: bool,
            from_profile: bool,
        ) -> Result<UniquePtr<PipeShell>>;
        #[namespace = "occara::shape"]
        fn Face_coil(
            face: &Face,
            axis: &Axis,
            start: &Direction,
            radius: f64,
            pitch: f64,
            turns: f64,
        ) -> Result<UniquePtr<PipeShell>>;
        #[namespace = "occara::shape"]
        fn PipeShell_loft(sections: &ShapeList, spine: &Wire) -> Result<UniquePtr<PipeShell>>;
        #[namespace = "occara::shape"]
        fn ClosedLoft_through(sections: &ShapeList) -> Result<UniquePtr<ClosedLoft>>;
        #[namespace = "occara::shape"]
        fn ClosedLoft_shape(loft: &ClosedLoft) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn ClosedLoft_generated(loft: &ClosedLoft, sub: &Shape) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn FlatSides_of(solid: &Shape) -> Result<UniquePtr<FlatSides>>;
        #[namespace = "occara::shape"]
        fn FlatSides_shape(sides: &FlatSides) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn FlatSides_any(sides: &FlatSides) -> bool;
        #[namespace = "occara::shape"]
        fn FlatSides_modified(sides: &FlatSides, sub: &Shape) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn FlatSides_is_deleted(sides: &FlatSides, sub: &Shape) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn TangentLoft_through(
            sections: &ShapeList,
            body: &Shape,
            start_weight: f64,
            end_weight: f64,
            cuts: bool,
        ) -> Result<UniquePtr<TangentLoft>>;
        #[namespace = "occara::shape"]
        fn TangentLoft_problem(loft: &TangentLoft, end: bool) -> u8;
        #[namespace = "occara::shape"]
        fn TangentLoft_is_unclear(loft: &TangentLoft, end: bool) -> bool;
        #[namespace = "occara::shape"]
        fn TangentLoft_is_folded(loft: &TangentLoft) -> bool;
        #[namespace = "occara::shape"]
        fn TangentLoft_lighter_weight(loft: &TangentLoft, end: bool) -> f64;
        #[namespace = "occara::shape"]
        fn TangentLoft_shape(loft: &TangentLoft) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn TangentLoft_cap(loft: &TangentLoft, end: bool) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn TangentLoft_generated(loft: &TangentLoft, sub: &Shape) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn PipeShell_status(pipe: &PipeShell) -> u8;
        #[namespace = "occara::shape"]
        fn PipeShell_shape(pipe: &PipeShell) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn PipeShell_generated(pipe: &PipeShell, sub: &Shape) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn PipeShell_first_shape(pipe: &PipeShell) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn PipeShell_last_shape(pipe: &PipeShell) -> Result<UniquePtr<Shape>>;

        #[namespace = "occara::shape"]
        fn Matches_between(
            before: &Shape,
            after: &Shape,
            tolerance: f64,
        ) -> Result<UniquePtr<Matches>>;
        #[namespace = "occara::shape"]
        fn Matches_faces(matches: &Matches) -> &CxxVector<usize>;
        #[namespace = "occara::shape"]
        fn Matches_edges(matches: &Matches) -> &CxxVector<usize>;
        #[namespace = "occara::shape"]
        fn Matches_vertices(matches: &Matches) -> &CxxVector<usize>;
        #[namespace = "occara::shape"]
        fn FaceDraft_create(
            solid: &Shape,
            faces: &ShapeList,
            pull: &Direction,
            angle: f64,
            neutral: &Point,
        ) -> Result<UniquePtr<FaceDraft>>;
        #[namespace = "occara::shape"]
        fn FaceDraft_status(draft: &FaceDraft) -> u8;
        #[namespace = "occara::shape"]
        fn FaceDraft_stopped_on(draft: &FaceDraft) -> i32;
        #[namespace = "occara::shape"]
        fn FaceDraft_problem(draft: &FaceDraft) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn FaceDraft_shape(draft: &FaceDraft) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn FaceDraft_image(draft: &FaceDraft, sub: &Shape) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn ShapeOperation_generated_pipe(
            operation: &ShapeOperation,
            spine_sub: &Shape,
            profile_sub: &Shape,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn Shape_unify_same_domain(shape: &Shape) -> Result<UniquePtr<SameDomainUnion>>;
        #[namespace = "occara::shape"]
        fn SameDomainUnion_shape(unified: &SameDomainUnion) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn SameDomainUnion_is_refused(
            unified: &SameDomainUnion,
            volumes: Pin<&mut FaceVolumes>,
        ) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn FaceVolumes_create() -> UniquePtr<FaceVolumes>;
        #[namespace = "occara::shape"]
        fn FaceVolumes_volume(volumes: Pin<&mut FaceVolumes>, shape: &Shape) -> Result<f64>;
        #[namespace = "occara::shape"]
        fn SameDomainUnion_put(unified: &SameDomainUnion, merged: bool) -> Result<()>;
        #[namespace = "occara::shape"]
        fn SameDomainUnion_modified(
            unified: &SameDomainUnion,
            sub: &Shape,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn SameDomainUnion_generated(
            unified: &SameDomainUnion,
            sub: &Shape,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn SameDomainUnion_is_deleted(unified: &SameDomainUnion, sub: &Shape) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn ShapeOperation_shape(operation: &ShapeOperation) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn ShapeOperation_is_done(operation: &ShapeOperation) -> bool;
        #[namespace = "occara::shape"]
        fn ShapeOperation_modified(
            operation: &ShapeOperation,
            sub: &Shape,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn ShapeOperation_generated(
            operation: &ShapeOperation,
            sub: &Shape,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn ShapeOperation_is_deleted(operation: &ShapeOperation, sub: &Shape) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn ShapeOperation_first_shape(operation: &ShapeOperation) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn ShapeOperation_last_shape(operation: &ShapeOperation) -> Result<UniquePtr<Shape>>;

        // ChamferBuilder functions
        #[namespace = "occara::shape"]
        fn Shape_chamfer(shape: &Shape) -> Result<UniquePtr<ChamferBuilder>>;
        #[namespace = "occara::shape"]
        fn ChamferBuilder_clone(chamfer_builder: &ChamferBuilder) -> UniquePtr<ChamferBuilder>;
        #[namespace = "occara::shape"]
        fn ChamferBuilder_add_edge(
            chamfer_builder: Pin<&mut ChamferBuilder>,
            distance: f64,
            edge: &Edge,
        ) -> Result<()>;
        #[namespace = "occara::shape"]
        fn ChamferBuilder_add_two_distances(
            chamfer_builder: Pin<&mut ChamferBuilder>,
            on_face: f64,
            other: f64,
            edge: &Edge,
            face: &Face,
        ) -> Result<()>;
        #[namespace = "occara::shape"]
        fn ChamferBuilder_add_angle(
            chamfer_builder: Pin<&mut ChamferBuilder>,
            on_face: f64,
            angle: f64,
            edge: &Edge,
            face: &Face,
        ) -> Result<()>;
        #[namespace = "occara::shape"]
        fn ChamferBuilder_build(
            chamfer_builder: Pin<&mut ChamferBuilder>,
        ) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn ChamferBuilder_modified(
            chamfer_builder: &ChamferBuilder,
            sub: &Shape,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn ChamferBuilder_generated(
            chamfer_builder: &ChamferBuilder,
            sub: &Shape,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn ChamferBuilder_is_deleted(chamfer_builder: &ChamferBuilder, sub: &Shape)
            -> Result<bool>;

        // ShellBuilder functions
        #[namespace = "occara::shape"]
        fn ShellBuilder_create(shape: &Shape) -> UniquePtr<ShellBuilder>;
        #[namespace = "occara::shape"]
        fn ShellBuilder_clone(shell_builder: &ShellBuilder) -> UniquePtr<ShellBuilder>;
        #[namespace = "occara::shape"]
        fn ShellBuilder_add_face_to_remove(shell_builder: Pin<&mut ShellBuilder>, face: &Face);
        #[namespace = "occara::shape"]
        fn ShellBuilder_set_offset(shell_builder: Pin<&mut ShellBuilder>, offset: f64);
        #[namespace = "occara::shape"]
        fn ShellBuilder_set_tolerance(shell_builder: Pin<&mut ShellBuilder>, tolerance: f64);
        #[namespace = "occara::shape"]
        fn ShellBuilder_set_intersect_all(
            shell_builder: Pin<&mut ShellBuilder>,
            intersect_all: bool,
        );
        #[namespace = "occara::shape"]
        fn ShellBuilder_set_sharp_joins(shell_builder: Pin<&mut ShellBuilder>, sharp_joins: bool);
        #[namespace = "occara::shape"]
        fn ShellBuilder_build(shell_builder: Pin<&mut ShellBuilder>) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn ShellBuilder_modified(
            shell_builder: &ShellBuilder,
            sub: &Shape,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn ShellBuilder_generated(
            shell_builder: &ShellBuilder,
            sub: &Shape,
        ) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn ShellBuilder_is_deleted(shell_builder: &ShellBuilder, sub: &Shape) -> Result<bool>;

        // Shape functions
        #[namespace = "occara::shape"]
        fn Shape_clone(shape: &Shape) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn Shape_deep_copy(shape: &Shape) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Shape_state(shape: &Shape) -> UniquePtr<ShapeState>;
        #[namespace = "occara::shape"]
        fn ShapeState_restore(state: &ShapeState);
        #[namespace = "occara::shape"]
        fn Shape_write_binary(shape: &Shape, triangles: bool) -> Result<UniquePtr<CxxString>>;
        #[namespace = "occara::shape"]
        fn Shape_read_binary(bytes: &[u8]) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Shape_planar_solid(
            corners: &[f64],
            tolerances: &[f64],
            planes: &[f64],
            loops: &[u32],
            shells: &[u32],
        ) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Shape_fillet(shape: &Shape) -> Result<UniquePtr<FilletBuilder>>;
        #[namespace = "occara::shape"]
        fn Shape_fuse(shape: &Shape, other: &Shape) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Shape_subtract(shape: &Shape, other: &Shape) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Shape_intersect(shape: &Shape, other: &Shape) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Shape_common(shape: &Shape, other: &Shape) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Shape_cylinder(axis: &PlaneAxis, radius: f64, height: f64) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Shape_cone(
            axis: &PlaneAxis,
            radius1: f64,
            radius2: f64,
            height: f64,
        ) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Shape_mesh(shape: &Shape) -> Result<UniquePtr<Mesh>>;
        #[namespace = "occara::shape"]
        fn Shape_shape_type(shape: &Shape) -> u32;
        #[namespace = "occara::shape"]
        fn Shape_is_null(shape: &Shape) -> bool;
        #[namespace = "occara::shape"]
        fn Shape_is_closed(shape: &Shape) -> bool;
        #[namespace = "occara::shape"]
        fn Shape_volume(shape: &Shape) -> Result<f64>;
        #[namespace = "occara::shape"]
        fn Shape_measures(shape: &Shape, out: &mut [f64]) -> Result<()>;
        #[namespace = "occara::shape"]
        fn Shape_area(shape: &Shape) -> Result<f64>;
        #[namespace = "occara::shape"]
        fn Shape_is_valid(shape: &Shape) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_classify_points(
            shape: &Shape,
            points: &[f64],
            tolerance: f64,
            out: &mut [u8],
        ) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_line_crossings(
            shape: &Shape,
            lines: &[f64],
            tolerance: f64,
            out: &mut Vec<f64>,
            ends: &mut Vec<u32>,
            clean: &mut Vec<u8>,
        ) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_has_two_sided_face(shape: &Shape, step: f64) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_has_new_two_sided_face(shape: &Shape, before: &Shape, step: f64) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_shells_are_closed(shape: &Shape) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_hollows(shape: &Shape) -> Result<usize>;
        #[namespace = "occara::shape"]
        fn Shape_is_closed_solid(shape: &Shape) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_shell_distance(shape: &Shape, other: &Shape) -> Result<f64>;
        #[namespace = "occara::shape"]
        fn Shape_closes_by(shape: &Shape, distance: f64) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_without_hollows(shape: &Shape) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Shape_self_intersects(shape: &Shape) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_meets(a: &Shape, b: &Shape) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_bounding_box(shape: &Shape, out: &mut [f64]) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_enclosing_box(shape: &Shape, out: &mut [f64]) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_exact_box(shape: &Shape, out: &mut [f64]) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_solids(shape: &Shape) -> UniquePtr<ShapeList>;
        #[namespace = "occara::shape"]
        fn Shape_children(shape: &Shape) -> UniquePtr<ShapeList>;
        #[namespace = "occara::shape"]
        fn Shape_distance(shape: &Shape, other: &Shape, out: &mut [f64]) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_distance_within(
            shape: &Shape,
            other: &Shape,
            reach: f64,
            out: &mut [f64],
        ) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_has_freeform_face(shape: &Shape) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_closest(shape: &Shape, other: &Shape, out: &mut [f64]) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn StopSignal_create() -> UniquePtr<StopSignal>;
        #[namespace = "occara::shape"]
        fn StopSignal_stop(stop: &StopSignal);
        #[namespace = "occara::shape"]
        fn Shape_distance_until(
            shape: &Shape,
            other: &Shape,
            stop: &StopSignal,
            out: &mut [f64],
        ) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_differences(shape: &Shape, other: &Shape) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn Shape_new_faces_bound(
            shape: &Shape,
            before: &Shape,
            cuts: &ShapeList,
            tolerance: f64,
        ) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_is_same(shape: &Shape, other: &Shape) -> bool;
        #[namespace = "occara::shape"]
        fn Shape_is_equal(shape: &Shape, other: &Shape) -> bool;
        #[namespace = "occara::shape"]
        fn Shape_is_smooth_edge(shape: &Shape, edge: &Edge) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_smooth_edges(shape: &Shape) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn Shape_identity_hash(shape: &Shape) -> u64;

        #[namespace = "occara::shape"]
        fn Shape_solid_of_faces(faces: &ShapeList) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Shape_from_face(face: &Face) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn Shape_from_edge(edge: &Edge) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn Shape_from_wire(wire: &Wire) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn Shape_from_vertex(vertex: &Vertex) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn Shape_as_face(shape: &Shape) -> Result<UniquePtr<Face>>;
        #[namespace = "occara::shape"]
        fn Shape_as_edge(shape: &Shape) -> Result<UniquePtr<Edge>>;
        #[namespace = "occara::shape"]
        fn Shape_as_wire(shape: &Shape) -> Result<UniquePtr<Wire>>;
        #[namespace = "occara::shape"]
        fn Shape_as_vertex(shape: &Shape) -> Result<UniquePtr<Vertex>>;

        // Edge functions
        #[namespace = "occara::shape"]
        fn Edge_from_curve(curve: &TrimmedCurve) -> Result<UniquePtr<Edge>>;
        #[namespace = "occara::shape"]
        fn Edge_clone(edge: &Edge) -> UniquePtr<Edge>;
        #[namespace = "occara::shape"]
        fn Edge_from_cubics(controls: &[f64], spans: &[f64]) -> Result<UniquePtr<Edge>>;
        #[namespace = "occara::shape"]
        fn Edge_from_ellipse(places: &[f64], from: f64, to: f64) -> Result<UniquePtr<Edge>>;
        #[namespace = "occara::shape"]
        fn Edge_ellipse_axes(edge: &Edge) -> Result<Vec<f64>>;
        #[namespace = "occara::shape"]
        fn Edge_from_2d_curve(curve: &Curve2D, surface: &Surface) -> Result<UniquePtr<Edge>>;
        #[namespace = "occara::shape"]
        fn Edge_circle(center: &Point, normal: &Direction, radius: f64) -> Result<UniquePtr<Edge>>;
        #[namespace = "occara::shape"]
        fn Edge_circle_from(
            center: &Point,
            normal: &Direction,
            start: &Point,
        ) -> Result<UniquePtr<Edge>>;
        #[namespace = "occara::shape"]
        fn Edge_arc_around(
            center: &Point,
            normal: &Direction,
            start: &Point,
            end: &Point,
        ) -> Result<UniquePtr<Edge>>;
        #[namespace = "occara::shape"]
        fn Edge_centroid(edge: &Edge) -> Result<UniquePtr<Point>>;
        #[namespace = "occara::shape"]
        fn Edge_length(edge: &Edge, length: &mut f64) -> Result<()>;
        #[namespace = "occara::shape"]
        fn Edge_settled_length(edge: &Edge) -> Result<f64>;
        #[namespace = "occara::shape"]
        fn Edge_centroid_and_length(edge: &Edge, out: &mut [f64]) -> Result<()>;
        #[namespace = "occara::shape"]
        fn Edge_looseness(edge: &Edge) -> Result<f64>;
        #[namespace = "occara::shape"]
        fn Edge_is_line(edge: &Edge) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Edge_circle_axis(edge: &Edge) -> Result<UniquePtr<Axis>>;
        #[namespace = "occara::shape"]
        fn Edge_circle_radius(edge: &Edge, radius: &mut f64) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Edge_curve_type(edge: &Edge, out: &mut [f64]) -> Result<i32>;
        #[namespace = "occara::shape"]
        fn Edge_sample(edge: &Edge, out: &mut [f64]) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Edge_spline_chords(edge: &Edge, gap: f64) -> Result<Vec<f64>>;
        #[namespace = "occara::shape"]
        fn Edge_cubics(edge: &Edge, gap: f64) -> Result<Vec<f64>>;
        #[namespace = "occara::shape"]
        fn Edge_ends(edge: &Edge, out: &mut [f64]) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Edge_curve_ends(edge: &Edge, out: &mut [f64]) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Edge_part(edge: &Edge, from: f64, to: f64) -> Result<UniquePtr<Edge>>;
        #[namespace = "occara::shape"]
        fn Edge_crossings(edge: &Edge, origin: &Point, normal: &Direction) -> Result<Vec<f64>>;
        #[namespace = "occara::shape"]
        fn Edge_first_vertex(edge: &Edge) -> Result<UniquePtr<Vertex>>;
        #[namespace = "occara::shape"]
        fn Edge_last_vertex(edge: &Edge) -> Result<UniquePtr<Vertex>>;

        // EdgeIterator functions
        #[namespace = "occara::shape"]
        fn EdgeIterator_create(shape: &Shape) -> UniquePtr<EdgeIterator>;
        #[namespace = "occara::shape"]
        fn EdgeIterator_create_from_face(face: &Face) -> UniquePtr<EdgeIterator>;
        #[namespace = "occara::shape"]
        fn EdgeIterator_clone(edge_iterator: &EdgeIterator) -> UniquePtr<EdgeIterator>;
        #[namespace = "occara::shape"]
        fn EdgeIterator_more(edge_iterator: &EdgeIterator) -> bool;
        #[namespace = "occara::shape"]
        fn EdgeIterator_next(edge_iterator: Pin<&mut EdgeIterator>) -> UniquePtr<Edge>;

        // Face functions
        #[namespace = "occara::shape"]
        fn Face_clone(face: &Face) -> UniquePtr<Face>;
        #[namespace = "occara::shape"]
        fn Face_extrude(face: &Face, vector: &Vector) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Face_surface(face: &Face) -> UniquePtr<Surface>;
        #[namespace = "occara::shape"]
        fn Face_centroid(face: &Face) -> Result<UniquePtr<Point>>;
        #[namespace = "occara::shape"]
        fn Face_area(face: &Face, area: &mut f64) -> Result<()>;
        #[namespace = "occara::shape"]
        fn Face_centroid_and_area(face: &Face, out: &mut [f64]) -> Result<()>;
        #[namespace = "occara::shape"]
        fn Face_contains_point(face: &Face, point: &Point) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Face_is_reversed(face: &Face) -> bool;
        #[namespace = "occara::shape"]
        fn Face_triangle_count(face: &Face) -> usize;
        #[namespace = "occara::shape"]
        fn Face_cylinder_radius(face: &Face, radius: &mut f64) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Face_revolution_axis(face: &Face) -> Result<UniquePtr<Axis>>;
        #[namespace = "occara::shape"]
        fn Face_outer_wire(face: &Face) -> Result<UniquePtr<Wire>>;
        #[namespace = "occara::shape"]
        fn Face_outer_centroid(face: &Face) -> Result<UniquePtr<Point>>;
        #[namespace = "occara::shape"]
        fn Face_normal_at(face: &Face, point: &Point) -> Result<UniquePtr<Direction>>;
        #[namespace = "occara::shape"]
        fn Face_tightest_radius(face: &Face, outward: bool) -> Result<f64>;
        #[namespace = "occara::shape"]
        fn Face_edge_ends(face: &Face, edge: &Edge, out: &mut [f64]) -> bool;
        #[namespace = "occara::shape"]
        fn Face_is_seam(face: &Face, edge: &Edge) -> bool;
        #[namespace = "occara::shape"]
        fn Face_cylinder_span(face: &Face, out: &mut [f64]) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Face_whole_surface(face: &Face, around: &Shape) -> Result<UniquePtr<Face>>;
        #[namespace = "occara::shape"]
        fn Face_sphere_axes(face: &Face, out: &mut [f64]) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Face_edge_tangent(
            face: &Face,
            edge: &Edge,
            vertex: &Vertex,
            out: &mut [f64],
        ) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Face_edge_curve_points(
            face: &Face,
            edge: &Edge,
            per: usize,
        ) -> Result<UniquePtr<CxxVector<f64>>>;
        #[namespace = "occara::shape"]
        fn Face_surface_type(face: &Face, out: &mut [f64]) -> Result<i32>;
        #[namespace = "occara::shape"]
        fn Face_is_spline(face: &Face) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Face_from_wires(outer: &Wire, holes: &ShapeList) -> Result<UniquePtr<Face>>;

        // FaceIterator functions
        #[namespace = "occara::shape"]
        fn FaceIterator_create(shape: &Shape) -> UniquePtr<FaceIterator>;
        #[namespace = "occara::shape"]
        fn FaceIterator_clone(face_iterator: &FaceIterator) -> UniquePtr<FaceIterator>;
        #[namespace = "occara::shape"]
        fn FaceIterator_more(face_iterator: &FaceIterator) -> bool;
        #[namespace = "occara::shape"]
        fn FaceIterator_next(face_iterator: Pin<&mut FaceIterator>) -> UniquePtr<Face>;

        // VertexIterator functions
        #[namespace = "occara::shape"]
        fn VertexIterator_create(shape: &Shape) -> UniquePtr<VertexIterator>;
        #[namespace = "occara::shape"]
        fn VertexIterator_clone(vertex_iterator: &VertexIterator) -> UniquePtr<VertexIterator>;
        #[namespace = "occara::shape"]
        fn VertexIterator_more(vertex_iterator: &VertexIterator) -> bool;
        #[namespace = "occara::shape"]
        fn VertexIterator_next(vertex_iterator: Pin<&mut VertexIterator>) -> UniquePtr<Vertex>;

        // Wire functions
        #[namespace = "occara::shape"]
        fn Wire_create(make_wire: Pin<&mut WireBuilder>) -> Result<UniquePtr<Wire>>;
        #[namespace = "occara::shape"]
        fn Wire_clone(wire: &Wire) -> UniquePtr<Wire>;
        #[namespace = "occara::shape"]
        fn Wire_transform(wire: &Wire, transformation: &Transformation) -> Result<UniquePtr<Wire>>;
        #[namespace = "occara::shape"]
        fn Wire_end_by(wire: &Wire, point: &Point, out: &mut [f64]) -> Result<()>;
        #[namespace = "occara::shape"]
        fn Wire_build_curves_3d(wire: Pin<&mut Wire>) -> Result<()>;

        // WireBuilder functions
        #[namespace = "occara::shape"]
        fn WireBuilder_new() -> UniquePtr<WireBuilder>;
        #[namespace = "occara::shape"]
        fn WireBuilder_clone(wire_builder: &WireBuilder) -> UniquePtr<WireBuilder>;
        #[namespace = "occara::shape"]
        fn WireBuilder_add_edge(wire_builder: Pin<&mut WireBuilder>, edge: &Edge) -> Result<()>;
        #[namespace = "occara::shape"]
        fn WireBuilder_add_wire(wire_builder: Pin<&mut WireBuilder>, wire: &Wire) -> Result<()>;

        // Loft functions
        #[namespace = "occara::shape"]
        fn Loft_create_solid() -> UniquePtr<Loft>;
        #[namespace = "occara::shape"]
        fn Loft_clone(loft: &Loft) -> UniquePtr<Loft>;
        #[namespace = "occara::shape"]
        fn Loft_add_wire(loft: Pin<&mut Loft>, wire: &Wire);
        #[namespace = "occara::shape"]
        fn Loft_add_vertex(loft: Pin<&mut Loft>, vertex: &Vertex);
        #[namespace = "occara::shape"]
        fn Loft_ensure_wire_compatibility(loft: Pin<&mut Loft>, check: bool);
        #[namespace = "occara::shape"]
        fn Loft_follow_turns(loft: Pin<&mut Loft>, follow: bool);
        #[namespace = "occara::shape"]
        fn Loft_build(loft: Pin<&mut Loft>) -> Result<UniquePtr<Shape>>;
        #[namespace = "occara::shape"]
        fn Loft_modified(loft: &Loft, sub: &Shape) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn Loft_generated(loft: &Loft, sub: &Shape) -> Result<UniquePtr<ShapeList>>;
        #[namespace = "occara::shape"]
        fn Loft_is_deleted(loft: &Loft, sub: &Shape) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Loft_first_shape(loft: &Loft) -> UniquePtr<Shape>;
        #[namespace = "occara::shape"]
        fn Loft_last_shape(loft: &Loft) -> UniquePtr<Shape>;

        // Compound functions
        #[namespace = "occara::shape"]
        fn Compound_new() -> UniquePtr<Compound>;
        #[namespace = "occara::shape"]
        fn Compound_init(compound: Pin<&mut Compound>);
        #[namespace = "occara::shape"]
        fn Compound_add_shape(compound: Pin<&mut Compound>, shape: &Shape) -> Result<()>;
        #[namespace = "occara::shape"]
        fn Compound_build(compound: Pin<&mut Compound>) -> UniquePtr<Shape>;

        // Mesh functions
        #[namespace = "occara::shape"]
        fn Mesh_indices_size(mesh: &Mesh) -> usize;
        #[namespace = "occara::shape"]
        fn Mesh_vertices_size(mesh: &Mesh) -> usize;
        #[namespace = "occara::shape"]
        fn Mesh_indices_at(mesh: &Mesh, index: usize) -> usize;
        #[namespace = "occara::shape"]
        fn Mesh_vertices_at(mesh: &Mesh, index: usize) -> UniquePtr<Point>;

        // MappedMesh functions
        #[namespace = "occara::shape"]
        fn Shape_mesh_mapped(
            shape: &Shape,
            deflection: f64,
            with_normals: bool,
        ) -> Result<UniquePtr<MappedMesh>>;
        #[namespace = "occara::shape"]
        fn Shape_triangulate(shape: &Shape, deflection: f64) -> Result<()>;
        #[namespace = "occara::shape"]
        fn Shape_triangulate_bounded(shape: &Shape, deflection: f64) -> Result<()>;
        #[namespace = "occara::shape"]
        fn Shape_triangulate_exact(
            shape: &Shape,
            deflection: f64,
            most: f64,
            all: &mut f64,
            gigabytes: &mut f64,
        ) -> Result<bool>;
        #[namespace = "occara::shape"]
        fn Shape_triangulated(shape: &Shape, deflection: f64) -> bool;
        #[namespace = "occara::shape"]
        fn MappedMesh_vertices(mesh: &MappedMesh) -> &CxxVector<f64>;
        #[namespace = "occara::shape"]
        fn MappedMesh_normals(mesh: &MappedMesh) -> &CxxVector<f32>;
        #[namespace = "occara::shape"]
        fn MappedMesh_indices(mesh: &MappedMesh) -> &CxxVector<usize>;
        #[namespace = "occara::shape"]
        fn MappedMesh_face_starts(mesh: &MappedMesh) -> &CxxVector<usize>;
        #[namespace = "occara::shape"]
        fn MappedMesh_face_counts(mesh: &MappedMesh) -> &CxxVector<usize>;
        #[namespace = "occara::shape"]
        fn MappedMesh_edge_points(mesh: &MappedMesh) -> &CxxVector<f64>;
        #[namespace = "occara::shape"]
        fn MappedMesh_edge_starts(mesh: &MappedMesh) -> &CxxVector<usize>;
        #[namespace = "occara::shape"]
        fn MappedMesh_edge_counts(mesh: &MappedMesh) -> &CxxVector<usize>;

        #[namespace = "occara::shape"]
        fn HiddenLines_of(
            shape: &Shape,
            right: &[f64],
            up: &[f64],
            deflection: f64,
        ) -> Result<UniquePtr<HiddenLines>>;
        #[namespace = "occara::shape"]
        fn HiddenLines_points(lines: &HiddenLines) -> &CxxVector<f64>;
        #[namespace = "occara::shape"]
        fn HiddenLines_starts(lines: &HiddenLines) -> &CxxVector<usize>;
        #[namespace = "occara::shape"]
        fn HiddenLines_counts(lines: &HiddenLines) -> &CxxVector<usize>;
        #[namespace = "occara::shape"]
        fn HiddenLines_kinds(lines: &HiddenLines) -> &CxxVector<u8>;
        #[namespace = "occara::shape"]
        fn HiddenLines_hidden(lines: &HiddenLines) -> &CxxVector<u8>;

        #[namespace = "occara::step"]
        type StepModel;
        #[namespace = "occara::step"]
        type StepWatch;
        #[namespace = "occara::step"]
        fn StepWatch_new(report: fn(u8)) -> UniquePtr<StepWatch>;
        #[namespace = "occara::step"]
        fn StepWatch_percent(watch: &StepWatch) -> u8;
        #[namespace = "occara::step"]
        fn StepWatch_reach(watch: &StepWatch, percent: u8);
        #[namespace = "occara::step"]
        fn StepWatch_stop(watch: &StepWatch);
        #[namespace = "occara::step"]
        fn StepWatch_stopped(watch: &StepWatch) -> bool;
        #[namespace = "occara::step"]
        type StepTree;
        #[namespace = "occara::step"]
        fn StepTree_read(
            bytes: &[u8],
            watch: &StepWatch,
            as_kernel: bool,
        ) -> Result<UniquePtr<StepTree>>;
        #[namespace = "occara::step"]
        fn StepTree_distorts(tree: &StepTree) -> bool;
        #[namespace = "occara::step"]
        fn StepTree_flat(tree: &StepTree) -> Result<UniquePtr<StepModel>>;
        #[namespace = "occara::step"]
        fn StepTree_products(tree: &StepTree) -> usize;
        #[namespace = "occara::step"]
        fn StepTree_product_name(tree: &StepTree, product: usize) -> Result<String>;
        #[namespace = "occara::step"]
        fn StepTree_is_assembly(tree: &StepTree, product: usize) -> Result<bool>;
        #[namespace = "occara::step"]
        fn StepTree_solids(tree: &StepTree, product: usize) -> Result<&CxxVector<Shape>>;
        #[namespace = "occara::step"]
        fn StepTree_solid_color(tree: &StepTree, product: usize, index: usize) -> Result<Vec<u8>>;
        #[namespace = "occara::step"]
        fn StepTree_skipped(tree: &StepTree, product: usize) -> Result<usize>;
        #[namespace = "occara::step"]
        fn StepTree_occurrences(tree: &StepTree, parent: usize) -> Result<usize>;
        #[namespace = "occara::step"]
        fn StepTree_occurrence_name(tree: &StepTree, parent: usize, index: usize)
            -> Result<String>;
        #[namespace = "occara::step"]
        fn StepTree_occurrence_product(
            tree: &StepTree,
            parent: usize,
            index: usize,
        ) -> Result<usize>;
        #[namespace = "occara::step"]
        fn StepTree_occurrence_color(
            tree: &StepTree,
            parent: usize,
            index: usize,
        ) -> Result<Vec<u8>>;
        #[namespace = "occara::step"]
        fn StepTree_occurrence_placement(
            tree: &StepTree,
            parent: usize,
            index: usize,
        ) -> Result<Vec<f64>>;
        #[namespace = "occara::step"]
        fn StepTree_missing_files(tree: &StepTree) -> Vec<String>;
        #[namespace = "occara::step"]
        fn StepModel_solids(model: &StepModel) -> &CxxVector<Shape>;
        #[namespace = "occara::step"]
        fn StepModel_name(model: &StepModel, index: usize) -> Result<String>;
        #[namespace = "occara::step"]
        fn StepModel_color(model: &StepModel, index: usize) -> Result<Vec<u8>>;
        #[namespace = "occara::step"]
        fn StepModel_skipped(model: &StepModel) -> usize;
        #[namespace = "occara::step"]
        fn is_usable(shape: &Shape) -> Result<bool>;
        #[namespace = "occara::step"]
        fn StepModel_unmade(model: &StepModel) -> Vec<String>;
        #[namespace = "occara::step"]
        fn StepModel_misplaced(model: &StepModel) -> Vec<String>;
        #[namespace = "occara::step"]
        type StepWriter;
        #[namespace = "occara::step"]
        fn StepWriter_new() -> UniquePtr<StepWriter>;
        #[namespace = "occara::step"]
        fn StepWriter_part(
            writer: Pin<&mut StepWriter>,
            name: &str,
            shape: &Shape,
            color: &[f64],
        ) -> usize;
        #[namespace = "occara::step"]
        fn StepWriter_assembly(writer: Pin<&mut StepWriter>, name: &str) -> usize;
        #[namespace = "occara::step"]
        fn StepWriter_place(
            writer: Pin<&mut StepWriter>,
            assembly: usize,
            product: usize,
            rows: &[f64],
        ) -> Result<()>;
        #[namespace = "occara::step"]
        fn StepWriter_write(writer: &StepWriter) -> Result<Vec<u8>>;

        // MakeBottle function (in global namespace, returns occara::shape::Shape)
        fn MakeBottle_wrapper(
            theWidth: f64,
            theHeight: f64,
            theThickness: f64,
        ) -> Result<UniquePtr<Shape>>;
    }
}

// ShapeType enum defined separately (not in cxx bridge to avoid conflicts)
#[repr(u32)]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ShapeType {
    Compound = 0,
    CompoundSolid = 1,
    Solid = 2,
    Shell = 3,
    Face = 4,
    Wire = 5,
    Edge = 6,
    Vertex = 7,
    Shape = 8,
}

impl From<u32> for ShapeType {
    fn from(value: u32) -> Self {
        match value {
            0 => ShapeType::Compound,
            1 => ShapeType::CompoundSolid,
            2 => ShapeType::Solid,
            3 => ShapeType::Shell,
            4 => ShapeType::Face,
            5 => ShapeType::Wire,
            6 => ShapeType::Edge,
            7 => ShapeType::Vertex,
            8 => ShapeType::Shape,
            _ => panic!("Invalid ShapeType value: {}", value),
        }
    }
}

impl From<ShapeType> for u32 {
    fn from(value: ShapeType) -> Self {
        value as u32
    }
}

// Re-export for backward compatibility with old module structure
pub use ffi::*;

pub mod occara {
    pub mod geom {
        pub use crate::ffi::*;
    }
    pub mod shape {
        pub use super::super::ShapeType;
        pub use crate::ffi::*;
    }
}
