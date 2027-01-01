#pragma once
#include "BRepBuilderAPI_MakeEdge.hxx"
#include "BRepBuilderAPI_MakeFace.hxx"
#include "BRepBuilderAPI_MakeShape.hxx"
#include "BRepBuilderAPI_MakeVertex.hxx"
#include "BRepBuilderAPI_MakeWire.hxx"
#include "BRepBuilderAPI_Transform.hxx"
#include "BRepFilletAPI_MakeChamfer.hxx"
#include "BRepMesh_IncrementalMesh.hxx"
#include "BRepOffsetAPI_MakeThickSolid.hxx"
#include "BRepOffsetAPI_ThruSections.hxx"
#include "BRepPrimAPI_MakePrism.hxx"
#include "BRepOffsetAPI_MakePipe.hxx"
#include "BRepPrimAPI_MakeRevol.hxx"
#include "BRepTools_History.hxx"
#include "BRep_CurveRepresentation.hxx"
#include "BRep_PointRepresentation.hxx"
#include "BRep_TEdge.hxx"
#include "BRep_TFace.hxx"
#include "BRep_TVertex.hxx"
#include "BRep_Tool.hxx"
#include "IMeshData_Status.hxx"
#include "IMeshTools_Parameters.hxx"
#include "ShapeUpgrade_UnifySameDomain.hxx"
#include "TopExp_Explorer.hxx"
#include "NCollection_DataMap.hxx"
#include "NCollection_Map.hxx"
#include "NCollection_Sequence.hxx"
#include "TopTools_ShapeMapHasher.hxx"
#include "NCollection_IndexedMap.hxx"
#include "NCollection_List.hxx"
#include "TopoDS.hxx"
#include "TopoDS_Edge.hxx"
#include "TopoDS_Vertex.hxx"
#include "TopoDS_Wire.hxx"
#include "bounded_mesh.hpp"
#include "geom.hpp"
#include "make_fillet.hpp"
#include <atomic>
#include <string>
#include <vector>

namespace occara::shape {

// Forward declarations
struct Vertex;
struct FilletBuilder;
struct ChamferBuilder;
struct ShellBuilder;
struct Growth;    // how a solid grows, defined by the bridge
struct StopCheck; // from Rust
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
  TopoDS_Shape body;
  MakeFillet make_fillet;

  void add_edge(double radius, const Edge &edge);
  void add_changing(double first, double last, const Edge &edge);
  Shape build();
};

struct ChamferBuilder {
  BRepFilletAPI_MakeChamfer make_chamfer;

  void add_edge(double distance, const Edge &edge);
  void add_two_distances(double on_face, double other, const Edge &edge,
                         const Face &face);
  void add_angle(double on_face, double angle, const Edge &edge,
                 const Face &face);
  Shape build();
};

class TopologyCopy;

struct ShellBuilder {
  // How many addresses `steady_copy` looks at, which takes a few seconds.
  static constexpr size_t MOST_PROBES = 100'000'000;

  TopoDS_Shape shape;
  NCollection_List<TopoDS_Shape> faces_to_remove = NCollection_List<TopoDS_Shape>();
  double tolerance = 1.e-3;
  double offset = 0.0;
  bool intersect_all = false;
  bool sharp_joins = false;
  unsigned order = 0;
  size_t most_probes = MOST_PROBES;
  // Kept after build() so history queries can run against it.
  std::shared_ptr<BRepOffsetAPI_MakeThickSolid> maker;
  // What the maker got of `shape`, and the faces, edges and corners it kept of that.
  std::shared_ptr<TopologyCopy> copy;
  NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> kept;

  static ShellBuilder create(const Shape &shape);

  void add_face_to_remove(const Face &face);
  void set_offset(double offset);
  void set_tolerance(double tolerance);
  void set_intersect_all(bool intersect_all);
  void set_sharp_joins(bool sharp_joins);
  void set_order(unsigned order);
  void set_most_probes(size_t most_probes);
  Shape build();

  // The history for the subshapes of `shape`, which counts the copies kept in the result as modified.
  ShapeList modified(const Shape &sub) const;
  ShapeList generated(const Shape &sub) const;
  bool is_deleted(const Shape &sub) const;
  // The faces of the built shape that are none of `shape`.
  ShapeList made_faces() const;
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

// Ends the kernel's work on another thread.
class StopSignal {
  mutable std::atomic<bool> is_stopped{false};

public:
  void stop() const { is_stopped.store(true); }
  bool stopped() const { return is_stopped.load(); }
};

struct Shape {
  TopoDS_Shape shape;

  Shape clone() const;
  Shape deep_copy() const;
  // The distance between the shells of two solids, also when one lies inside the other.
  double shell_distance(const Shape &other) const;
  // Whether growing by `distance` closes round holes or inner roundings.
  bool closes_by(double distance) const;
  // A solid as its outer shell alone, any other shape as it is.
  Shape without_hollows() const;

  // The bytes read_binary of this build reads, with the triangulations of the
  // faces when `triangles`.
  std::string write_binary(bool triangles) const;
  static Shape read_binary(const char *bytes, size_t size);

  FilletBuilder fillet() const;
  ChamferBuilder chamfer() const;
  Shape fuse(const Shape &other) const;
  Shape subtract(const Shape &other) const;
  Shape intersect(const Shape &other) const;
  // What both shapes share. Like every boolean it may write into both shapes.
  Shape common(const Shape &other) const;
  static Shape cylinder(const occara::geom::PlaneAxis &axis,
                        double radius, double height);
  static Shape cone(const occara::geom::PlaneAxis &axis, double radius1,
                    double radius2, double height);
  // The solid of flat faces with straight edges between shared corners.
  // `planes` holds a point and the outward normal of each face, `loops` for
  // each face the number of its loops and for each loop the number of its
  // corners and their indices, and `shells` the number of faces of each shell,
  // the outer one first.
  static Shape planar_solid(const std::vector<gp_Pnt> &corners,
                            const std::vector<double> &tolerances,
                            const std::vector<gp_Pln> &planes,
                            const std::vector<std::uint32_t> &loops,
                            const std::vector<std::uint32_t> &shells);
  Mesh mesh() const;
  MappedMesh mesh_mapped(double deflection, bool with_normals) const;
  void triangulate(double deflection) const;
  bool triangulate_bounded(double deflection) const;
  PlannedMesh triangulate_exact(double deflection, double most) const;
  bool triangulated(double deflection) const;
  // Whether the triangles of every face, made on a copy at `deflection`, end at the edges of the face and nowhere else.
  bool meshes_to_edges(double deflection) const;
  ShapeType shape_type() const;
  bool is_null() const;
  bool is_closed() const;
  double volume() const;
  // Area, volume and center of the volume in `out`.
  void measures(double *out) const;
  bool has_two_sided_face(double step, const Shape *before) const;
  double area() const;
  bool bounding_box(double *out) const;
  bool enclosing_box(double *out) const;
  // `false` without a solution, also once `stop`, when given, ended the search.
  bool distance(const Shape &other, double *out,
                const StopSignal *stop = nullptr) const;
  // As distance, but infinite when farther than the small `reach`, which is told much sooner.
  bool distance_within(const Shape &other, double reach, double *out) const;
  bool exact_box(double *out) const;
  bool has_freeform_face() const;
  // As distance, but finds the closest spot of freeform faces too and writes last what they are at
  // least apart. Meshes both shapes.
  bool closest(const Shape &other, double *out) const;
  ShapeList solids() const;
  ShapeList children() const;

  bool is_same(const Shape &other) const;
  bool is_equal(const Shape &other) const;
  // This shape without `other`, then `other` without this shape, cut from one
  // intersection. Empty when either cut fails. Solids holding material both
  // shapes have are left out: the kernel can keep the whole of a freeform body.
  ShapeList differences(const Shape &other) const;
  // Whether `cuts` hold each face of this shape that lies on no surface of
  // `before`, its area within the share `tolerance`. False without such a face.
  bool new_faces_bound(const Shape &before, const ShapeList &cuts,
                       double tolerance) const;
  bool is_smooth_edge(const Edge &edge) const;
  ShapeList smooth_edges() const;

  static Shape from_face(const Face &face);
  // The solid inside `faces`, which share their edges. Throws when they leave an opening.
  static Shape solid_of_faces(const ShapeList &faces);
  static Shape from_edge(const Edge &edge);
  static Shape from_vertex(const Vertex &vertex);
  // Downcasts are only valid after checking shape_type().
  Face as_face() const;
  Edge as_edge() const;
  Wire as_wire() const;
  Vertex as_vertex() const;
};

struct Edge {
  TopoDS_Edge edge;

  static Edge from_curve(const occara::geom::TrimmedCurve &curve);
  // Cubic Bezier pieces joined end to end, 3 * `count` + 1 control points as x, y, z and the
  // parameter length of each piece.
  static Edge from_cubics(const double *controls, const double *spans, size_t count);
  // The ellipse around a center through the ends of two axes at right angles, nine numbers in `places`,
  // between two angles before it is squeezed from a circle, 0 at the first end.
  static Edge from_ellipse(const double *places, double from, double to);
  Edge clone() const;
  static Edge from_2d_curve(const occara::geom::Curve2D &curve,
                            const occara::geom::Surface &surface);

  geom::Point centroid() const;
  double length() const;
  // The length summed in ever shorter stretches until it settles.
  double settled_length() const;
  // Centroid then length in `out`, from one integration.
  void centroid_and_length(double *out) const;
  void endpoints(Vertex &first, Vertex &last) const;
  // Start and end the way this edge is oriented, as x, y, z in `out`.
  bool ends(double *out) const;
  // Per end the point, the unit direction the curve runs in there and the vertex tolerance.
  bool curve_ends(double *out) const;
  bool is_line() const;
  bool circle_axis(geom::Axis &axis) const;
  bool circle_radius(double &radius) const;
  // The center and the ends of two axes of a circle or an ellipse in `places`, `false` for other curves.
  bool ellipse_axes(double *places) const;
  // Curve kind (0 other, 1 line, 2 circle) with its direction or axis and radius in `out`.
  int32_t curve_type(double *out) const;
  // `count` points evenly spaced in the curve's parameter, as x, y, z in `out`.
  bool sample(double *out, size_t count) const;
  // The stretch of the edge between two lengths from the curve's first end. Past either end it
  // runs on around a periodic curve. False where the curve has no such stretch.
  bool part(double from, double to, Edge &out) const;
  // The lengths from the curve's first end at which it crosses the plane.
  std::vector<double> crossings(const geom::Point &origin, const geom::Direction &normal) const;
  // Endpoints of chords within gap, empty for a curve other than a spline or Bezier and one that can't be split.
  std::vector<double> spline_chords(double gap) const;
  // Cubic Bezier pieces within `gap` of the edge from its curve's first parameter to its last, each as
  // four control points and the parameter it takes. Empty for an edge without a curve.
  std::vector<double> cubics(double gap) const;
};

// Iterators deduplicate with a seen-set: TopExp_Explorer visits shared
// subshapes once per owner (a box edge borders two faces).
struct EdgeIterator {
  std::shared_ptr<TopExp_Explorer> explorer;
  std::shared_ptr<NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher>> seen;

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
  double area() const;
  // Centroid then area in `out`, from one integration.
  void centroid_and_area(double *out) const;
  bool contains_point(const geom::Point &point) const;
  bool is_reversed() const;
  // The triangles of its triangulation, 0 without one.
  size_t triangle_count() const;
  bool cylinder_radius(double &radius) const;
  // The axis of a cylindrical or conical face through the middle of the face's extent along it.
  bool revolution_axis(geom::Axis &axis) const;
  // The axis points at the face's ends along the axis, then 1 when its outward normal points away from the axis.
  bool cylinder_span(double *out) const;
  // The surface of this face as far as it can pass through `around`, false
  // for an empty `around`.
  bool whole_surface(const Shape &around, Face &whole) const;
  // The center of a spherical face, the directions of its surface's own Z and X axes, then 1 when its outward normal
  // points away from the center.
  bool sphere_axes(double *out) const;
  bool outer_wire(Wire &wire) const;
  // The centroid of the area inside the outer loop, read without writing into the face.
  bool outer_centroid(geom::Point &centroid) const;
  bool normal_at(const geom::Point &point, geom::Direction &normal) const;
  double tightest_radius(bool outward) const;
  // The ends of `edge` in the order the face's boundary runs through it, as
  // start then end coordinates in `out`.
  bool edge_ends(const Edge &edge, double *out) const;
  // The direction the face's boundary runs along `edge` at its vertex `vertex`, in `out`.
  bool edge_tangent(const Edge &edge, const Vertex &vertex, double *out) const;
  // `per` points of the edge's curve for each segment of its polyline on this face, then the
  // last point. Empty when the face holds no such polyline.
  std::vector<double> edge_curve_points(const Edge &edge, std::size_t per) const;
  // Whether the face lies on both sides of `edge`, like a cylinder along its seam.
  bool is_seam(const Edge &edge) const;
  // Surface kind (0 other, 1 plane, 2 cylinder, 3 cone, 4 sphere, 5 torus) with
  // its outward normal or axis and radii or half angle in `out`.
  int32_t surface_type(double *out) const;
  // Whether the face lies on a B-spline or Bezier surface.
  bool is_spline() const;
};

struct FaceIterator {
  std::shared_ptr<TopExp_Explorer> explorer;
  std::shared_ptr<NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher>> seen;

  static FaceIterator create(const Shape &shape);
  FaceIterator clone() const;

  bool more() const;
  Face next();
};

struct VertexIterator {
  std::shared_ptr<TopExp_Explorer> explorer;
  std::shared_ptr<NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher>> seen;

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
  void build_curves_3d();
};

struct WireBuilder {
  BRepBuilderAPI_MakeWire make_wire;

  void add_edge(const occara::shape::Edge &edge);
  void add_wire(const occara::shape::Wire &wire);
};

struct Loft {
  BRepOffsetAPI_ThruSections loft;
  NCollection_Sequence<TopoDS_Shape> sections{};
  bool compatible = true;
  // Matches sections that face far apart along the way through them.
  bool along_turns = false;
  // The edges of each wire with what they were cut into, empty when the kernel matched them itself.
  NCollection_DataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher> matched{};

  static Loft create_solid();

  void add_wire(const Wire &wire);
  void add_vertex(const Vertex &vertex);
  void ensure_wire_compatibility(bool check);
  void follow_turns(bool follow);
  void match_wires();
  Shape build();
  ShapeList generated(const Shape &sub) const;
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
  std::vector<Shape> shapes;
};

// Wraps a BRepBuilderAPI_MakeShape so callers can query, per input subshape,
// what it became. shape() throws when the algorithm did not finish.
struct ShapeOperation {
  std::unique_ptr<BRepBuilderAPI_MakeShape> maker;
  // The subshapes of a copied shape, which `copied` maps without throwing.
  std::shared_ptr<NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher>> copied_subshapes;

  static ShapeOperation fuse(const Shape &a, const Shape &b);
  static ShapeOperation subtract(const Shape &a, const Shape &b);
  static ShapeOperation intersect(const Shape &a, const Shape &b);
  // A positive `fuzzy` treats gaps and overlaps up to that size as touching.
  static ShapeOperation fuse_all(const Shape &a, const ShapeList &tools,
                                 double fuzzy = 0.0);
  // The other booleans may raise tolerances in the shapes they are given.
  static ShapeOperation fuse_all_intact(const Shape &a, const ShapeList &tools,
                                        double fuzzy);
  static ShapeOperation subtract_all(const Shape &a, const ShapeList &tools,
                                     double fuzzy = 0.0);
  static ShapeOperation intersect_all(const Shape &a, const ShapeList &tools,
                                      double fuzzy = 0.0);
  static ShapeOperation split(const Shape &a, const ShapeList &tools);
  // `solid` with all its faces moved out by `distance`, sharp edges staying sharp.
  static ShapeOperation grow(const Shape &solid, double distance, const Growth &how, const StopCheck &stop);
  // `solid` without `faces`, the faces around them grown back together.
  static ShapeOperation remove_faces(const Shape &solid, const ShapeList &faces);
  // The faces `remove_faces` left in the solid. Empty for other makers.
  ShapeList unremoved_faces() const;
  // `solid` with `faces` moved along their outward normals, the faces around them following.
  static ShapeOperation offset_faces(const Shape &solid, const ShapeList &faces,
                                     double distance);
  // The same, but only `faces` and the ones that touch them go through the kernel, and the rest stays the object it was.
  static ShapeOperation offset_patch(const Shape &solid, const ShapeList &faces, double distance);
  // The same as `offset_faces`, but every face that spans more than half a turn goes through the kernel in pieces.
  static ShapeOperation offset_split(const Shape &solid, const ShapeList &faces, double distance);
  // The solid between connected `faces` and the same faces moved by `thickness` along their normals.
  static ShapeOperation thicken(const ShapeList &faces, double thickness);
  // The flat `face`, which has no holes, with its outline moved outward in its plane.
  static ShapeOperation offset_outline(const Face &face, double distance);
  // `solid` with a ridge on the wall that runs `down` from each of `edges`, given by 13 numbers:
  // where it starts, its middle and its end, how much longer it is at both, the depths it covers
  // between, and its height. Generated from an edge are six faces for each of its ridges: the
  // slope next to the edge, the crest, the other slope, the two ends, and the piece of the wall
  // it stands on, which is not part of the result.
  static ShapeOperation ridges(const Shape &solid, const ShapeList &edges,
                               const occara::geom::Vector &down,
                               const std::vector<double> &numbers);
  // `solid` with `faces` moved along `axis` by `amount`, or turned about it by that angle, the faces around them
  // following on the surface they have.
  static ShapeOperation move_faces(const Shape &solid, const ShapeList &faces, const occara::geom::Axis &axis,
                                   double amount, bool turns);
  static ShapeOperation extrude(const Face &face,
                                const occara::geom::Vector &vector);
  static ShapeOperation revolve(const Face &face, const occara::geom::Axis &axis,
                                double angle);
  static ShapeOperation pipe(const Face &profile, const Wire &spine);
  // Transformed copy of the shape, with per-subshape history.
  static ShapeOperation
  transform(const Shape &shape, const occara::geom::Transformation &transformation);
  // The shape moved by a rigid transformation, sharing its geometry and
  // triangulation, with per-subshape history.
  static ShapeOperation
  moved(const Shape &shape, const occara::geom::Transformation &transformation);
  // Copy of the shape with its own geometry and no triangulation.
  static ShapeOperation copy(const Shape &shape);
  // The copy of `sub`, a subshape of a copied shape, oriented like it.
  // Null for other makers.
  Shape copied(const Shape &sub) const;
  // Pipe-only two-argument history: faces swept from a profile subshape
  // along a spine subshape. Empty for other makers.
  ShapeList generated_pipe(const Shape &spine_sub,
                           const Shape &profile_sub) const;

  Shape shape() const;
  bool is_done() const;
  // Caps of a prism, revolution or pipe, null Shape for other makers.
  Shape first_shape() const;
  Shape last_shape() const;
};

// Copies of shapes and their sub shapes that share the geometry. Unlike `ShapeOperation::copy` the edges
// keep every curve they carry, also those on surfaces of no face in the shape.
class TopologyCopy {
  NCollection_DataMap<TopoDS_Shape, TopoDS_Shape, TopTools_ShapeMapHasher> copies;
  NCollection_DataMap<TopoDS_Shape, occ::handle<TopoDS_TShape>, TopTools_ShapeMapHasher> places;
  bool apart = false;

  TopoDS_Shape key(const TopoDS_Shape &sub) const;

public:
  TopologyCopy() = default;
  // With `apart` a subshape the shape holds at several locations, as the two ends of a prism, gets a copy for each.
  explicit TopologyCopy(bool apart) : apart(apart) {}

  TopoDS_Shape add(const TopoDS_Shape &shape);
  // Makes `add` put its copy of the face, edge or corner `sub` into `place`, a new one of its kind.
  void place(const TopoDS_Shape &sub, const occ::handle<TopoDS_TShape> &place);
  // Makes `add` take the originals for what `other` copied from them.
  void undo(const TopologyCopy &other);
  // What `add` made of a shape it got or found in one, null for any other.
  TopoDS_Shape copied(const TopoDS_Shape &sub) const;
};

// The volume between `origin` and `face`, taken forward, and the sum of the normals of `face`, as right as
// `Shape::measures`.
void measure_face(const TopoDS_Face &face, const gp_XYZ &origin, double &volume, gp_XYZ &normals);

// Volumes of shapes summed from what each of their faces adds, which is measured once per face.
class FaceVolumes {
  // An edge of a face with the curves the face is measured along.
  struct Side {
    TopoDS_Shape edge;
    Handle(Standard_Transient) curve, other;
    double first, last;

    bool operator==(const Side &side) const;
  };
  // What a face adds to a volume measured from `origin`. It changes linearly with that point, by `area`,
  // the sum of the face's normals, so it holds for shapes measured from other points.
  struct Share {
    Handle(Geom_Surface) surface;
    TopLoc_Location location;
    std::vector<Side> sides;
    gp_XYZ origin;
    double volume;
    gp_XYZ area;
    // The sum of the vertices, whose middle a body is measured from.
    gp_XYZ vertices;
    int vertex_count;
  };
  NCollection_DataMap<TopoDS_Shape, Share, TopTools_ShapeMapHasher> shares;

  static std::vector<Side> sides_of(const TopoDS_Face &face);
  static bool measure(const TopoDS_Face &face, Share &share);
  const Share *share_of(const TopoDS_Face &face);

public:
  // The volume `Shape::measures` gives, or `Shape::volume` where a face can't be measured alone.
  double volume(const TopoDS_Shape &shape);
};

// A shape with neighboring faces and edges on one surface or curve merged.
// create() throws when the merge gives no shape.
struct SameDomainUnion {
  TopoDS_Shape input;
  TopoDS_Shape result;
  // The copy the merge ran on, which `history` starts from, and the way back to the shape's own
  // faces and edges, null when nothing merged.
  std::shared_ptr<TopologyCopy> copy;
  Handle(BRepTools_History) history;
  std::shared_ptr<TopologyCopy> back;
  // An edge or vertex of the shape that bounds a merged face, without and with what the merge wrote into it.
  struct Shared {
    struct State {
      double tolerance;
      NCollection_List<Handle(BRep_CurveRepresentation)> curves;
      bool modified, checked;
    };
    TopoDS_Shape sub;
    State before, merged;

    static State state_of(const TopoDS_Shape &sub);
    void put(const State &state) const;
  };
  std::vector<Shared> shared;

  static SameDomainUnion create(const Shape &shape);

  // Whether the kernel's checks pass the shape and refuse what the merge made of it.
  bool is_refused(FaceVolumes &volumes) const;
  // Takes back what the merge wrote into the shape's edges and vertices, or writes it again.
  void put(bool merged) const;

  ShapeList made(const NCollection_List<TopoDS_Shape> &merged) const;
  ShapeList modified(const Shape &sub) const;
  ShapeList generated(const Shape &sub) const;
  bool is_deleted(const Shape &sub) const;
};

// The tolerances, flags, points and curves of the vertices, edges and faces of a shape.
struct ShapeState {
  struct VertexState {
    Handle(BRep_TVertex) vertex;
    gp_Pnt point;
    double tolerance;
    NCollection_List<Handle(BRep_PointRepresentation)> points;
    std::vector<double> parameters;
  };
  struct EdgeState {
    Handle(BRep_TEdge) edge;
    double tolerance;
    bool same_parameter;
    bool same_range;
    NCollection_List<Handle(BRep_CurveRepresentation)> curves;
  };
  struct FaceState {
    Handle(BRep_TFace) face;
    double tolerance;
  };
  std::vector<VertexState> vertices;
  std::vector<EdgeState> edges;
  std::vector<FaceState> faces;

  static ShapeState create(const Shape &shape);
  void restore() const;
};

// Throws StdFail_NotDone naming the algorithm and the errors it reported.
[[noreturn]] void throw_not_done(const BRepBuilderAPI_MakeShape &maker);

// Whether every corner of `shape` lies nearer than what OCCT takes for infinite. A boolean of shapes
// farther out squares lengths past what a number holds and can crash.
bool is_within_reach(const TopoDS_Shape &shape);

// The edge `maker` built, throwing why when it built none.
Edge edge_of(BRepBuilderAPI_MakeEdge &maker);

// History of a modeling algorithm, empty until the maker succeeded.
ShapeList modified(const BRepBuilderAPI_MakeShape *maker, const Shape &sub);
ShapeList generated(const BRepBuilderAPI_MakeShape *maker, const Shape &sub);
bool is_deleted(const BRepBuilderAPI_MakeShape *maker, const Shape &sub);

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
  std::vector<double> vertices;    // x, y, z per vertex
  std::vector<float> normals;      // outward normal per vertex when requested
  std::vector<size_t> indices;     // triangle list into vertices
  std::vector<size_t> face_starts; // per face: first index into `indices`
  std::vector<size_t> face_counts; // per face: number of indices (multiple of 3)
  std::vector<double> edge_points; // concatenated polyline points, x, y, z each
  std::vector<size_t> edge_starts; // per edge: first point in edge_points
  std::vector<size_t> edge_counts; // per edge: number of points
};

// Whether `edge`, where a moved face meets a still one, keeps its curve when `moved` goes along `axis` by `amount` or
// turns about it: the curve slides along the still face, or the moved face slides along the curve.
bool edge_follows(const Edge &edge, const Face &moved, const Face &still, const geom::Axis &axis, double amount,
                  bool turns);
// Whether `face` stays on its own surface when moved so.
bool face_slides(const Face &face, const geom::Axis &axis, double amount, bool turns);

} // namespace occara::shape
