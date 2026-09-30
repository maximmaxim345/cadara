#pragma once
#include "BRepBuilderAPI_MakeEdge.hxx"
#include "BRepBuilderAPI_MakeFace.hxx"
#include "BRepBuilderAPI_MakeShape.hxx"
#include "BRepBuilderAPI_MakeVertex.hxx"
#include "BRepBuilderAPI_MakeWire.hxx"
#include "BRepBuilderAPI_Transform.hxx"
#include "BRepFilletAPI_MakeChamfer.hxx"
#include "BRepFilletAPI_MakeFillet.hxx"
#include "BRepMesh_IncrementalMesh.hxx"
#include "BRepOffsetAPI_MakeThickSolid.hxx"
#include "BRepOffsetAPI_ThruSections.hxx"
#include "BRepPrimAPI_MakePrism.hxx"
#include "BRepOffsetAPI_MakePipe.hxx"
#include "BRepPrimAPI_MakeRevol.hxx"
#include "BRep_Tool.hxx"
#include "IMeshData_Status.hxx"
#include "IMeshTools_Parameters.hxx"
#include "TopExp_Explorer.hxx"
#include "TopTools_MapOfShape.hxx"
#include "TopoDS.hxx"
#include "TopoDS_Edge.hxx"
#include "TopoDS_Vertex.hxx"
#include "TopoDS_Wire.hxx"
#include "geom.hpp"

namespace occara::shape {

// Forward declarations
struct Vertex;
struct FilletBuilder;
struct ChamferBuilder;
struct ShellBuilder;
struct Shape;
struct Edge;
struct EdgeIterator;
struct Face;
struct FaceIterator;
struct VertexIterator;
struct Wire;
struct WireBuilder;
struct Loft;
struct Compound;
struct Mesh;
struct ShapeList;
struct ShapeOperation;
struct MappedMesh;

struct Vertex {
  TopoDS_Vertex vertex;

  static Vertex create(const geom::Point &point);
  Vertex clone() const;

  geom::Point point() const;
};

struct FilletBuilder {
  BRepFilletAPI_MakeFillet make_fillet;

  FilletBuilder clone() const;

  void add_edge(Standard_Real radius, const Edge &edge);
  Shape build();
  size_t edge_count() const;
  // History accessors are only valid after build() succeeded.
  ShapeList modified(const Shape &sub) const;
  ShapeList generated(const Shape &sub) const;
  bool is_deleted(const Shape &sub) const;
};

struct ChamferBuilder {
  BRepFilletAPI_MakeChamfer make_chamfer;

  ChamferBuilder clone() const;

  void add_edge(Standard_Real distance, const Edge &edge);
  Shape build();
  size_t edge_count() const;
  // History accessors are only valid after build() succeeded.
  ShapeList modified(const Shape &sub) const;
  ShapeList generated(const Shape &sub) const;
  bool is_deleted(const Shape &sub) const;
};

struct ShellBuilder {
  TopoDS_Shape shape;
  TopTools_ListOfShape faces_to_remove = TopTools_ListOfShape();
  Standard_Real tolerance = 1.e-3;
  Standard_Real offset = 0.0;
  // Kept after build() so history queries can run against it.
  std::shared_ptr<BRepOffsetAPI_MakeThickSolid> maker;

  static ShellBuilder create(const Shape &shape);
  ShellBuilder clone() const;

  void add_face_to_remove(const Face &face);
  void set_offset(Standard_Real offset);
  void set_tolerance(Standard_Real tolerance);
  Shape build();
  // History accessors are only valid after build() succeeded.
  ShapeList modified(const Shape &sub) const;
  ShapeList generated(const Shape &sub) const;
  bool is_deleted(const Shape &sub) const;
};

// This is equal to TopAbs_ShapeEnum
enum class ShapeType : uint32_t {
  Compound,
  CompoundSolid,
  Solid,
  Shell,
  Face,
  Wire,
  Edge,
  Vertex,
  Shape
};

struct Shape {
  TopoDS_Shape shape;

  Shape clone() const;
  Shape deep_copy() const;

  FilletBuilder fillet() const;
  ChamferBuilder chamfer() const;
  Shape fuse(const Shape &other) const;
  Shape subtract(const Shape &other) const;
  Shape intersect(const Shape &other) const;
  static Shape cylinder(const occara::geom::PlaneAxis &axis,
                        Standard_Real radius, Standard_Real height);
  static Shape cone(const occara::geom::PlaneAxis &axis, Standard_Real radius1,
                    Standard_Real radius2, Standard_Real height);
  Mesh mesh() const;
  MappedMesh mesh_mapped(Standard_Real deflection) const;
  ShapeType shape_type() const;
  Standard_Boolean is_null() const;
  Standard_Boolean is_closed() const;
  Standard_Real mass() const;
  bool bounding_box(double *out) const;
  bool distance(const Shape &other, double *out) const;
  ShapeList solids() const;

  bool is_same(const Shape &other) const;
  bool is_partner(const Shape &other) const;

  static Shape from_face(const Face &face);
  static Shape from_edge(const Edge &edge);
  static Shape from_vertex(const Vertex &vertex);
  // Downcasts are only valid after checking shape_type().
  Face as_face() const;
  Edge as_edge() const;
  Vertex as_vertex() const;
};

struct Edge {
  TopoDS_Edge edge;

  static Edge from_curve(const occara::geom::TrimmedCurve &curve);
  Edge clone() const;
  static Edge from_2d_curve(const occara::geom::Curve2D &curve,
                            const occara::geom::Surface &surface);

  geom::Point centroid() const;
  Standard_Real length() const;
  void endpoints(Vertex &first, Vertex &last) const;
  bool is_line() const;
  bool circle_axis(geom::Axis &axis) const;
  Standard_Real circle_radius() const;
};

// Iterators deduplicate with a seen-set: TopExp_Explorer visits shared
// subshapes once per owner (a box edge borders two faces).
struct EdgeIterator {
  std::shared_ptr<TopExp_Explorer> explorer;
  std::shared_ptr<TopTools_MapOfShape> seen;

  static EdgeIterator create(const Shape &shape);
  static EdgeIterator create_from_face(const Face &face);
  EdgeIterator clone() const;

  bool more() const;
  Edge next();
};

struct Face {
  TopoDS_Face face;

  Face clone() const;

  Shape extrude(const occara::geom::Vector &vector) const;
  geom::Surface surface() const;

  geom::Point centroid() const;
  Standard_Real area() const;
  bool contains_point(const geom::Point &point) const;
  bool is_reversed() const;
  Standard_Real cylinder_radius() const;
};

struct FaceIterator {
  std::shared_ptr<TopExp_Explorer> explorer;
  std::shared_ptr<TopTools_MapOfShape> seen;

  static FaceIterator create(const Shape &shape);
  FaceIterator clone() const;

  bool more() const;
  Face next();
};

struct VertexIterator {
  std::shared_ptr<TopExp_Explorer> explorer;
  std::shared_ptr<TopTools_MapOfShape> seen;

  static VertexIterator create(const Shape &shape);
  VertexIterator clone() const;

  bool more() const;
  Vertex next();
};

struct Wire {
  TopoDS_Wire wire;

  static Wire create(WireBuilder &make_wire);
  Wire clone() const;

  Wire transform(const occara::geom::Transformation &transformation) const;
  Face face() const;
  void build_curves_3d();
};

struct WireBuilder {
  BRepBuilderAPI_MakeWire make_wire;

  WireBuilder clone() const;

  void add_edge(const occara::shape::Edge &edge);
  void add_wire(const occara::shape::Wire &wire);
};

struct Loft {
  BRepOffsetAPI_ThruSections loft;

  static Loft create_solid();
  Loft clone() const;

  void add_wire(const Wire &wire);
  void ensure_wire_compatibility(Standard_Boolean check);
  Shape build();
  // History accessors are only valid after build() succeeded.
  ShapeList modified(const Shape &sub) const;
  ShapeList generated(const Shape &sub) const;
  bool is_deleted(const Shape &sub) const;
  Shape first_shape() const;
  Shape last_shape() const;
};

struct Compound {
  TopoDS_Compound compound;
  BRep_Builder builder;

  // Disable copy and move since builder holds reference to compound (self-referential)
  Compound() = default;
  Compound(const Compound&) = delete;
  Compound& operator=(const Compound&) = delete;
  Compound(Compound&&) = delete;
  Compound& operator=(Compound&&) = delete;

  void init();
  void add_shape(const Shape &shape);
  Shape build();
};

struct ShapeList {
  TopTools_ListOfShape shapes;

  size_t size() const;
  Shape at(size_t index) const;
};

// Wraps a BRepBuilderAPI_MakeShape so callers can query, per input subshape,
// what it became (the kernel-level basis of topological naming). A null maker
// represents a failed operation: is_done() is false and shape() is null.
struct ShapeOperation {
  std::unique_ptr<BRepBuilderAPI_MakeShape> maker;

  static ShapeOperation fuse(const Shape &a, const Shape &b);
  static ShapeOperation subtract(const Shape &a, const Shape &b);
  static ShapeOperation intersect(const Shape &a, const Shape &b);
  static ShapeOperation extrude(const Face &face,
                                const occara::geom::Vector &vector);
  static ShapeOperation revolve(const Face &face, const occara::geom::Axis &axis,
                                Standard_Real angle);
  static ShapeOperation pipe(const Face &profile, const Wire &spine);
  // Transformed copy of the shape, with per-subshape history.
  static ShapeOperation
  transform(const Shape &shape, const occara::geom::Transformation &transformation);
  // Pipe-only two-argument history: faces swept from a profile subshape
  // along a spine subshape. Empty for other makers.
  ShapeList generated_pipe(const Shape &spine_sub,
                           const Shape &profile_sub) const;

  Shape shape() const;
  bool is_done() const;
  ShapeList modified(const Shape &sub) const;
  ShapeList generated(const Shape &sub) const;
  bool is_deleted(const Shape &sub) const;
  // Prism-only extrusion caps, null Shape for other makers.
  Shape first_shape() const;
  Shape last_shape() const;
};

struct Mesh {
  // FIXME: This is quite inefficient but works while using autocxx.
  // Later we should solve this by manually creating a binding for this class
  // (and dependencies like geom::Point) using cxx. So rust code can directly
  // use the data without copying it.
  std::vector<size_t> indices;
  std::vector<geom::Point> vertices;

  size_t indices_size() const { return indices.size(); }

  size_t vertices_size() const { return vertices.size(); }

  size_t indices_at(size_t index) const { return indices[index]; }

  geom::Point vertices_at(size_t index) const { return vertices[index]; }
};

// Mesh with per-face triangle spans and per-edge polylines. Span order is
// identical to FaceIterator/EdgeIterator order so callers can zip them.
struct MappedMesh {
  std::vector<geom::Point> vertices;
  std::vector<size_t> indices;     // triangle list into vertices
  std::vector<size_t> face_starts; // per face: first index into `indices`
  std::vector<size_t> face_counts; // per face: number of indices (multiple of 3)
  std::vector<geom::Point> edge_points; // concatenated polyline points
  std::vector<size_t> edge_starts; // per edge: first index into edge_points
  std::vector<size_t> edge_counts; // per edge: number of points

  size_t vertices_size() const { return vertices.size(); }
  geom::Point vertices_at(size_t index) const { return vertices[index]; }
  size_t indices_size() const { return indices.size(); }
  size_t indices_at(size_t index) const { return indices[index]; }
  size_t face_count() const { return face_starts.size(); }
  size_t face_start_at(size_t index) const { return face_starts[index]; }
  size_t face_count_at(size_t index) const { return face_counts[index]; }
  size_t edge_points_size() const { return edge_points.size(); }
  geom::Point edge_point_at(size_t index) const { return edge_points[index]; }
  size_t edge_count() const { return edge_starts.size(); }
  size_t edge_start_at(size_t index) const { return edge_starts[index]; }
  size_t edge_count_at(size_t index) const { return edge_counts[index]; }
};

} // namespace occara::shape
