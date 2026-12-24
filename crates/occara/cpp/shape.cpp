#include "shape.hpp"
#include "failure.hpp"
#include "BRepAlgoAPI_Common.hxx"
#include "BRepBuilderAPI_Copy.hxx"
#include "BRepAlgoAPI_Cut.hxx"
#include "BRepAlgoAPI_Fuse.hxx"
#include "BRepAlgoAPI_Splitter.hxx"
#include <BOPAlgo_PaveFiller.hxx>
#include <BRepAlgoAPI_Algo.hxx>
#include "BRepPrimAPI_MakeCone.hxx"
#include "BRepPrimAPI_MakeCylinder.hxx"
#include <BRepBndLib.hxx>
#include <BRepGProp.hxx>
#include <BRepTools.hxx>
#include <BRepTopAdaptor_FClass2d.hxx>
#include <gp_Pnt2d.hxx>
#include <Geom2d_BSplineCurve.hxx>
#include <Geom2d_Line.hxx>
#include <GeomAPI_ProjectPointOnCurve.hxx>
#include <GeomAPI_ProjectPointOnSurf.hxx>
#include <GeomConvert_ApproxCurve.hxx>
#include <GeomFill.hxx>
#include <GeomLib.hxx>
#include <GeomLProp_SLProps.hxx>
#include <IntCurvesFace_ShapeIntersector.hxx>
#include <Precision.hxx>
#include <Bnd_Box.hxx>
#include <BRepLib.hxx>
#include <BRepLib_CheckCurveOnSurface.hxx>
#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepExtrema_DistShapeShape.hxx>
#include <BRepOffsetAPI_MakeOffset.hxx>
#include <BRepOffset_MakeOffset.hxx>
#include <ShapeFix_Shell.hxx>
#include <BRepClass_FaceClassifier.hxx>
#include <ChFi3d.hxx>
#include <GCPnts_TangentialDeflection.hxx>
#include <GProp_GProps.hxx>
#include <Extrema_ExtCC.hxx>
#include <Extrema_POnCurv.hxx>
#include <GeomAdaptor_Curve.hxx>
#include <Geom_BSplineCurve.hxx>
#include <Geom_Circle.hxx>
#include <Geom_ConicalSurface.hxx>
#include <Geom_Curve.hxx>
#include <Geom_CylindricalSurface.hxx>
#include <Geom_Line.hxx>
#include <Geom_OffsetCurve.hxx>
#include <Geom_Plane.hxx>
#include <Geom_Surface.hxx>
#include <Geom_TrimmedCurve.hxx>
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <gp_Lin.hxx>
#include <Poly_PolygonOnTriangulation.hxx>
#include <Poly_Triangulation.hxx>
#include <Poly_TriangulationParameters.hxx>
#include <TopExp.hxx>
#include <Standard_ConstructionError.hxx>
#include <Standard_Failure.hxx>
#include <Standard_NullObject.hxx>
#include <StdFail_NotDone.hxx>
#include <NCollection_Array1.hxx>
#include <TopoDS_Iterator.hxx>
#include <NCollection_DataMap.hxx>
#include <NCollection_IndexedDataMap.hxx>
#include <NCollection_List.hxx>
#include <TopTools_ShapeMapHasher.hxx>
#include <algorithm>
#include <array>
#include <cmath>
#include <iterator>
#include <memory>
#include <sstream>
#include <string>

namespace occara::shape {

namespace {
// Advance past subshapes already returned by this iterator. Since every subshape before the
// explorer's position was returned or skipped, a fresh explorer skipping them lands where it is.
void skip_seen(TopExp_Explorer &explorer, const NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher> &seen) {
  while (explorer.More() && seen.Contains(explorer.Current())) {
    explorer.Next();
  }
}

void push_point(std::vector<double> &points, const gp_Pnt &point) {
  points.push_back(point.X());
  points.push_back(point.Y());
  points.push_back(point.Z());
}

Shape built_shape(BRepBuilderAPI_MakeShape &maker) {
  maker.Build();
  if (!maker.IsDone()) {
    throw_not_done(maker);
  }
  if (maker.Shape().IsNull()) {
    throw StdFail_NotDone((type_name(typeid(maker)) + " built no shape").c_str());
  }
  return Shape{maker.Shape()};
}

const char *edge_error(BRepBuilderAPI_EdgeError error) {
  switch (error) {
  case BRepBuilderAPI_PointProjectionFailed:
    return "an end point does not lie on the curve";
  case BRepBuilderAPI_ParameterOutOfRange:
    return "an end parameter lies outside the curve";
  case BRepBuilderAPI_DifferentPointsOnClosedCurve:
    return "a closed curve got two different end points";
  case BRepBuilderAPI_PointWithInfiniteParameter:
    return "an end point lies at an infinite parameter";
  case BRepBuilderAPI_DifferentsPointAndParameter:
    return "an end point does not match its parameter";
  case BRepBuilderAPI_LineThroughIdenticPoints:
    return "the curve is shorter than the tolerance";
  default:
    return "it reported no reason";
  }
}

const char *wire_error(BRepBuilderAPI_WireError error) {
  switch (error) {
  case BRepBuilderAPI_EmptyWire:
    return "it has no edges";
  case BRepBuilderAPI_DisconnectedWire:
    return "its edges do not connect";
  case BRepBuilderAPI_NonManifoldWire:
    return "more than two of its edges meet at a vertex";
  default:
    return "it reported no reason";
  }
}

// Repeats BRepPrimAPI_MakeRevol::CheckValidity step by step. Its IsIntersect reads extremum points that
// Extrema_ExtCC stores none of for a curve parallel to the axis, through a range check OCCT's Release
// build drops, so this throws where it would read them and stops where it finds an edge crossing the axis.
void check_revolvable(const TopoDS_Face &face, const gp_Ax1 &axis) {
  BRepLib::BuildCurves3d(face);
  const gp_Lin along(axis);
  const GeomAdaptor_Curve line(new Geom_Line(along));
  for (TopExp_Explorer it(face, TopAbs_EDGE); it.More(); it.Next()) {
    const TopoDS_Edge &edge = TopoDS::Edge(it.Current());
    if (BRep_Tool::Degenerated(edge)) {
      continue;
    }
    TopLoc_Location location;
    double first = 0.0;
    double last = 0.0;
    Handle(Geom_Curve) curve = BRep_Tool::Curve(edge, location, first, last);
    if (curve.IsNull()) {
      throw Standard_NullObject("BRepPrimAPI_MakeRevol: a profile edge has no 3D curve");
    }
    curve = new Geom_TrimmedCurve(Handle(Geom_Curve)::DownCast(curve->Copy()), first, last);
    curve->Transform(location.Transformation());
    const GeomAdaptor_Curve adaptor(curve, first, last);
    int ratio = 1;
    double distance = 0.0;
    do {
      distance = along.Distance(adaptor.Value(first + (last - first) / ratio));
      ratio++;
    } while (distance < Precision::Confusion() && ratio < 100);
    if (ratio >= 100) {
      continue;
    }
    if (adaptor.GetType() == GeomAbs_Circle) {
      const gp_Circ circle = adaptor.Circle();
      const double reach = circle.Radius() - Precision::Confusion();
      if (along.SquareDistance(circle.Location()) > reach * reach) {
        continue;
      }
    }
    const double tolerance = adaptor.Resolution(Precision::Confusion());
    Extrema_ExtCC extrema(adaptor, line);
    extrema.Perform();
    if (!extrema.IsDone()) {
      continue;
    }
    for (int i = 1; i <= extrema.NbExt(); i++) {
      if (extrema.SquareDistance(i) > Precision::SquareConfusion()) {
        continue;
      }
      if (extrema.IsParallel()) {
        throw Standard_ConstructionError(
            "BRepPrimAPI_MakeRevol: a profile edge runs along the axis at the tolerance distance");
      }
      Extrema_POnCurv on_edge;
      Extrema_POnCurv on_axis;
      extrema.Points(i, on_edge, on_axis);
      if (first + tolerance < on_edge.Parameter() && on_edge.Parameter() < last - tolerance) {
        return;
      }
    }
  }
}

ShapeList list_of(const NCollection_List<TopoDS_Shape> &shapes) {
  ShapeList list;
  for (const TopoDS_Shape &shape : shapes) {
    list.shapes.push_back(Shape{shape});
  }
  return list;
}
} // namespace

void throw_not_done(const BRepBuilderAPI_MakeShape &maker) {
  std::string message = type_name(typeid(maker)) + " did not finish";
  const auto *algorithm = dynamic_cast<const BRepAlgoAPI_Algo *>(&maker);
  if (algorithm != nullptr && algorithm->HasErrors()) {
    std::ostringstream errors;
    algorithm->DumpErrors(errors);
    std::string dumped = errors.str();
    for (char &c : dumped) {
      if (c == '\n') {
        c = ' ';
      }
    }
    message += ": " + dumped;
  }
  throw StdFail_NotDone(message.c_str());
}

Edge edge_of(BRepBuilderAPI_MakeEdge &maker) {
  if (!maker.IsDone()) {
    throw StdFail_NotDone(
        (std::string("BRepBuilderAPI_MakeEdge failed: ") + edge_error(maker.Error())).c_str());
  }
  return Edge{maker.Edge()};
}

// Vertex

Vertex Vertex::create(const geom::Point &point) {
  return Vertex{BRepBuilderAPI_MakeVertex(point.point)};
}

Vertex Vertex::clone() const { return *this; }

geom::Point Vertex::point() const {
  return geom::Point{BRep_Tool::Pnt(vertex)};
}

// FilletBuilder

FilletBuilder FilletBuilder::clone() const { return *this; }

void FilletBuilder::add_edge(double radius, const Edge &edge) {
  make_fillet.Add(radius, edge.edge);
}

Shape FilletBuilder::build() { return built_shape(make_fillet); }

// ChamferBuilder

ChamferBuilder ChamferBuilder::clone() const { return *this; }

void ChamferBuilder::add_edge(double distance, const Edge &edge) {
  make_chamfer.Add(distance, edge.edge);
}

Shape ChamferBuilder::build() { return built_shape(make_chamfer); }

// ShellBuilder

ShellBuilder ShellBuilder::create(const Shape &shape) {
  ShellBuilder builder;
  builder.shape = shape.shape;
  return builder;
}

ShellBuilder ShellBuilder::clone() const { return *this; }

void ShellBuilder::add_face_to_remove(const Face &face) {
  faces_to_remove.Append(face.face);
}

void ShellBuilder::set_offset(double offset) { this->offset = offset; }

void ShellBuilder::set_tolerance(double tolerance) {
  this->tolerance = tolerance;
}

void ShellBuilder::set_intersect_all(bool intersect_all) {
  this->intersect_all = intersect_all;
}

void ShellBuilder::set_sharp_joins(bool sharp_joins) {
  this->sharp_joins = sharp_joins;
}

Shape ShellBuilder::build() {
  maker = std::make_shared<BRepOffsetAPI_MakeThickSolid>();
  maker->MakeThickSolidByJoin(shape, faces_to_remove, offset, tolerance,
                              BRepOffset_Skin, intersect_all, false,
                              sharp_joins ? GeomAbs_Intersection
                                          : GeomAbs_Arc);
  return built_shape(*maker);
}

// Shape

Shape Shape::clone() const { return *this; }

Shape Shape::deep_copy() const {
  BRepBuilderAPI_Copy copy(shape, true, false);
  return built_shape(copy);
}

FilletBuilder Shape::fillet() const {
  return FilletBuilder{BRepFilletAPI_MakeFillet(shape)};
}

ChamferBuilder Shape::chamfer() const {
  return ChamferBuilder{BRepFilletAPI_MakeChamfer(shape)};
}

Shape Shape::fuse(const Shape &other) const {
  return ShapeOperation::fuse(*this, other).shape();
}

Shape Shape::subtract(const Shape &other) const {
  return ShapeOperation::subtract(*this, other).shape();
}

Shape Shape::intersect(const Shape &other) const {
  return ShapeOperation::intersect(*this, other).shape();
}

Shape Shape::common(const Shape &other) const {
  NCollection_List<TopoDS_Shape> arguments;
  for (TopExp_Explorer explorer(shape, TopAbs_SOLID); explorer.More();
       explorer.Next()) {
    arguments.Append(explorer.Current());
  }
  NCollection_List<TopoDS_Shape> tools;
  for (TopExp_Explorer explorer(other.shape, TopAbs_SOLID); explorer.More();
       explorer.Next()) {
    tools.Append(explorer.Current());
  }
  BRepAlgoAPI_Common common;
  common.SetArguments(arguments);
  common.SetTools(tools);
  return built_shape(common);
}

Shape Shape::cylinder(const occara::geom::PlaneAxis &axis, double radius,
                      double height) {
  BRepPrimAPI_MakeCylinder cylinder(axis.axis, radius, height);
  return built_shape(cylinder);
}

Shape Shape::cone(const occara::geom::PlaneAxis &axis, double radius1,
                  double radius2, double height) {
  BRepPrimAPI_MakeCone cone(axis.axis, radius1, radius2, height);
  return built_shape(cone);
}

Mesh Shape::mesh() const {
  // FIXME: this implementation is a proof of concept and needs improvements
  // For a better implementation, see
  // crates/opencascade-sys/occt_source/samples/mfc/standard/01_Geometry/src/GeometryDoc.cpp
  triangulate(0.01);

  // Collect vertices and indices
  std::vector<geom::Point> vertices;
  std::vector<size_t> indices;

  TopExp_Explorer faceExplorer(shape, TopAbs_FACE);
  for (; faceExplorer.More(); faceExplorer.Next()) {
    TopoDS_Face face = TopoDS::Face(faceExplorer.Current());
    TopLoc_Location loc;
    Handle(Poly_Triangulation) triangulation =
        BRep_Tool::Triangulation(face, loc);

    if (triangulation.IsNull()) {
      continue;
    }

    // Collect triangle indices
    for (int i = 1; i <= triangulation->NbTriangles(); ++i) {
      int n1, n2, n3;
      triangulation->Triangle(i).Get(n1, n2, n3);
      auto p1 = triangulation->Node(n1).Transformed(loc.Transformation());
      auto p2 = triangulation->Node(n2).Transformed(loc.Transformation());
      auto p3 = triangulation->Node(n3).Transformed(loc.Transformation());
      vertices.push_back(geom::Point::create(p1.X(), p1.Y(), p1.Z()));
      indices.push_back(vertices.size() - 1);
      vertices.push_back(geom::Point::create(p2.X(), p2.Y(), p2.Z()));
      indices.push_back(vertices.size() - 1);
      vertices.push_back(geom::Point::create(p3.X(), p3.Y(), p3.Z()));
      indices.push_back(vertices.size() - 1);
    }
  }

  return Mesh{
      indices,
      vertices,
  };
}

namespace {
IMeshTools_Parameters mapped_parameters(double deflection) {
  IMeshTools_Parameters meshParams;
  meshParams.Deflection = deflection;
  meshParams.Angle = 0.5;
  meshParams.Relative = false;
  meshParams.InParallel = true;
  meshParams.MinSize = Precision::Confusion();
  meshParams.InternalVerticesMode = true;
  meshParams.ControlSurfaceDeflection = true;
  return meshParams;
}

// Whether every face holds a triangulation made at `deflection` or finer.
bool holds_triangulation(const TopoDS_Shape &shape, double deflection) {
  for (TopExp_Explorer it(shape, TopAbs_FACE); it.More(); it.Next()) {
    TopLoc_Location loc;
    const Handle(Poly_Triangulation) &triangulation =
        BRep_Tool::Triangulation(TopoDS::Face(it.Current()), loc);
    if (triangulation.IsNull()) {
      return false;
    }
    const Handle(Poly_TriangulationParameters) &made = triangulation->Parameters();
    if (made.IsNull() || !made->HasDeflection() || made->Deflection() > deflection) {
      return false;
    }
  }
  return true;
}

// A triangulation without triangles that a mesher run at `deflection` or a coarser one keeps.
// Its one node, a point of the face's surface, lets the binary reader read it back.
Handle(Poly_Triangulation) left_out(const TopoDS_Face &face, double deflection) {
  TopLoc_Location loc;
  const Handle(Geom_Surface) &surface = BRep_Tool::Surface(face, loc);
  double u0, u1, v0, v1;
  BRepTools::UVBounds(face, u0, u1, v0, v1);
  const Handle(Poly_Triangulation) empty = new Poly_Triangulation(1, 0, false);
  empty->SetNode(1, surface.IsNull() ? gp_Pnt() : surface->Value((u0 + u1) / 2, (v0 + v1) / 2));
  empty->Deflection(deflection);
  empty->Parameters(new Poly_TriangulationParameters(deflection));
  return empty;
}

// Meshes `shape` and marks the faces it leaves out, since meshing one again can hang the kernel.
void mesh_faces(const TopoDS_Shape &shape, double deflection) {
  BRepMesh_IncrementalMesh mesher(shape, mapped_parameters(deflection));
  const BRep_Builder builder;
  for (TopExp_Explorer it(shape, TopAbs_FACE); it.More(); it.Next()) {
    const TopoDS_Face &face = TopoDS::Face(it.Current());
    TopLoc_Location loc;
    if (BRep_Tool::Triangulation(face, loc).IsNull()) {
      builder.UpdateFace(face, left_out(face, deflection));
    }
  }
}

// Keep the triangulation read-only: instances and other threads share it.
void append_normals(std::vector<float> &normals, const TopoDS_Face &face,
                    const Poly_Triangulation &mesh, bool reversed) {
  TopLoc_Location location;
  const Handle(Geom_Surface) &surface = BRep_Tool::Surface(face, location);
  const size_t start = normals.size();
  normals.resize(start + 3 * static_cast<size_t>(mesh.NbNodes()));
  if (surface.IsNull() || !mesh.HasUVNodes()) {
    return;
  }
  for (int i = 1; i <= mesh.NbNodes(); ++i) {
    gp_Dir normal;
    try {
      if (GeomLib::NormEstim(surface, mesh.UVNode(i), Precision::Confusion(),
                             normal) >= 2) {
        continue;
      }
    } catch (const Standard_Failure &) {
      // A singular surface can still draw with its triangle normal.
      continue;
    }
    normal.Transform(location.Transformation());
    if (reversed) {
      normal.Reverse();
    }
    if (std::isfinite(normal.XYZ().SquareModulus())) {
      const size_t offset = start + 3 * static_cast<size_t>(i - 1);
      normals[offset] = static_cast<float>(normal.X());
      normals[offset + 1] = static_cast<float>(normal.Y());
      normals[offset + 2] = static_cast<float>(normal.Z());
    }
  }
}
} // namespace

void Shape::triangulate(double deflection) const {
  if (!holds_triangulation(shape, deflection)) {
    mesh_faces(shape, deflection);
  }
}

bool Shape::triangulated(double deflection) const {
  return holds_triangulation(shape, deflection);
}

MappedMesh Shape::mesh_mapped(double deflection, bool with_normals) const {
  triangulate(deflection);

  MappedMesh result;

  // Reuse the iterator structs so span order matches faces()/edges() exactly.
  for (FaceIterator it = FaceIterator::create(*this); it.more();) {
    const Face face = it.next();
    const size_t start = result.indices.size();
    TopLoc_Location loc;
    Handle(Poly_Triangulation) triangulation =
        BRep_Tool::Triangulation(face.face, loc);
    if (!triangulation.IsNull() && triangulation->NbTriangles() > 0) {
      const size_t base = result.vertices.size() / 3;
      const gp_Trsf &transform = loc.Transformation();
      for (int i = 1; i <= triangulation->NbNodes(); ++i) {
        push_point(result.vertices,
                   triangulation->Node(i).Transformed(transform));
      }
      const bool reversed = face.face.Orientation() == TopAbs_REVERSED;
      if (with_normals) {
        append_normals(result.normals, face.face, *triangulation, reversed);
      }
      for (int i = 1; i <= triangulation->NbTriangles(); ++i) {
        int n1, n2, n3;
        triangulation->Triangle(i).Get(n1, n2, n3);
        if (reversed) {
          std::swap(n2, n3);
        }
        result.indices.push_back(base + static_cast<size_t>(n1) - 1);
        result.indices.push_back(base + static_cast<size_t>(n2) - 1);
        result.indices.push_back(base + static_cast<size_t>(n3) - 1);
      }
    }
    result.face_starts.push_back(start);
    result.face_counts.push_back(result.indices.size() - start);
  }

  NCollection_IndexedDataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher> edge_face_map;
  TopExp::MapShapesAndAncestors(shape, TopAbs_EDGE, TopAbs_FACE, edge_face_map);

  for (EdgeIterator it = EdgeIterator::create(*this); it.more();) {
    const Edge edge = it.next();
    const size_t start = result.edge_points.size() / 3;
    bool done = false;
    if (edge_face_map.Contains(edge.edge)) {
      const NCollection_List<TopoDS_Shape> &adjacent =
          edge_face_map.FindFromKey(edge.edge);
      if (!adjacent.IsEmpty()) {
        const TopoDS_Face &face = TopoDS::Face(adjacent.First());
        TopLoc_Location loc;
        Handle(Poly_Triangulation) triangulation =
            BRep_Tool::Triangulation(face, loc);
        Handle(Poly_PolygonOnTriangulation) polygon =
            BRep_Tool::PolygonOnTriangulation(edge.edge, triangulation, loc);
        if (!triangulation.IsNull() && !polygon.IsNull()) {
          const gp_Trsf &transform = loc.Transformation();
          const NCollection_Array1<int> &nodes = polygon->Nodes();
          for (int i = nodes.Lower(); i <= nodes.Upper(); ++i) {
            push_point(result.edge_points,
                       triangulation->Node(nodes(i)).Transformed(transform));
          }
          done = true;
        }
      }
    }
    if (!done) {
      // Fall back to sampling the 3D curve. A degenerate edge without a
      // curve keeps an empty span.
      double first, last;
      Handle(Geom_Curve) curve = BRep_Tool::Curve(edge.edge, first, last);
      if (!curve.IsNull()) {
        const BRepAdaptor_Curve adaptor(edge.edge);
        const GCPnts_TangentialDeflection discretizer(adaptor, 0.35,
                                                      deflection);
        for (int i = 1; i <= discretizer.NbPoints(); ++i) {
          push_point(result.edge_points, discretizer.Value(i));
        }
      }
    }
    result.edge_starts.push_back(start);
    result.edge_counts.push_back(result.edge_points.size() / 3 - start);
  }

  return result;
}

ShapeType Shape::shape_type() const {
  return shape.IsNull() ? ShapeType::Shape : static_cast<ShapeType>(shape.ShapeType());
}

bool Shape::is_null() const { return shape.IsNull(); }

bool Shape::is_closed() const { return !shape.IsNull() && shape.Closed(); }

double Shape::volume() const {
  GProp_GProps props;
  BRepGProp::VolumeProperties(shape, props);
  return props.Mass();
}

// A point inside `face`, kept off its boundary, then the surface normal there, in `out`.
static bool point_inside(const TopoDS_Face &face, double *out) {
  const Handle(Geom_Surface) surface = BRep_Tool::Surface(face);
  if (surface.IsNull()) {
    return false;
  }
  double u0, u1, v0, v1;
  BRepTools::UVBounds(face, u0, u1, v0, v1);
  BRepTopAdaptor_FClass2d classifier(face, Precision::PConfusion());
  // The middles of a grid of cells over the parameter box, from its middle outward.
  constexpr int half = 8;
  const double du = (u1 - u0) / (8 * half);
  const double dv = (v1 - v0) / (8 * half);
  for (int ring = 0; ring < half; ++ring) {
    for (int i = -ring - 1; i <= ring; ++i) {
      for (int j = -ring - 1; j <= ring; ++j) {
        if (std::max(i < 0 ? -i - 1 : i, j < 0 ? -j - 1 : j) != ring) {
          continue;
        }
        const double u = (u0 + u1) / 2 + (u1 - u0) * (i + 0.5) / (2 * half);
        const double v = (v0 + v1) / 2 + (v1 - v0) * (j + 0.5) / (2 * half);
        const double around[5][2] = {{0, 0}, {-du, 0}, {du, 0}, {0, -dv}, {0, dv}};
        // The cell's middle and the points a quarter cell around it are inside, so the middle keeps off the boundary.
        if (!std::all_of(std::begin(around), std::end(around), [&](const double(&d)[2]) {
              return classifier.Perform(gp_Pnt2d(u + d[0], v + d[1])) == TopAbs_IN;
            })) {
          continue;
        }
        GeomLProp_SLProps props(surface, u, v, 1, Precision::Confusion());
        if (!props.IsNormalDefined()) {
          continue;
        }
        const gp_Dir &normal = props.Normal();
        const gp_Pnt &point = props.Value();
        const double values[6] = {point.X(), point.Y(), point.Z(), normal.X(), normal.Y(), normal.Z()};
        std::copy(values, values + 6, out);
        return true;
      }
    }
  }
  return false;
}

// How many faces of `faces` other than `except` the normal line of `found` crosses within `step` of its point.
// A line meeting a face only on its boundary does not count: through an edge of two other faces it meets
// both, which leaves the count's parity as it was, and a neighbor of `except` it meets alone where they
// share an edge, as beside a sliver face, lies on the same side and must not flip one.
static int crossings(IntCurvesFace_ShapeIntersector &faces, const double *found, double step, const TopoDS_Face &except) {
  faces.Perform(gp_Lin(gp_Pnt(found[0], found[1], found[2]), gp_Dir(found[3], found[4], found[5])), -step, step);
  if (!faces.IsDone()) {
    return 0;
  }
  int crossed = 0;
  for (int i = 1; i <= faces.NbPnt(); ++i) {
    if (faces.State(i) == TopAbs_IN && !faces.Face(i).IsEqual(except)) {
      ++crossed;
    }
  }
  return crossed;
}

bool Shape::has_two_sided_face(double step, const Shape *before) const {
  IntCurvesFace_ShapeIntersector faces;
  faces.Load(shape, Precision::Confusion());
  std::unique_ptr<IntCurvesFace_ShapeIntersector> earlier;
  for (TopExp_Explorer ex(shape, TopAbs_FACE); ex.More(); ex.Next()) {
    const TopoDS_Face &face = TopoDS::Face(ex.Current());
    double found[6];
    // Each other face crossed between the two sides flips one of them, so an odd count leaves both alike.
    if (!point_inside(face, found) || crossings(faces, found, step, face) % 2 == 0) {
      continue;
    }
    if (before != nullptr) {
      if (!earlier) {
        earlier = std::make_unique<IntCurvesFace_ShapeIntersector>();
        earlier->Load(before->shape, Precision::Confusion());
      }
      // An even count means `before` had no surface there or had the same side on both sides already.
      if (crossings(*earlier, found, step, TopoDS_Face()) % 2 == 0) {
        continue;
      }
    }
    return true;
  }
  return false;
}

void Shape::centroid_and_volume(double *out) const {
  GProp_GProps props;
  BRepGProp::VolumeProperties(shape, props);
  const gp_Pnt centroid = props.CentreOfMass();
  out[0] = centroid.X();
  out[1] = centroid.Y();
  out[2] = centroid.Z();
  out[3] = props.Mass();
}

double Shape::area() const {
  GProp_GProps props;
  BRepGProp::SurfaceProperties(shape, props);
  return props.Mass();
}

bool Shape::bounding_box(double *out) const {
  Bnd_Box box;
  BRepBndLib::AddOptimal(shape, box, true, false);
  if (box.IsVoid()) {
    return false;
  }
  box.Get(out[0], out[1], out[2], out[3], out[4], out[5]);
  return true;
}

bool Shape::enclosing_box(double *out) const {
  Bnd_Box box;
  BRepBndLib::Add(shape, box, true);
  if (box.IsVoid()) {
    return false;
  }
  box.Get(out[0], out[1], out[2], out[3], out[4], out[5]);
  return true;
}

bool Shape::distance(const Shape &other, double *out) const {
  BRepExtrema_DistShapeShape extrema(shape, other.shape);
  if (!extrema.IsDone() || extrema.NbSolution() < 1) {
    return false;
  }
  const gp_Pnt a = extrema.PointOnShape1(1);
  const gp_Pnt b = extrema.PointOnShape2(1);
  out[0] = extrema.Value();
  out[1] = a.X();
  out[2] = a.Y();
  out[3] = a.Z();
  out[4] = b.X();
  out[5] = b.Y();
  out[6] = b.Z();
  return true;
}

ShapeList Shape::differences(const Shape &other) const {
  ShapeList list;
  NCollection_List<TopoDS_Shape> arguments;
  arguments.Append(shape);
  arguments.Append(other.shape);
  BOPAlgo_PaveFiller intersection;
  intersection.SetArguments(arguments);
  intersection.Perform();
  if (intersection.HasErrors()) {
    return list;
  }
  BRepAlgoAPI_Cut forward(shape, other.shape, intersection, true);
  BRepAlgoAPI_Cut backward(shape, other.shape, intersection, false);
  if (forward.IsDone() && backward.IsDone()) {
    list.shapes.push_back(Shape{forward.Shape()});
    list.shapes.push_back(Shape{backward.Shape()});
  }
  return list;
}

ShapeList Shape::solids() const {
  ShapeList list;
  for (TopExp_Explorer explorer(shape, TopAbs_SOLID); explorer.More();
       explorer.Next()) {
    list.shapes.push_back(Shape{explorer.Current()});
  }
  return list;
}

ShapeList Shape::children() const {
  ShapeList list;
  for (TopoDS_Iterator it(shape); it.More(); it.Next()) {
    list.shapes.push_back(Shape{it.Value()});
  }
  return list;
}

bool Shape::is_same(const Shape &other) const {
  return shape.IsSame(other.shape);
}

bool Shape::is_equal(const Shape &other) const {
  return shape.IsEqual(other.shape);
}

bool Shape::is_smooth_edge(const Edge &edge) const {
  NCollection_IndexedDataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher> faces;
  TopExp::MapShapesAndAncestors(shape, TopAbs_EDGE, TopAbs_FACE, faces);
  const NCollection_List<TopoDS_Shape> *owners = faces.Seek(edge.edge);
  if (owners == nullptr || owners->IsEmpty()) {
    return false;
  }
  return ChFi3d::IsTangentFaces(edge.edge, TopoDS::Face(owners->First()),
                                TopoDS::Face(owners->Last()));
}

ShapeList Shape::smooth_edges() const {
  NCollection_IndexedDataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher> faces;
  TopExp::MapShapesAndAncestors(shape, TopAbs_EDGE, TopAbs_FACE, faces);
  ShapeList list;
  for (int i = 1; i <= faces.Extent(); ++i) {
    const NCollection_List<TopoDS_Shape> &owners = faces(i);
    if (owners.IsEmpty()) {
      continue;
    }
    const TopoDS_Edge &edge = TopoDS::Edge(faces.FindKey(i));
    if (ChFi3d::IsTangentFaces(edge, TopoDS::Face(owners.First()),
                               TopoDS::Face(owners.Last()))) {
      list.shapes.push_back(Shape{edge});
    }
  }
  return list;
}

Shape Shape::solid_of_faces(const ShapeList &faces) {
  BRep_Builder builder;
  TopoDS_Shell shell;
  builder.MakeShell(shell);
  for (const Shape &face : faces.shapes) {
    builder.Add(shell, TopoDS::Face(face.shape));
  }
  ShapeFix_Shell fix;
  fix.FixFaceOrientation(shell);
  if (fix.NbShells() > 1 || !BRep_Tool::IsClosed(fix.Shell())) {
    throw StdFail_NotDone("The faces do not close around one solid");
  }
  shell = fix.Shell();
  shell.Closed(true);
  TopoDS_Solid solid;
  builder.MakeSolid(solid);
  builder.Add(solid, shell);
  BRepLib::OrientClosedSolid(solid);
  return Shape{solid};
}

Shape Shape::from_face(const Face &face) { return Shape{face.face}; }

Shape Shape::from_edge(const Edge &edge) { return Shape{edge.edge}; }

Shape Shape::from_vertex(const Vertex &vertex) { return Shape{vertex.vertex}; }

Face Shape::as_face() const { return Face{TopoDS::Face(shape)}; }

Edge Shape::as_edge() const { return Edge{TopoDS::Edge(shape)}; }

Wire Shape::as_wire() const { return Wire{TopoDS::Wire(shape)}; }

Vertex Shape::as_vertex() const { return Vertex{TopoDS::Vertex(shape)}; }

// ShapeOperation

ShapeOperation ShapeOperation::fuse(const Shape &a, const Shape &b) {
  ShapeOperation op;
  op.maker = std::make_unique<BRepAlgoAPI_Fuse>(a.shape, b.shape);
  return op;
}

ShapeOperation ShapeOperation::subtract(const Shape &a, const Shape &b) {
  ShapeOperation op;
  op.maker = std::make_unique<BRepAlgoAPI_Cut>(a.shape, b.shape);
  return op;
}

ShapeOperation ShapeOperation::intersect(const Shape &a, const Shape &b) {
  ShapeOperation op;
  op.maker = std::make_unique<BRepAlgoAPI_Common>(a.shape, b.shape);
  return op;
}

template <typename Algo>
static ShapeOperation with_tools(const Shape &a, const ShapeList &tools,
                                 double fuzzy = 0.0) {
  NCollection_List<TopoDS_Shape> arguments;
  arguments.Append(a.shape);
  NCollection_List<TopoDS_Shape> list;
  for (const Shape &tool : tools.shapes) {
    list.Append(tool.shape);
  }
  auto algo = std::make_unique<Algo>();
  algo->SetArguments(arguments);
  algo->SetTools(list);
  if (fuzzy > 0.0) {
    algo->SetFuzzyValue(fuzzy);
  }
  algo->Build();
  ShapeOperation op;
  op.maker = std::move(algo);
  return op;
}

ShapeOperation ShapeOperation::fuse_all(const Shape &a, const ShapeList &tools,
                                        double fuzzy) {
  return with_tools<BRepAlgoAPI_Fuse>(a, tools, fuzzy);
}

ShapeOperation ShapeOperation::subtract_all(const Shape &a,
                                            const ShapeList &tools,
                                            double fuzzy) {
  return with_tools<BRepAlgoAPI_Cut>(a, tools, fuzzy);
}

ShapeOperation ShapeOperation::intersect_all(const Shape &a,
                                             const ShapeList &tools,
                                             double fuzzy) {
  return with_tools<BRepAlgoAPI_Common>(a, tools, fuzzy);
}

ShapeOperation ShapeOperation::split(const Shape &a, const ShapeList &tools) {
  return with_tools<BRepAlgoAPI_Splitter>(a, tools);
}

namespace {
// Moves the outline of a flat face without holes in its plane. The result is a compound of the
// faces it leaves, looking the same way, and each moved edge counts as generated from its edge.
class OutlineOffset : public BRepBuilderAPI_MakeShape {
public:
  OutlineOffset(const TopoDS_Face &face, double distance) {
    const BRepAdaptor_Surface surface(face);
    if (surface.GetType() != GeomAbs_Plane) {
      throw Standard_ConstructionError("The face to offset is not flat");
    }
    gp_Dir normal = surface.Plane().Axis().Direction();
    if (surface.Plane().Direct() == (face.Orientation() == TopAbs_REVERSED)) {
      normal.Reverse();
    }
    plane = gp_Pln(surface.Plane().Location(), normal);
    BRep_Builder().MakeCompound(result);
    bool simple = true;
    for (TopExp_Explorer it(face, TopAbs_EDGE); it.More(); it.Next()) {
      const GeomAbs_CurveType type =
          BRepAdaptor_Curve(TopoDS::Edge(it.Current())).GetType();
      simple = simple && (type == GeomAbs_Line || type == GeomAbs_Circle);
    }
    // The flat offset makes invalid outlines of splines. Moving walls is exact there, but fails
    // when it takes an inner arc down to nothing.
    if (simple ? move_outline(face, distance) : move_walls(face, distance)) {
      myShape = result;
      Done();
    }
  }

  const NCollection_List<TopoDS_Shape> &
  Generated(const TopoDS_Shape &sub) override {
    const NCollection_List<TopoDS_Shape> *found = images.Seek(sub);
    return found ? *found : none;
  }

  bool IsDeleted(const TopoDS_Shape &sub) override {
    return Generated(sub).IsEmpty();
  }

private:
  gp_Pln plane;
  TopoDS_Compound result;
  NCollection_DataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>,
                      TopTools_ShapeMapHasher>
      images;
  NCollection_List<TopoDS_Shape> none;

  void add_face(const TopoDS_Wire &wire) {
    BRepBuilderAPI_MakeFace maker(plane, wire, true);
    if (!maker.IsDone()) {
      throw_not_done(maker);
    }
    BRep_Builder().Add(result, maker.Face());
  }

  bool move_outline(const TopoDS_Face &face, double distance) {
    TopExp_Explorer edges(face, TopAbs_EDGE);
    const TopoDS_Edge first = TopoDS::Edge(edges.Current());
    edges.Next();
    // The kernel moves a whole circle that runs backwards, like the edge of a round hole, the wrong way.
    if (!edges.More()) {
      gp_Circ circle = BRepAdaptor_Curve(first).Circle();
      NCollection_List<TopoDS_Shape> moved;
      if (circle.Radius() + distance > Precision::Confusion()) {
        circle.SetRadius(circle.Radius() + distance);
        const TopoDS_Edge edge = BRepBuilderAPI_MakeEdge(circle);
        add_face(BRepBuilderAPI_MakeWire(edge));
        moved.Append(edge);
      }
      images.Bind(first, moved);
      return true;
    }
    BRepOffsetAPI_MakeOffset offset(face, GeomAbs_Intersection);
    offset.Perform(distance);
    if (!offset.IsDone()) {
      return false;
    }
    if (offset.Shape().IsNull()) {
      return true;
    }
    for (TopExp_Explorer it(offset.Shape(), TopAbs_WIRE); it.More();
         it.Next()) {
      add_face(TopoDS::Wire(it.Current()));
    }
    for (TopExp_Explorer it(face, TopAbs_EDGE); it.More(); it.Next()) {
      images.Bind(it.Current(), offset.Generated(it.Current()));
    }
    return true;
  }

  // Moves the side faces of a block under the face and reads the outline off its top.
  bool move_walls(const TopoDS_Face &face, double distance) {
    const double depth = 5.0;
    BRepPrimAPI_MakePrism prism(face,
                                gp_Vec(plane.Axis().Direction()) * -depth);
    // The offset writes into the shape it reads.
    BRepBuilderAPI_Copy copy(prism.Shape());
    BRepOffset_MakeOffset offset;
    offset.Initialize(copy.Shape(), 0.0, 1.e-4, BRepOffset_Skin, false, false,
                      GeomAbs_Intersection);
    NCollection_IndexedDataMap<TopoDS_Shape, TopoDS_Shape,
                               TopTools_ShapeMapHasher>
        walls;
    for (TopExp_Explorer it(face, TopAbs_EDGE); it.More(); it.Next()) {
      for (const TopoDS_Shape &side : prism.Generated(it.Current())) {
        const TopoDS_Shape wall = copy.ModifiedShape(side);
        walls.Add(it.Current(), wall);
        offset.SetOffsetOnFace(TopoDS::Face(wall), distance);
      }
    }
    offset.MakeOffsetShape();
    if (!offset.IsDone() || offset.Shape().IsNull()) {
      return false;
    }
    NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher> outline;
    for (TopExp_Explorer it(offset.Shape(), TopAbs_FACE); it.More();
         it.Next()) {
      const TopoDS_Face &moved = TopoDS::Face(it.Current());
      const BRepAdaptor_Surface surface(moved);
      if (surface.GetType() != GeomAbs_Plane ||
          !surface.Plane().Axis().IsParallel(plane.Axis(), 1.e-6) ||
          plane.Distance(surface.Plane().Location()) > 1.e-6) {
        continue;
      }
      const TopoDS_Wire wire = BRepTools::OuterWire(moved);
      add_face(wire);
      for (TopExp_Explorer edge(wire, TopAbs_EDGE); edge.More(); edge.Next()) {
        outline.Add(edge.Current());
      }
    }
    for (int i = 1; i <= walls.Extent(); ++i) {
      NCollection_List<TopoDS_Shape> edges;
      for (const TopoDS_Shape &moved : offset.Generated(walls(i))) {
        for (TopExp_Explorer it(moved, TopAbs_EDGE); it.More(); it.Next()) {
          if (outline.Contains(it.Current())) {
            edges.Append(it.Current());
          }
        }
      }
      images.Bind(walls.FindKey(i), edges);
    }
    return true;
  }
};
} // namespace

ShapeOperation ShapeOperation::offset_outline(const Face &face,
                                              double distance) {
  ShapeOperation op;
  op.maker = std::make_unique<OutlineOffset>(face.face, distance);
  return op;
}

namespace {
// Stands ridges on the walls of a solid, or cuts grooves into them, without a boolean: the wall
// gets a hole and the faces of the ridge close it. All curves are known from the edge the wall
// runs down from, which keeps this fast on spline walls, where a boolean takes seconds.
class Ridges : public BRepBuilderAPI_MakeShape {
public:
  Ridges(const TopoDS_Shape &solid, const gp_Dir &down) : down(down) {
    if (solid.ShapeType() != TopAbs_SOLID) {
      throw Standard_ConstructionError("Ridges stand on one solid");
    }
    this->solid = TopoDS::Solid(solid);
    TopExp::MapShapesAndAncestors(solid, TopAbs_EDGE, TopAbs_FACE, beside);
  }

  // A ridge under `edge` between the projections of the ends of `along`, longer by `margin` at
  // both, that covers the wall between the depths `from` and `to` and rises by `height` out of
  // the solid, or for a negative one into it, with slopes of 45 degrees.
  void add(const TopoDS_Edge &edge, const std::array<gp_Pnt, 3> &along,
           double margin, double from, double to, double height) {
    if (!beside.Contains(edge)) {
      throw Standard_ConstructionError("The edge is not part of the solid");
    }
    if (from < 0.0 || std::abs(height) < Precision::Confusion() ||
        to - from <= 2.0 * std::abs(height) + Precision::Confusion()) {
      throw Standard_ConstructionError("The ridge has no crest");
    }
    double first = 0.0;
    double last = 0.0;
    const Handle(Geom_Curve) curve = BRep_Tool::Curve(edge, first, last);
    if (curve.IsNull()) {
      throw Standard_ConstructionError("The edge has no curve");
    }
    std::array<double, 3> at{};
    for (std::size_t i = 0; i < 3; ++i) {
      GeomAPI_ProjectPointOnCurve project(along[i], curve, first, last);
      if (project.NbPoints() == 0) {
        throw Standard_ConstructionError("The ridge leaves its edge");
      }
      at[i] = project.LowerDistanceParameter();
    }
    if (at[0] > at[2]) {
      std::swap(at[0], at[2]);
    }
    const bool in_order = at[0] < at[1] && at[1] < at[2];
    at[0] -= margin / speed(curve, at[0]);
    at[2] += margin / speed(curve, at[2]);
    if (!in_order || at[0] < first || at[2] > last) {
      throw Standard_ConstructionError("The ridge leaves its edge");
    }
    for (const TopoDS_Shape &face : beside.FindFromKey(edge)) {
      if (stand(edge, TopoDS::Face(face), curve, at[0], at[2], from, to,
                height)) {
        return;
      }
    }
    throw Standard_ConstructionError("No straight wall runs down from the edge");
  }

  void Build(const Message_ProgressRange & = Message_ProgressRange()) override {
    BRep_Builder builder;
    TopoDS_Solid result;
    builder.MakeSolid(result);
    for (TopExp_Explorer shells(solid, TopAbs_SHELL); shells.More();
         shells.Next()) {
      TopoDS_Shell shell;
      builder.MakeShell(shell);
      for (TopoDS_Iterator it(shells.Current()); it.More(); it.Next()) {
        const Wall *wall = walls.Seek(it.Value());
        if (wall == nullptr) {
          builder.Add(shell, it.Value());
          continue;
        }
        const TopAbs_Orientation side = it.Value().Orientation();
        builder.Add(shell, wall->face.Oriented(side));
        for (const TopoDS_Shape &face : wall->ridges) {
          builder.Add(shell, face.Composed(side));
        }
      }
      shell.Closed(BRep_Tool::IsClosed(shell));
      builder.Add(result, shell);
    }
    myShape = result;
    Done();
  }

  const NCollection_List<TopoDS_Shape> &
  Modified(const TopoDS_Shape &sub) override {
    myGenerated.Clear();
    if (const Wall *wall = walls.Seek(sub)) {
      myGenerated.Append(wall->face.Oriented(sub.Orientation()));
    }
    return myGenerated;
  }

  const NCollection_List<TopoDS_Shape> &
  Generated(const TopoDS_Shape &sub) override {
    const NCollection_List<TopoDS_Shape> *found = made.Seek(sub);
    return found ? *found : none;
  }

  bool IsDeleted(const TopoDS_Shape &) override { return false; }

private:
  // A wall looking along its surface, and the faces of its ridges, looking the way they do beside it.
  struct Wall {
    TopoDS_Face face;
    NCollection_List<TopoDS_Shape> ridges;
  };

  gp_Dir down;
  TopoDS_Solid solid;
  NCollection_IndexedDataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>,
                             TopTools_ShapeMapHasher>
      beside;
  NCollection_DataMap<TopoDS_Shape, Wall, TopTools_ShapeMapHasher> walls;
  NCollection_DataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>,
                      TopTools_ShapeMapHasher>
      made;
  NCollection_List<TopoDS_Shape> none;

  static double speed(const Handle(Geom_Curve) & curve, double at) {
    gp_Pnt point;
    gp_Vec tangent;
    curve->D1(at, point, tangent);
    if (tangent.Magnitude() < gp::Resolution()) {
      throw Standard_ConstructionError("The edge has a cusp");
    }
    return tangent.Magnitude();
  }

  // Writes the straight line from `start` to `end` as the curve of `edge` on `face`.
  static void draw(const TopoDS_Edge &edge, const TopoDS_Face &face,
                   const gp_Pnt2d &start, const gp_Pnt2d &end) {
    double first = 0.0;
    double last = 0.0;
    BRep_Tool::Range(edge, first, last);
    const gp_Vec2d step = gp_Vec2d(start, end) / (last - first);
    Handle(Geom2d_Curve) line;
    if (std::abs(step.Magnitude() - 1.0) < 1.e-9) {
      line = new Geom2d_Line(start.Translated(step * -first), step);
    } else {
      NCollection_Array1<gp_Pnt2d> poles(1, 2);
      poles(1) = start;
      poles(2) = end;
      NCollection_Array1<double> knots(1, 2);
      knots(1) = first;
      knots(2) = last;
      NCollection_Array1<int> ends(1, 2);
      ends(1) = ends(2) = 2;
      line = new Geom2d_BSplineCurve(poles, knots, ends, 1);
    }
    BRep_Builder().UpdateEdge(edge, line, face, Precision::Confusion());
  }

  // Raises the tolerance of `edge` to how far its curve lies off `face`, false when that is far.
  static bool fits(const TopoDS_Edge &edge, const TopoDS_Face &face) {
    BRepLib_CheckCurveOnSurface check(edge, face);
    check.Perform();
    if (!check.IsDone() || check.MaxDistance() > 1.e-4) {
      return false;
    }
    const double tolerance =
        std::max(Precision::Confusion(), check.MaxDistance() * 1.05);
    BRep_Builder builder;
    builder.UpdateEdge(edge, tolerance);
    for (TopoDS_Iterator it(edge); it.More(); it.Next()) {
      builder.UpdateVertex(TopoDS::Vertex(it.Value()), tolerance);
    }
    return true;
  }

  static TopAbs_Orientation side_of(const TopoDS_Shape &face,
                                    const TopoDS_Shape &edge) {
    for (TopExp_Explorer it(face, TopAbs_EDGE); it.More(); it.Next()) {
      if (it.Current().IsSame(edge)) {
        return it.Current().Orientation();
      }
    }
    throw Standard_ConstructionError("The faces of a ridge don't meet");
  }

  // Turns `face` to look out of the same solid as `neighbor` across `edge`.
  static void match(TopoDS_Face &face, const TopoDS_Face &neighbor,
                    const TopoDS_Edge &edge) {
    if (side_of(face, edge) == side_of(neighbor, edge)) {
      face.Reverse();
    }
  }

  static Handle(Geom_Curve) lowered(const Handle(Geom_Curve) & curve,
                                    const gp_Vec &by) {
    return Handle(Geom_Curve)::DownCast(curve->Translated(by));
  }

  static TopoDS_Edge edge_on(const Handle(Geom_Curve) & curve,
                             const TopoDS_Vertex &start,
                             const TopoDS_Vertex &end, double first,
                             double last) {
    BRepBuilderAPI_MakeEdge maker(curve, start, end, first, last);
    if (!maker.IsDone()) {
      throw_not_done(maker);
    }
    return maker.Edge();
  }

  // `curve` between the parameters as a spline that is not rational.
  static Handle(Geom_BSplineCurve)
      spline(const Handle(Geom_Curve) & curve, double tolerance) {
    GeomConvert_ApproxCurve approx(curve, tolerance, GeomAbs_C1, 60, 9);
    if (!approx.HasResult() || approx.MaxError() > 10.0 * tolerance) {
      throw StdFail_NotDone("The curve of the wall can't be followed");
    }
    return approx.Curve();
  }

  // False when the wall does not run straight down.
  bool stand(const TopoDS_Edge &edge, const TopoDS_Face &wall,
             const Handle(Geom_Curve) & curve, double start, double end,
             double from, double to, double height) {
    const TopoDS_Face forward =
        TopoDS::Face(wall.Oriented(TopAbs_FORWARD));
    double first = 0.0;
    double last = 0.0;
    const Handle(Geom2d_Curve) trace =
        BRep_Tool::CurveOnSurface(edge, forward, first, last);
    if (trace.IsNull()) {
      return false;
    }
    // The step on the surface that goes 1 down.
    const double middle = (start + end) / 2.0;
    gp_Pnt2d uv;
    gp_Vec2d along_uv;
    trace->D1(middle, uv, along_uv);
    gp_Pnt point;
    gp_Vec du;
    gp_Vec dv;
    BRep_Tool::Surface(forward)->D1(uv.X(), uv.Y(), point, du, dv);
    const double uu = du.Dot(du);
    const double uw = du.Dot(dv);
    const double ww = dv.Dot(dv);
    const double det = uu * ww - uw * uw;
    if (det < gp::Resolution()) {
      return false;
    }
    const double du_down = du.Dot(gp_Vec(down));
    const double dv_down = dv.Dot(gp_Vec(down));
    const gp_Vec2d step((du_down * ww - dv_down * uw) / det,
                        (dv_down * uu - du_down * uw) / det);
    if ((du * step.X() + dv * step.Y() - gp_Vec(down)).Magnitude() > 1.e-6) {
      return false;
    }
    gp_Vec out = du.Crossed(dv).Normalized();
    if (wall.Orientation() == TopAbs_REVERSED) {
      out.Reverse();
    }

    // The edges that run along the wall: on it, up to the crest, along it and back.
    const double slope = std::abs(height);
    const gp_Vec deep(down);
    const Handle(Geom_Curve) base = basis(curve);
    const Handle(Geom_Line) line = Handle(Geom_Line)::DownCast(base);
    Handle(Geom_Circle) circle = Handle(Geom_Circle)::DownCast(base);
    if (!circle.IsNull() && !circle->Axis().Direction().IsParallel(down, 1.e-9)) {
      circle.Nullify();
    }
    Handle(Geom_Curve) on_wall = base;
    Handle(Geom_Curve) crest;
    if (!line.IsNull()) {
      crest = lowered(base, out * height);
    } else if (!circle.IsNull()) {
      const bool outward =
          gp_Vec(circle->Location(), curve->Value(middle)).Dot(out) > 0.0;
      const double radius = circle->Radius() + (outward ? height : -height);
      if (radius < Precision::Confusion()) {
        return false;
      }
      gp_Circ moved = circle->Circ();
      moved.SetRadius(radius);
      crest = new Geom_Circle(moved);
    } else {
      gp_Vec tangent;
      curve->D1(middle, point, tangent);
      const double side = tangent.Crossed(deep).Dot(out) > 0.0 ? 1.0 : -1.0;
      const Handle(Geom_Curve) part = new Geom_TrimmedCurve(curve, start, end);
      on_wall = spline(part, 1.e-6);
      crest = spline(new Geom_OffsetCurve(part, side * height, down), 1.e-6);
    }
    const std::array<Handle(Geom_Curve), 4> curves = {
        lowered(on_wall, deep * from), lowered(crest, deep * (from + slope)),
        lowered(crest, deep * (to - slope)), lowered(on_wall, deep * to)};
    std::array<std::array<TopoDS_Vertex, 2>, 4> corners;
    std::array<TopoDS_Edge, 4> along;
    for (std::size_t i = 0; i < 4; ++i) {
      corners[i] = {BRepBuilderAPI_MakeVertex(curves[i]->Value(start)).Vertex(),
                    BRepBuilderAPI_MakeVertex(curves[i]->Value(end)).Vertex()};
      along[i] = edge_on(curves[i], corners[i][0], corners[i][1], start, end);
    }
    std::array<std::array<TopoDS_Edge, 2>, 4> across;
    for (std::size_t i = 0; i < 4; ++i) {
      for (std::size_t k = 0; k < 2; ++k) {
        BRepBuilderAPI_MakeEdge maker(corners[i][k], corners[(i + 1) % 4][k]);
        if (!maker.IsDone()) {
          throw_not_done(maker);
        }
        across[i][k] = maker.Edge();
      }
    }

    // The hole in the wall. It is only kept when its edges lie on the wall.
    BRep_Builder builder;
    const auto on_trace = [&](double at, double depth) {
      return trace->Value(at).Translated(step * depth);
    };
    builder.UpdateEdge(along[0],
                       Handle(Geom2d_Curve)::DownCast(trace->Translated(step * from)),
                       forward, Precision::Confusion());
    builder.UpdateEdge(along[3],
                       Handle(Geom2d_Curve)::DownCast(trace->Translated(step * to)),
                       forward, Precision::Confusion());
    draw(across[3][0], forward, on_trace(start, to), on_trace(start, from));
    draw(across[3][1], forward, on_trace(end, to), on_trace(end, from));
    for (const TopoDS_Edge &border :
         {along[0], along[3], across[3][0], across[3][1]}) {
      if (!fits(border, forward)) {
        return false;
      }
    }
    BRepTopAdaptor_FClass2d inside(forward, Precision::PConfusion());
    for (int i = 0; i <= 8; ++i) {
      const double at = start + (end - start) * i / 8.0;
      if (inside.Perform(on_trace(at, from)) != TopAbs_IN ||
          inside.Perform(on_trace(at, to)) != TopAbs_IN) {
        return false;
      }
    }
    TopoDS_Wire hole;
    builder.MakeWire(hole);
    builder.Add(hole, along[0]);
    builder.Add(hole, across[3][1].Reversed());
    builder.Add(hole, along[3].Reversed());
    builder.Add(hole, across[3][0]);
    hole.Closed(true);
    if (along_uv.Crossed(step) > 0.0) {
      hole.Reverse();
    }

    std::array<TopoDS_Face, 5> faces;
    for (std::size_t i = 0; i < 3; ++i) {
      faces[i] = strip(curves[i], curves[i + 1], {along[i], along[i + 1]},
                       across[i], !line.IsNull(), circle);
    }
    for (std::size_t k = 0; k < 2; ++k) {
      BRepBuilderAPI_MakeWire wire(across[0][k], across[1][k], across[2][k],
                                   across[3][k]);
      if (!wire.IsDone()) {
        throw_not_done(wire);
      }
      BRepBuilderAPI_MakeFace maker(wire.Wire(), true);
      if (!maker.IsDone()) {
        throw_not_done(maker);
      }
      faces[3 + k] = maker.Face();
    }

    if (!walls.IsBound(wall)) {
      Wall opened;
      opened.face = TopoDS::Face(forward.EmptyCopied());
      builder.NaturalRestriction(opened.face, false);
      for (TopoDS_Iterator it(forward); it.More(); it.Next()) {
        builder.Add(opened.face, it.Value());
      }
      walls.Bind(wall, opened);
    }
    Wall &opened = walls.ChangeFind(wall);
    builder.Add(opened.face, hole);
    match(faces[0], opened.face, along[0]);
    match(faces[1], faces[0], along[1]);
    match(faces[2], faces[1], along[2]);
    match(faces[3], faces[0], across[0][0]);
    match(faces[4], faces[0], across[0][1]);
    if (!made.IsBound(edge)) {
      made.Bind(edge, NCollection_List<TopoDS_Shape>());
    }
    for (const TopoDS_Face &face : faces) {
      opened.ridges.Append(face);
      made.ChangeFind(edge).Append(face.Composed(wall.Orientation()));
    }
    made.ChangeFind(edge).Append(strip(curves[3], curves[0],
                                       {along[3], along[0]}, across[3],
                                       !line.IsNull(), circle));
    return true;
  }

  static Handle(Geom_Curve) basis(Handle(Geom_Curve) curve) {
    while (const auto trimmed = Handle(Geom_TrimmedCurve)::DownCast(curve)) {
      curve = trimmed->BasisCurve();
    }
    return curve;
  }

  // The face between two curves of the same run, one step across from each other.
  static TopoDS_Face strip(const Handle(Geom_Curve) & from,
                           const Handle(Geom_Curve) & to,
                           const std::array<TopoDS_Edge, 2> &along,
                           const std::array<TopoDS_Edge, 2> &across, bool flat,
                           const Handle(Geom_Circle) & round) {
    double start = 0.0;
    double end = 0.0;
    BRep_Tool::Range(along[0], start, end);
    const gp_Pnt corner = from->Value(start);
    const gp_Vec step(corner, to->Value(start));
    Handle(Geom_Surface) surface;
    double left = start;
    double right = end;
    double low = 0.0;
    double high = step.Magnitude();
    if (flat) {
      const gp_Vec run(corner, from->Value(end));
      surface = new Geom_Plane(gp_Ax3(corner, run.Crossed(step), run));
      left = 0.0;
      right = run.Magnitude();
    } else if (!round.IsNull()) {
      const gp_Circ first = Handle(Geom_Circle)::DownCast(from)->Circ();
      const gp_Circ second = Handle(Geom_Circle)::DownCast(to)->Circ();
      const gp_Ax3 position(first.Position());
      const double rise = gp_Vec(first.Location(), second.Location())
                              .Dot(gp_Vec(position.Direction()));
      const double wider = second.Radius() - first.Radius();
      if (std::abs(wider) < Precision::Confusion()) {
        surface = new Geom_CylindricalSurface(position, first.Radius());
        high = rise;
      } else {
        const double angle = std::atan(wider / rise);
        surface = new Geom_ConicalSurface(position, angle, first.Radius());
        high = rise / std::cos(angle);
      }
    } else {
      surface = GeomFill::Surface(from, to);
      surface->Bounds(left, right, low, high);
    }
    BRep_Builder builder;
    TopoDS_Face face;
    builder.MakeFace(face, surface, Precision::Confusion());
    draw(along[0], face, gp_Pnt2d(left, low), gp_Pnt2d(right, low));
    draw(along[1], face, gp_Pnt2d(left, high), gp_Pnt2d(right, high));
    draw(across[0], face, gp_Pnt2d(left, low), gp_Pnt2d(left, high));
    draw(across[1], face, gp_Pnt2d(right, low), gp_Pnt2d(right, high));
    for (const TopoDS_Edge &border :
         {along[0], along[1], across[0], across[1]}) {
      if (!fits(border, face)) {
        throw StdFail_NotDone("The ridge does not follow its wall");
      }
    }
    TopoDS_Wire wire;
    builder.MakeWire(wire);
    builder.Add(wire, along[0]);
    builder.Add(wire, across[1]);
    builder.Add(wire, along[1].Reversed());
    builder.Add(wire, across[0].Reversed());
    wire.Closed(true);
    builder.Add(face, high > low ? wire : TopoDS::Wire(wire.Reversed()));
    return face;
  }
};
} // namespace

ShapeOperation ShapeOperation::ridges(const Shape &solid,
                                      const ShapeList &edges,
                                      const occara::geom::Vector &down,
                                      const std::vector<double> &numbers) {
  constexpr std::size_t each = 13;
  if (numbers.size() != edges.shapes.size() * each) {
    throw Standard_ConstructionError("Every ridge takes 13 numbers");
  }
  auto maker = std::make_unique<Ridges>(solid.shape, gp_Dir(down.vector));
  for (std::size_t i = 0; i < edges.shapes.size(); ++i) {
    const double *n = numbers.data() + i * each;
    maker->add(TopoDS::Edge(edges.shapes[i].shape),
               {gp_Pnt(n[0], n[1], n[2]), gp_Pnt(n[3], n[4], n[5]),
                gp_Pnt(n[6], n[7], n[8])},
               n[9], n[10], n[11], n[12]);
  }
  maker->Build();
  ShapeOperation op;
  op.maker = std::move(maker);
  return op;
}

ShapeOperation ShapeOperation::extrude(const Face &face,
                                       const occara::geom::Vector &vector) {
  ShapeOperation op;
  op.maker = std::make_unique<BRepPrimAPI_MakePrism>(face.face, vector.vector);
  return op;
}

ShapeOperation ShapeOperation::revolve(const Face &face,
                                       const occara::geom::Axis &axis,
                                       double angle) {
  check_revolvable(face.face, axis.axis);
  ShapeOperation op;
  op.maker = std::make_unique<BRepPrimAPI_MakeRevol>(face.face, axis.axis, angle);
  return op;
}

ShapeOperation ShapeOperation::pipe(const Face &profile, const Wire &spine) {
  ShapeOperation op;
  op.maker = std::make_unique<BRepOffsetAPI_MakePipe>(spine.wire, profile.face);
  return op;
}

ShapeList ShapeOperation::generated_pipe(const Shape &spine_sub,
                                         const Shape &profile_sub) const {
  ShapeList list;
  if (spine_sub.shape.IsNull() || profile_sub.shape.IsNull()) {
    return list;
  }
  if (auto *pipe = dynamic_cast<BRepOffsetAPI_MakePipe *>(maker.get()); pipe && pipe->IsDone()) {
    list.shapes.push_back(
        Shape{pipe->Generated(spine_sub.shape, profile_sub.shape)});
  }
  return list;
}

ShapeOperation ShapeOperation::copy(const Shape &shape) {
  ShapeOperation op;
  op.maker =
      std::make_unique<BRepBuilderAPI_Copy>(shape.shape, true, false);
  op.copied_subshapes = std::make_shared<NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher>>();
  TopExp::MapShapes(shape.shape, *op.copied_subshapes);
  return op;
}

Shape ShapeOperation::copied(const Shape &sub) const {
  const auto *copy = dynamic_cast<const BRepBuilderAPI_ModifyShape *>(maker.get());
  if (!copy || !copy->IsDone() || !copied_subshapes ||
      !copied_subshapes->Contains(sub.shape)) {
    return Shape{TopoDS_Shape()};
  }
  return Shape{copy->ModifiedShape(sub.shape).Oriented(sub.shape.Orientation())};
}

ShapeOperation
ShapeOperation::transform(const Shape &shape,
                          const occara::geom::Transformation &transformation) {
  ShapeOperation op;
  op.maker = std::make_unique<BRepBuilderAPI_Transform>(
      shape.shape, transformation.transformation, true);
  return op;
}

ShapeOperation
ShapeOperation::moved(const Shape &shape,
                      const occara::geom::Transformation &transformation) {
  ShapeOperation op;
  op.maker = std::make_unique<BRepBuilderAPI_Transform>(
      shape.shape, transformation.transformation, false);
  return op;
}

Shape ShapeOperation::shape() const {
  if (!maker) {
    throw StdFail_NotDone("The operation has no algorithm");
  }
  if (!maker->IsDone()) {
    throw_not_done(*maker);
  }
  return Shape{maker->Shape()};
}

bool ShapeOperation::is_done() const { return maker && maker->IsDone(); }

Shape ShapeOperation::first_shape() const {
  if (auto *prism = dynamic_cast<BRepPrimAPI_MakePrism *>(maker.get())) {
    return Shape{prism->FirstShape()};
  }
  if (auto *revol = dynamic_cast<BRepPrimAPI_MakeRevol *>(maker.get())) {
    return Shape{revol->FirstShape()};
  }
  if (auto *pipe = dynamic_cast<BRepOffsetAPI_MakePipe *>(maker.get())) {
    return Shape{pipe->FirstShape()};
  }
  return Shape{TopoDS_Shape()};
}

Shape ShapeOperation::last_shape() const {
  if (auto *prism = dynamic_cast<BRepPrimAPI_MakePrism *>(maker.get())) {
    return Shape{prism->LastShape()};
  }
  if (auto *revol = dynamic_cast<BRepPrimAPI_MakeRevol *>(maker.get())) {
    return Shape{revol->LastShape()};
  }
  if (auto *pipe = dynamic_cast<BRepOffsetAPI_MakePipe *>(maker.get())) {
    return Shape{pipe->LastShape()};
  }
  return Shape{TopoDS_Shape()};
}

// Edge

Edge Edge::from_curve(const occara::geom::TrimmedCurve &curve) {
  BRepBuilderAPI_MakeEdge maker(curve.curve);
  return edge_of(maker);
}

Edge Edge::from_2d_curve(const occara::geom::Curve2D &curve,
                         const occara::geom::Surface &surface) {
  if (curve.curve.IsNull() || surface.surface.IsNull()) {
    throw Standard_NullObject("BRepBuilderAPI_MakeEdge got no curve or no surface");
  }
  BRepBuilderAPI_MakeEdge maker(curve.curve, surface.surface);
  return edge_of(maker);
}

Edge Edge::clone() const { return *this; }

geom::Point Edge::centroid() const {
  GProp_GProps props;
  BRepGProp::LinearProperties(edge, props);
  return geom::Point{props.CentreOfMass()};
}

double Edge::length() const {
  GProp_GProps props;
  BRepGProp::LinearProperties(edge, props);
  return props.Mass();
}

void Edge::centroid_and_length(double *out) const {
  GProp_GProps props;
  BRepGProp::LinearProperties(edge, props);
  const gp_Pnt centroid = props.CentreOfMass();
  out[0] = centroid.X();
  out[1] = centroid.Y();
  out[2] = centroid.Z();
  out[3] = props.Mass();
}

bool Edge::is_line() const {
  double first, last;
  if (BRep_Tool::Curve(edge, first, last).IsNull()) {
    return false;
  }
  return BRepAdaptor_Curve(edge).GetType() == GeomAbs_Line;
}

bool Edge::circle_axis(geom::Axis &axis) const {
  double first, last;
  if (BRep_Tool::Curve(edge, first, last).IsNull()) {
    return false;
  }
  const BRepAdaptor_Curve curve(edge);
  if (curve.GetType() != GeomAbs_Circle) {
    return false;
  }
  axis = geom::Axis{curve.Circle().Axis()};
  return true;
}

bool Edge::circle_radius(double &radius) const {
  double first, last;
  if (BRep_Tool::Curve(edge, first, last).IsNull()) {
    return false;
  }
  const BRepAdaptor_Curve curve(edge);
  if (curve.GetType() != GeomAbs_Circle) {
    return false;
  }
  radius = curve.Circle().Radius();
  return true;
}

bool Edge::sample(double *out, size_t count) const {
  if (count < 2 || BRep_Tool::Degenerated(edge)) {
    return false;
  }
  const BRepAdaptor_Curve curve(edge);
  const double start = curve.FirstParameter();
  const double step = (curve.LastParameter() - start) / (count - 1);
  for (size_t i = 0; i < count; ++i) {
    const gp_Pnt point = curve.Value(start + step * i);
    out[3 * i] = point.X();
    out[3 * i + 1] = point.Y();
    out[3 * i + 2] = point.Z();
  }
  return true;
}

bool Edge::ends(double *out) const {
  TopoDS_Vertex start, end;
  TopExp::Vertices(edge, start, end, true);
  if (start.IsNull() || end.IsNull()) {
    return false;
  }
  const gp_Pnt points[2] = {BRep_Tool::Pnt(start), BRep_Tool::Pnt(end)};
  for (int i = 0; i < 2; ++i) {
    out[3 * i] = points[i].X();
    out[3 * i + 1] = points[i].Y();
    out[3 * i + 2] = points[i].Z();
  }
  return true;
}

void Edge::endpoints(Vertex &first, Vertex &last) const {
  TopoDS_Vertex v1, v2;
  TopExp::Vertices(edge, v1, v2);
  if (v1.IsNull() || v2.IsNull()) {
    throw Standard_NullObject("The edge has no vertex at an end");
  }
  first.vertex = v1;
  last.vertex = v2;
}

// EdgeIterator

EdgeIterator EdgeIterator::create(const Shape &shape) {
  EdgeIterator it;
  it.explorer = std::make_shared<TopExp_Explorer>(shape.shape, TopAbs_EDGE);
  it.seen = std::make_shared<NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher>>();
  return it;
}

EdgeIterator EdgeIterator::create_from_face(const Face &face) {
  EdgeIterator it;
  it.explorer = std::make_shared<TopExp_Explorer>(face.face, TopAbs_EDGE);
  it.seen = std::make_shared<NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher>>();
  return it;
}

EdgeIterator EdgeIterator::clone() const {
  EdgeIterator it;
  it.seen = std::make_shared<NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher>>();
  it.seen->Assign(*seen);
  it.explorer = std::make_shared<TopExp_Explorer>(explorer->ExploredShape(), TopAbs_EDGE);
  skip_seen(*it.explorer, *it.seen);
  return it;
}

bool EdgeIterator::more() const { return explorer->More(); }

Edge EdgeIterator::next() {
  if (!explorer->More()) {
    return Edge{};
  }
  Edge edge{TopoDS::Edge(explorer->Current())};
  seen->Add(explorer->Current());
  explorer->Next();
  skip_seen(*explorer, *seen);
  return edge;
}

// Face

Face Face::clone() const { return *this; }

Shape Face::extrude(const occara::geom::Vector &vector) const {
  BRepPrimAPI_MakePrism prism(face, vector.vector);
  return built_shape(prism);
}

geom::Surface Face::surface() const {
  if (face.IsNull()) {
    return geom::Surface{};
  }
  return geom::Surface{BRep_Tool::Surface(face)};
}

geom::Point Face::centroid() const {
  GProp_GProps props;
  BRepGProp::SurfaceProperties(face, props);
  return geom::Point{props.CentreOfMass()};
}

double Face::area() const {
  GProp_GProps props;
  BRepGProp::SurfaceProperties(face, props);
  return props.Mass();
}

void Face::centroid_and_area(double *out) const {
  GProp_GProps props;
  BRepGProp::SurfaceProperties(face, props);
  const gp_Pnt centroid = props.CentreOfMass();
  out[0] = centroid.X();
  out[1] = centroid.Y();
  out[2] = centroid.Z();
  out[3] = props.Mass();
}

bool Face::is_reversed() const {
  return face.Orientation() == TopAbs_REVERSED;
}

namespace {
void put_direction(double *out, const gp_Dir &direction) {
  out[0] = direction.X();
  out[1] = direction.Y();
  out[2] = direction.Z();
}
} // namespace

int32_t Edge::curve_type(double *out) const {
  const BRepAdaptor_Curve curve(edge);
  switch (curve.GetType()) {
  case GeomAbs_Line:
    put_direction(out, curve.Line().Direction());
    return 1;
  case GeomAbs_Circle:
    put_direction(out, curve.Circle().Axis().Direction());
    out[3] = curve.Circle().Radius();
    return 2;
  default:
    return 0;
  }
}

int32_t Face::surface_type(double *out) const {
  const BRepAdaptor_Surface surface(face);
  switch (surface.GetType()) {
  case GeomAbs_Plane: {
    gp_Dir normal = surface.Plane().Axis().Direction();
    if (face.Orientation() == TopAbs_REVERSED) {
      normal.Reverse();
    }
    put_direction(out, normal);
    return 1;
  }
  case GeomAbs_Cylinder:
    put_direction(out, surface.Cylinder().Axis().Direction());
    out[3] = surface.Cylinder().Radius();
    return 2;
  case GeomAbs_Cone:
    put_direction(out, surface.Cone().Axis().Direction());
    out[3] = surface.Cone().SemiAngle();
    return 3;
  case GeomAbs_Sphere:
    out[3] = surface.Sphere().Radius();
    return 4;
  case GeomAbs_Torus:
    put_direction(out, surface.Torus().Axis().Direction());
    out[3] = surface.Torus().MajorRadius();
    out[4] = surface.Torus().MinorRadius();
    return 5;
  default:
    return 0;
  }
}

bool Face::is_spline() const {
  const GeomAbs_SurfaceType type = BRepAdaptor_Surface(face).GetType();
  return type == GeomAbs_BSplineSurface || type == GeomAbs_BezierSurface;
}

bool Face::cylinder_radius(double &radius) const {
  const BRepAdaptor_Surface surface(face);
  if (surface.GetType() != GeomAbs_Cylinder) {
    return false;
  }
  radius = surface.Cylinder().Radius();
  return true;
}

bool Face::revolution_axis(geom::Axis &axis) const {
  const BRepAdaptor_Surface surface(face);
  const double middle =
      (surface.FirstVParameter() + surface.LastVParameter()) / 2.0;
  gp_Ax3 position;
  double along = middle;
  switch (surface.GetType()) {
  case GeomAbs_Cylinder:
    position = surface.Cylinder().Position();
    break;
  case GeomAbs_Cone:
    position = surface.Cone().Position();
    along = middle * std::cos(surface.Cone().SemiAngle());
    break;
  default:
    return false;
  }
  const gp_Pnt center =
      position.Location().Translated(gp_Vec(position.Direction()) * along);
  axis = geom::Axis{gp_Ax1(center, position.Direction())};
  return true;
}

bool Face::cylinder_span(double *out) const {
  const BRepAdaptor_Surface surface(face);
  if (surface.GetType() != GeomAbs_Cylinder) {
    return false;
  }
  const gp_Ax1 axis = surface.Cylinder().Axis();
  const gp_Vec along(axis.Direction());
  const gp_Pnt ends[2] = {
      axis.Location().Translated(along * surface.FirstVParameter()),
      axis.Location().Translated(along * surface.LastVParameter())};
  for (int i = 0; i < 2; ++i) {
    out[3 * i] = ends[i].X();
    out[3 * i + 1] = ends[i].Y();
    out[3 * i + 2] = ends[i].Z();
  }
  gp_Pnt point;
  gp_Vec du, dv;
  surface.D1((surface.FirstUParameter() + surface.LastUParameter()) / 2.0,
             (surface.FirstVParameter() + surface.LastVParameter()) / 2.0,
             point, du, dv);
  gp_Vec normal = du.Crossed(dv);
  if (face.Orientation() == TopAbs_REVERSED) {
    normal.Reverse();
  }
  const gp_Vec offset(axis.Location(), point);
  const gp_Vec radial = offset - along * offset.Dot(along);
  out[6] = normal.Dot(radial) > 0.0 ? 1.0 : 0.0;
  return true;
}

bool Face::outer_wire(Wire &wire) const {
  const TopoDS_Wire outer = BRepTools::OuterWire(face);
  if (outer.IsNull()) {
    return false;
  }
  wire = Wire{outer};
  return true;
}

bool Face::outer_centroid(geom::Point &centroid) const {
  // A copy sharing the surface and stored pcurves takes the writes of building a face.
  const TopoDS_Face copy =
      TopoDS::Face(BRepBuilderAPI_Copy(face, false, false).Shape());
  const TopoDS_Wire outer = BRepTools::OuterWire(copy);
  if (outer.IsNull() || !TopoDS_Iterator(outer).More()) {
    return false;
  }
  TopoDS_Face filled = TopoDS::Face(
      copy.Located(TopLoc_Location()).Oriented(TopAbs_FORWARD).EmptyCopied());
  BRep_Builder builder;
  for (TopoDS_Iterator it(copy, false, false); it.More(); it.Next()) {
    if (it.Value().TShape() == outer.TShape()) {
      builder.Add(filled, it.Value());
      break;
    }
  }
  filled.Location(copy.Location());
  filled.Orientation(copy.Orientation());
  GProp_GProps props;
  BRepGProp::SurfaceProperties(filled, props);
  centroid = geom::Point{props.CentreOfMass()};
  return true;
}

bool Face::normal_at(const geom::Point &point, geom::Direction &normal) const {
  const Handle(Geom_Surface) surface = BRep_Tool::Surface(face);
  if (surface.IsNull()) {
    return false;
  }
  const GeomAPI_ProjectPointOnSurf projection(point.point, surface);
  if (!projection.IsDone() || projection.NbPoints() == 0) {
    return false;
  }
  double u, v;
  projection.LowerDistanceParameters(u, v);
  GeomLProp_SLProps props(surface, u, v, 1, Precision::Confusion());
  if (!props.IsNormalDefined()) {
    return false;
  }
  gp_Dir direction = props.Normal();
  if (face.Orientation() == TopAbs_REVERSED) {
    direction.Reverse();
  }
  normal = geom::Direction{direction};
  return true;
}

bool Face::edge_ends(const Edge &edge, double *out) const {
  for (TopExp_Explorer it(face, TopAbs_EDGE); it.More(); it.Next()) {
    if (!it.Current().IsSame(edge.edge)) {
      continue;
    }
    return Edge{TopoDS::Edge(it.Current())}.ends(out);
  }
  return false;
}

bool Face::edge_tangent(const Edge &edge, const Vertex &vertex,
                        double *out) const {
  for (TopExp_Explorer it(face, TopAbs_EDGE); it.More(); it.Next()) {
    if (!it.Current().IsSame(edge.edge)) {
      continue;
    }
    const TopoDS_Edge oriented = TopoDS::Edge(it.Current());
    const BRepAdaptor_Curve curve(oriented);
    double parameter;
    if (TopExp::FirstVertex(oriented).IsSame(vertex.vertex)) {
      parameter = curve.FirstParameter();
    } else if (TopExp::LastVertex(oriented).IsSame(vertex.vertex)) {
      parameter = curve.LastParameter();
    } else {
      return false;
    }
    gp_Pnt point;
    gp_Vec tangent;
    curve.D1(parameter, point, tangent);
    if (tangent.Magnitude() < Precision::Confusion()) {
      return false;
    }
    if (oriented.Orientation() == TopAbs_REVERSED) {
      tangent.Reverse();
    }
    tangent.Normalize();
    out[0] = tangent.X();
    out[1] = tangent.Y();
    out[2] = tangent.Z();
    return true;
  }
  return false;
}

bool Face::is_seam(const Edge &edge) const {
  return !face.IsNull() && !edge.edge.IsNull() && BRep_Tool::IsClosed(edge.edge, face);
}

bool Face::contains_point(const geom::Point &point) const {
  BRepClass_FaceClassifier classifier(face, point.point, 1e-9);
  return classifier.State() == TopAbs_IN || classifier.State() == TopAbs_ON;
}

// FaceIterator

FaceIterator FaceIterator::create(const Shape &shape) {
  FaceIterator it;
  it.explorer = std::make_shared<TopExp_Explorer>(shape.shape, TopAbs_FACE);
  it.seen = std::make_shared<NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher>>();
  return it;
}

FaceIterator FaceIterator::clone() const {
  FaceIterator it;
  it.seen = std::make_shared<NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher>>();
  it.seen->Assign(*seen);
  it.explorer = std::make_shared<TopExp_Explorer>(explorer->ExploredShape(), TopAbs_FACE);
  skip_seen(*it.explorer, *it.seen);
  return it;
}

bool FaceIterator::more() const { return explorer->More(); }

Face FaceIterator::next() {
  if (!explorer->More()) {
    return Face{};
  }
  Face face{TopoDS::Face(explorer->Current())};
  seen->Add(explorer->Current());
  explorer->Next();
  skip_seen(*explorer, *seen);
  return face;
}

// VertexIterator

VertexIterator VertexIterator::create(const Shape &shape) {
  VertexIterator it;
  it.explorer = std::make_shared<TopExp_Explorer>(shape.shape, TopAbs_VERTEX);
  it.seen = std::make_shared<NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher>>();
  return it;
}

VertexIterator VertexIterator::clone() const {
  VertexIterator it;
  it.seen = std::make_shared<NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher>>();
  it.seen->Assign(*seen);
  it.explorer = std::make_shared<TopExp_Explorer>(explorer->ExploredShape(), TopAbs_VERTEX);
  skip_seen(*it.explorer, *it.seen);
  return it;
}

bool VertexIterator::more() const { return explorer->More(); }

Vertex VertexIterator::next() {
  if (!explorer->More()) {
    return Vertex{};
  }
  Vertex vertex{TopoDS::Vertex(explorer->Current())};
  seen->Add(explorer->Current());
  explorer->Next();
  skip_seen(*explorer, *seen);
  return vertex;
}

// Wire

Wire Wire::create(WireBuilder &make_wire) {
  if (!make_wire.make_wire.IsDone()) {
    throw StdFail_NotDone((std::string("BRepBuilderAPI_MakeWire failed: ") +
                           wire_error(make_wire.make_wire.Error()))
                              .c_str());
  }
  return Wire{make_wire.make_wire.Wire()};
}

Wire Wire::clone() const { return *this; }

Wire Wire::transform(const occara::geom::Transformation &transformation) const {
  BRepBuilderAPI_Transform transform(wire, transformation.transformation);
  return Wire{TopoDS::Wire(built_shape(transform).shape)};
}

void Wire::build_curves_3d() { BRepLib::BuildCurves3d(wire); }

// WireBuilder

WireBuilder WireBuilder::clone() const { return *this; }

void WireBuilder::add_edge(const occara::shape::Edge &edge) {
  make_wire.Add(edge.edge);
}

void WireBuilder::add_wire(const occara::shape::Wire &wire) {
  make_wire.Add(wire.wire);
}

// Loft

Loft Loft::create_solid() {
  return Loft{BRepOffsetAPI_ThruSections(true)};
}

Loft Loft::clone() const { return *this; }

void Loft::add_wire(const Wire &wire) {
  loft.AddWire(wire.wire);
  sections++;
}

void Loft::ensure_wire_compatibility(bool check) {
  loft.CheckCompatibility(check);
}

Shape Loft::build() {
  // BRepOffsetAPI_ThruSections reads past its sections for fewer than two.
  if (sections < 2) {
    throw StdFail_NotDone("BRepOffsetAPI_ThruSections needs at least two sections");
  }
  return built_shape(loft);
}

Shape Loft::first_shape() const {
  return Shape{const_cast<BRepOffsetAPI_ThruSections &>(loft).FirstShape()};
}

Shape Loft::last_shape() const {
  return Shape{const_cast<BRepOffsetAPI_ThruSections &>(loft).LastShape()};
}

// SameDomainUnion

SameDomainUnion SameDomainUnion::create(const Shape &shape) {
  ShapeUpgrade_UnifySameDomain unify(shape.shape, true, true,
                                     false);
  unify.Build();
  if (unify.Shape().IsNull()) {
    throw StdFail_NotDone("ShapeUpgrade_UnifySameDomain gave no shape");
  }
  return SameDomainUnion{unify.Shape(), unify.History()};
}

ShapeList SameDomainUnion::modified(const Shape &sub) const {
  if (history.IsNull()) {
    return {};
  }
  return list_of(history->Modified(sub.shape));
}

ShapeList SameDomainUnion::generated(const Shape &sub) const {
  if (history.IsNull()) {
    return {};
  }
  return list_of(history->Generated(sub.shape));
}

bool SameDomainUnion::is_deleted(const Shape &sub) const {
  return !history.IsNull() && history->IsRemoved(sub.shape);
}

// History

// History queries are non-const in OCCT because they fill the maker's result
// lists. A subshape the maker never saw has no history, where some makers throw.
ShapeList modified(const BRepBuilderAPI_MakeShape *maker, const Shape &sub) {
  if (!maker || !maker->IsDone()) {
    return {};
  }
  return list_of(const_cast<BRepBuilderAPI_MakeShape *>(maker)->Modified(sub.shape));
}

ShapeList generated(const BRepBuilderAPI_MakeShape *maker, const Shape &sub) {
  if (!maker || !maker->IsDone()) {
    return {};
  }
  return list_of(const_cast<BRepBuilderAPI_MakeShape *>(maker)->Generated(sub.shape));
}

bool is_deleted(const BRepBuilderAPI_MakeShape *maker, const Shape &sub) {
  if (!maker || !maker->IsDone()) {
    return false;
  }
  return const_cast<BRepBuilderAPI_MakeShape *>(maker)->IsDeleted(sub.shape);
}

// Compound

// Since Compound is self-referential, we require a separate initialization
// step.
void Compound::init() { builder.MakeCompound(compound); }

void Compound::add_shape(const Shape &shape) {
  if (shape.shape.IsNull()) {
    return;
  }
  if (!compound.Free()) {
    // Builds on a new compound, since one already placed in another shape is frozen.
    TopoDS_Compound unfrozen;
    builder.MakeCompound(unfrozen);
    for (TopoDS_Iterator it(compound, false, false); it.More(); it.Next()) {
      builder.Add(unfrozen, it.Value());
    }
    compound = unfrozen;
  }
  builder.Add(compound, shape.shape);
}

Shape Compound::build() { return Shape{compound}; }

} // namespace occara::shape
